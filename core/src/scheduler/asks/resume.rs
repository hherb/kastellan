//! The suspended run's state: serialised onto the ask at suspend, restored at
//! resume.
//!
//! Pure and I/O-free, so the round trip is unit-testable without Postgres —
//! which matters because the only other way to reach it is a PG e2e.
//!
//! Spec: `docs/superpowers/specs/2026-08-18-ask-path-slice-1b-design.md`
//! (D11).

use serde::Deserialize;

use crate::cassandra::types::{DataClass, Plan};
use crate::scheduler::inner_loop::{ClassificationFloorSource, PlanRecord, StepOutcome};

/// The classification half of a stored state (#713). Its field names are the
/// stored keys.
#[derive(Deserialize)]
struct StoredClass {
    /// The task's floor at suspend, and who set it.
    classification_floor: DataClass,
    classification_floor_source: ClassificationFloorSource,
    /// The most sensitive class the run touched: the floor, or the class of a
    /// step it dispatched if that is higher.
    touched_class: DataClass,
}

/// What a resumed run gets back from its ask's `resume_state`.
///
/// A struct rather than a `(Vec<PlanRecord>, Vec<String>, Vec<String>)`
/// tuple: `advisories` and `blocks` have the same type, so a tuple lets a
/// call site swap them silently — and the swap would feed the planner
/// blocked-content notices as advice and vice versa.
#[derive(Debug, Default)]
pub struct RestoredRun {
    /// The completed plans of the suspended run, oldest first — rebuilt by
    /// calling `PlanRecord::new` on the stored inputs, so the sink screen is
    /// re-applied here rather than trusted from storage.
    pub plans: Vec<PlanRecord>,
    /// Reviewer advisories accumulated before the suspension.
    pub advisories: Vec<String>,
    /// Reviewer block notices accumulated before the suspension.
    pub blocks: Vec<String>,
    /// The classification floor the run had reached, and who set it (#713).
    /// `None` when nothing was stored, or when the state is from before #713
    /// and its plans asked for no raise.
    pub floor: Option<(DataClass, ClassificationFloorSource)>,
    /// Why the stored plan history could not be read, when it could not. The
    /// caller logs it: only the caller knows the task and the ask.
    pub lost_history: Option<String>,
}

impl RestoredRun {
    /// The floor to resume at, given the one the task's payload sets. Never
    /// lowers it: a plan's `floor_request` may ask for less than the payload.
    pub(crate) fn floor_over(
        &self,
        payload: (DataClass, ClassificationFloorSource),
    ) -> (DataClass, ClassificationFloorSource) {
        self.floor.filter(|f| f.0 > payload.0).unwrap_or(payload)
    }
}

/// Serialise a live run's history for storage on the ask that suspends it
/// (#564 slice 1b, D11).
///
/// Shape:
/// `{"plans": [{"plan": <Plan>, "outcomes": [<StepOutcome>]}],
///   "advisories": [<String>], "blocks": [<String>],
///   "classification_floor": <DataClass>,
///   "classification_floor_source": <ClassificationFloorSource>,
///   "touched_class": <DataClass>}`.
///
/// **The inputs to `PlanRecord::new`, never its renders.** A `PlanRecord`
/// also holds the screened, planner-bound render of each outcome, and that
/// render is a pure function of `(plan, outcomes)`. Storing the inputs and
/// re-running the constructor on restore means the screen is applied by the
/// same code path both times; storing the render would mean a resumed run
/// putting text from the database straight into a planner prompt on the
/// word of whatever wrote that row.
///
/// `advisories` and `blocks` travel too because they are reviewer feedback
/// the run already earned. Dropping them would let the resumed planner
/// repeat a mistake the reviewer had already corrected.
///
/// `floor` is stored, not left to be read back out of the plans (#713): a
/// repeated call's `floor_request` raises the floor without leaving a plan
/// record. `touched_class` is for the resume that cannot decode the plans,
/// where the classes of the steps they dispatched would go with them.
pub fn resume_state_from(
    plans: &[PlanRecord],
    advisories: &[String],
    blocks: &[String],
    floor: (DataClass, ClassificationFloorSource),
) -> serde_json::Value {
    let touched = crate::scheduler::conversation::record::from_plans(plans, floor.0).data_class;
    let plans: Vec<serde_json::Value> = plans
        .iter()
        .map(|p| serde_json::json!({"plan": p.plan, "outcomes": p.outcomes()}))
        .collect();
    serde_json::json!({
        "plans": plans,
        "advisories": advisories,
        "blocks": blocks,
        "classification_floor": floor.0,
        "classification_floor_source": floor.1,
        "touched_class": touched,
    })
}

/// Rebuild a run's history from what [`resume_state_from`] wrote.
///
/// **An unrecognised history restores as empty rather than erroring**, and
/// that asymmetry is deliberate: a lost history costs the task a replay of
/// steps it already ran, while a failed restore would throw away the
/// operator's decision entirely and make them answer the question again.
/// `None` — an ask raised before migration 0024, or one that binds to no
/// run — restores as empty too.
///
/// **An unrecognised classification is an error** (#713), and the caller must
/// fail the task: going on at a floor known to be too low would review the
/// rest of the run, and hand the next turn of the conversation, a class below
/// the data already read. See [`restored_floor`].
///
/// `plans` is **all-or-nothing**: if any entry fails to decode, the whole
/// list is dropped. A partial list would misrepresent the order and count
/// of what the run did — telling the planner it went straight from plan 1
/// to plan 3 — which is a worse input than an honest empty history.
/// `advisories` and `blocks` are independent of it and of each other, and
/// each keeps only the string elements of an array.
pub fn restore_resume_state(value: Option<&serde_json::Value>) -> Result<RestoredRun, String> {
    let Some(state) = value else {
        return Ok(RestoredRun::default());
    };

    let (plans, lost_history) = match restored_plans(state) {
        Ok(plans) => (Some(plans), None),
        Err(why) => (None, Some(why)),
    };
    let floor = restored_floor(state, plans.as_deref())?;

    Ok(RestoredRun {
        plans: plans.unwrap_or_default(),
        advisories: string_list(state.get("advisories")),
        blocks: string_list(state.get("blocks")),
        floor,
        lost_history,
    })
}

/// The stored plans, or which part of them does not decode. The reason names
/// the part and never quotes it: it goes to the log, and a serde error can
/// repeat the text it choked on.
fn restored_plans(state: &serde_json::Value) -> Result<Vec<PlanRecord>, String> {
    let entries = state.get("plans").and_then(serde_json::Value::as_array).ok_or("`plans` is not a list")?;
    let restore = |(i, e): (usize, &serde_json::Value)| {
        let bad = |part: &str| format!("the {part} of stored plan {} of {} does not decode", i + 1, entries.len());
        let plan = e.get("plan").and_then(|v| Plan::deserialize(v).ok()).ok_or_else(|| bad("plan"))?;
        let outcomes = e.get("outcomes").and_then(|v| Vec::<StepOutcome>::deserialize(v).ok());
        Ok(PlanRecord::new(plan, outcomes.ok_or_else(|| bad("outcome list"))?))
    };
    // Collecting into a `Result` stops at the first error, which is the
    // all-or-nothing rule of [`restore_resume_state`].
    entries.iter().enumerate().map(restore).collect()
}

/// The floor to resume at, from a stored `state` whose plan history decoded
/// to `plans` (`None`: it did not).
///
/// With its history the run resumes at the floor it was suspended at, so the
/// replan of the approved plan gets the same digest. Without it the steps
/// that touched a higher class are unknown to the resumed run, so their class
/// becomes the floor instead. (That can move the replan's digest, so a plan
/// that escalates again is asked about again.)
///
/// An ask raised before #713 stored no class. Its plans' own `floor_request`s
/// stand in for one (a raise by a call that never ran left no plan, and stays
/// lost); with those lost too, nothing says what the run touched.
fn restored_floor(
    state: &serde_json::Value,
    plans: Option<&[PlanRecord]>,
) -> Result<Option<(DataClass, ClassificationFloorSource)>, String> {
    // Old only when none of the keys is there: a state missing one of them is
    // damaged, and `StoredClass` says so.
    let keys = ["classification_floor", "classification_floor_source", "touched_class"];
    if keys.iter().all(|k| state.get(k).is_none()) {
        let plans = plans.ok_or("the suspended run's state names no classification, and its plans do not decode")?;
        let raised = plans.iter().filter_map(|r| r.plan.floor_request).max();
        return Ok(raised.map(|class| (class, ClassificationFloorSource::AgentRaised)));
    }
    let stored = StoredClass::deserialize(state)
        .map_err(|e| format!("the suspended run's classification does not decode: {e}"))?;
    if plans.is_none() && stored.touched_class > stored.classification_floor {
        return Ok(Some((stored.touched_class, ClassificationFloorSource::AgentRaised)));
    }
    Ok(Some((stored.classification_floor, stored.classification_floor_source)))
}

/// The string elements of a JSON array; empty for anything else. Non-string
/// elements are skipped rather than voiding the list — these are
/// presentation-only reviewer notes, and one odd entry is not a reason to
/// drop the rest of the feedback.
fn string_list(value: Option<&serde_json::Value>) -> Vec<String> {
    value
        .and_then(serde_json::Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FLOOR: (DataClass, ClassificationFloorSource) =
        (DataClass::Personal, ClassificationFloorSource::AgentRaised);

    /// What [`resume_state_from`] stores for `plans` at [`FLOOR`].
    fn stored(plans: &[PlanRecord]) -> serde_json::Value {
        resume_state_from(plans, &[], &[], FLOOR)
    }

    /// One dispatched step classified `class`, in a plan asking for `floor`.
    fn ran(class: DataClass, floor: Option<DataClass>) -> PlanRecord {
        let mut plan = plan_with_tool("mail");
        plan.steps[0].classification = class;
        plan.floor_request = floor;
        PlanRecord::new(plan, vec![StepOutcome::Ok(serde_json::json!("done"))])
    }

    /// A one-step plan whose step names `tool`, so a restored record's
    /// screen can be shown to run under the right guard profile.
    fn plan_with_tool(tool: &str) -> Plan {
        Plan {
            context: "c".to_string(),
            decision: "act".to_string(),
            rationale: "r".to_string(),
            steps: vec![crate::cassandra::types::PlannedStep {
                tool: tool.to_string(),
                method: "m".to_string(),
                parameters: serde_json::json!({"n": 1}),
                returns: "x".to_string(),
                done_when: "x".to_string(),
                classification: crate::cassandra::types::DataClass::Public,
            }],
            result: None,
            data_ceiling: Some(crate::cassandra::types::DataClass::Public),
            refused: None,
            floor_request: None,
            l1_insight: None,
            l3_skill: None,
            invoke_skill: None,
            python_skill: None,
        }
    }

    #[test]
    fn a_run_round_trips_through_its_serialized_resume_state() {
        let plans = vec![
            PlanRecord::new(
                plan_with_tool("mail"),
                vec![StepOutcome::Ok(serde_json::json!({"sent": true}))],
            ),
            PlanRecord::new(
                plan_with_tool("shell"),
                vec![StepOutcome::Err {
                    code: "E".to_string(),
                    detail: "boom".to_string(),
                }],
            ),
        ];
        let advisories = vec!["watch the tone".to_string()];
        let blocks = vec!["no shell".to_string()];

        let restored =
            restore_resume_state(Some(&resume_state_from(&plans, &advisories, &blocks, FLOOR))).unwrap();

        assert_eq!(restored.plans.len(), 2, "both plans come back, in order");
        assert_eq!(restored.plans[0].plan, plans[0].plan);
        assert_eq!(restored.plans[1].plan, plans[1].plan);
        assert_eq!(restored.plans[0].outcomes().len(), 1);
        assert_eq!(restored.plans[1].outcomes().len(), 1);
        assert!(restored.plans[1].outcomes()[0].is_err(), "the error outcome survives as one");
        // Reviewer feedback carries: without it the resumed planner repeats
        // mistakes the reviewer already corrected.
        assert_eq!(restored.advisories, advisories);
        assert_eq!(restored.blocks, blocks);
        assert_eq!(restored.floor, Some(FLOOR));
    }

    #[test]
    fn an_empty_run_round_trips_as_an_empty_run() {
        let restored = restore_resume_state(Some(&stored(&[]))).unwrap();
        assert!(restored.plans.is_empty());
        assert!(restored.advisories.is_empty());
        assert!(restored.blocks.is_empty());
    }

    #[test]
    fn the_serialized_shape_is_the_inputs_to_plan_record_new() {
        // Pinned because a stored row outlives a deploy, and any reader of a
        // live `asks.resume_state` depends on it. Migration 0024's comment
        // describes the first three keys; the classification came with #713.
        // It stores `plan` + `outcomes` — the constructor's inputs — and
        // never a screened render.
        let v = resume_state_from(
            &[PlanRecord::new(
                plan_with_tool("mail"),
                vec![StepOutcome::Ok(serde_json::json!("done"))],
            )],
            &["a".to_string()],
            &["b".to_string()],
            FLOOR,
        );
        let entry = &v["plans"][0];
        assert!(entry.get("plan").is_some(), "the plan itself is stored");
        assert!(entry.get("outcomes").is_some(), "so are its raw outcomes");
        assert!(
            entry.get("rendered").is_none(),
            "a screened render must never be persisted; the restore re-screens instead",
        );
        assert_eq!(v["advisories"], serde_json::json!(["a"]));
        assert_eq!(v["blocks"], serde_json::json!(["b"]));
        // The floor is the task's, the touched class the dispatched step's
        // when that is higher (#713).
        assert_eq!(v["classification_floor"], "Personal");
        assert_eq!(v["classification_floor_source"], "agent_raised");
        assert_eq!(v["touched_class"], "Personal");
        assert_eq!(stored(&[ran(DataClass::Secret, None)])["touched_class"], "Secret");
    }

    #[test]
    fn a_missing_or_malformed_history_restores_as_empty_rather_than_failing() {
        // Absent: an ask raised before migration 0024, or one that binds to
        // no run at all. Nothing was stored, so there is no class to lose.
        let absent = restore_resume_state(None).unwrap();
        assert!(absent.plans.is_empty() && absent.floor.is_none());

        for (label, plans) in [
            ("plans is not an array", serde_json::json!(7)),
            ("an entry missing its plan", serde_json::json!([{"outcomes": []}])),
            ("an entry missing its outcomes", serde_json::json!([{"plan": {"decision": "act"}}])),
            ("a plan that is not a Plan", serde_json::json!([{"plan": "act", "outcomes": []}])),
        ] {
            // The run dispatched a `ClinicalConfidential` step at a `Personal`
            // floor; only `plans` is damaged.
            let mut state = resume_state_from(
                &[ran(DataClass::ClinicalConfidential, None)], &[], &[],
                (DataClass::Personal, ClassificationFloorSource::Operator),
            );
            state["plans"] = plans;
            let restored = restore_resume_state(Some(&state)).unwrap_or_else(|e| {
                panic!("{label}: a lost history costs a replay, a failed task the operator's decision: {e}")
            });
            assert!(restored.plans.is_empty(), "{label}");
            assert!(restored.lost_history.is_some(), "{label}: the caller logs why");
            assert_eq!(
                restored.floor,
                Some((DataClass::ClinicalConfidential, ClassificationFloorSource::AgentRaised)),
                "{label}: the step's class went with its plan, so it must come back as the floor (#713)",
            );
        }
    }

    #[test]
    fn a_readable_history_resumes_at_the_stored_floor_not_the_touched_class() {
        // Raising it to the touched class could lift the replanned call's
        // `data_ceiling`, which is digested, so the operator's approval might
        // not cover it.
        let state = stored(&[ran(DataClass::ClinicalConfidential, None)]);
        assert_eq!(restore_resume_state(Some(&state)).unwrap().floor, Some(FLOOR));
    }

    #[test]
    fn a_lost_history_that_touched_nothing_higher_keeps_the_floors_own_source() {
        let floor = (DataClass::Personal, ClassificationFloorSource::ConversationInherited);
        let mut state = resume_state_from(&[ran(DataClass::Personal, None)], &[], &[], floor);
        state["plans"] = serde_json::json!(7);
        assert_eq!(restore_resume_state(Some(&state)).unwrap().floor, Some(floor));
    }

    #[test]
    fn a_restored_floor_raises_the_payloads_and_never_lowers_it() {
        let run = RestoredRun { floor: Some(FLOOR), ..RestoredRun::default() };
        let payload = |class| (class, ClassificationFloorSource::Operator);
        assert_eq!(run.floor_over(payload(DataClass::Public)), FLOOR);
        for kept in [DataClass::Personal, DataClass::Secret] {
            assert_eq!(run.floor_over(payload(kept)), payload(kept));
        }
        assert_eq!(RestoredRun::default().floor_over(payload(DataClass::Public)), payload(DataClass::Public));
    }

    #[test]
    fn a_state_that_cannot_say_its_class_is_an_error() {
        let with = |key: &str, v: serde_json::Value| {
            let mut state = stored(&[]);
            state[key] = v;
            state
        };
        let without = |key: &str| {
            let mut state = stored(&[]);
            state.as_object_mut().unwrap().remove(key).expect("a stored key");
            state
        };
        for (label, state) in [
            ("not an object", serde_json::json!("nope")),
            ("null", serde_json::json!(null)),
            ("an empty object", serde_json::json!({})),
            ("no class and no readable plans", serde_json::json!({"plans": [7]})),
            ("an unknown floor", with("classification_floor", serde_json::json!("TopSecret"))),
            ("an unknown source", with("classification_floor_source", serde_json::json!("x"))),
            ("an unknown touched class", with("touched_class", serde_json::json!(null))),
            ("a missing floor", without("classification_floor")),
            ("a missing source", without("classification_floor_source")),
            ("a missing touched class", without("touched_class")),
        ] {
            let err = restore_resume_state(Some(&state)).expect_err(label);
            assert!(err.contains("classification"), "{label}: {err}");
        }
    }

    #[test]
    fn a_state_stored_before_the_floor_was_takes_it_from_its_plans() {
        let before_713 = |plans: &[PlanRecord]| {
            let mut state = stored(plans);
            let obj = state.as_object_mut().unwrap();
            obj.retain(|k, _| ["plans", "advisories", "blocks"].contains(&k.as_str()));
            restore_resume_state(Some(&state)).unwrap().floor
        };
        let plans = [
            ran(DataClass::Secret, Some(DataClass::Personal)),
            ran(DataClass::Secret, Some(DataClass::ClinicalConfidential)),
            ran(DataClass::Secret, Some(DataClass::Personal)),
        ];
        let highest = (DataClass::ClinicalConfidential, ClassificationFloorSource::AgentRaised);
        assert_eq!(before_713(&plans), Some(highest));
        assert_eq!(before_713(&[ran(DataClass::Secret, None)]), None, "nothing raised the floor");
    }

    #[test]
    fn one_undecodable_plan_drops_the_whole_history_rather_than_reordering_it() {
        // All-or-nothing: keeping plan 2 while dropping plan 1 would tell the
        // planner it went straight from the first plan to the third.
        let good = serde_json::json!({"plan": {
            "context": "c", "decision": "act", "rationale": "r", "steps": [],
            "result": null, "data_ceiling": "Public", "refused": null,
            "floor_request": null, "l1_insight": null, "l3_skill": null,
            "invoke_skill": null, "python_skill": null
        }, "outcomes": []});
        let v = serde_json::json!({
            "plans": [good, {"plan": 7, "outcomes": []}],
            "advisories": ["kept"],
            "blocks": [],
            "classification_floor": "Public",
            "classification_floor_source": "default",
            "touched_class": "Public",
        });
        let restored = restore_resume_state(Some(&v)).unwrap();
        assert!(restored.plans.is_empty(), "one bad entry drops the list");
        assert_eq!(
            restored.advisories,
            vec!["kept".to_string()],
            "advisories are independent of the plan list and still carry",
        );
    }

    #[test]
    fn advisories_and_blocks_tolerate_junk_without_taking_each_other_down() {
        let v = serde_json::json!({
            "plans": [],
            "advisories": ["ok", 7, null],
            "blocks": "not an array",
        });
        let restored = restore_resume_state(Some(&v)).unwrap();
        assert_eq!(
            restored.advisories,
            vec!["ok".to_string()],
            "non-string entries are skipped, the strings are kept",
        );
        assert!(restored.blocks.is_empty(), "a non-array field yields nothing");
    }
}
