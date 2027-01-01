//! The data classes a notebook task has touched (C1), and the class a tick is
//! written with. Pure.

use super::{DataClass, LastCall, NotebookState, PlanRecord};

/// The class of the data a tick for `step` tells about: the class the last
/// call ran at, when that call was for this step; else the task's floor.
///
/// A late tick (its step is already done, issue 1162) gets the highest class
/// the task has touched. Its number does not say which call it tells about:
/// in the campaigns it was mostly the current step's, so the class of the
/// named step would be a guess, and one that can be too low. The
/// answer's ceiling already covers every class in [`touched`], so this
/// raises no answer; it keeps the label the operator sees on the finding
/// (`task.status`) from understating it.
pub(super) fn tick_class(
    step: u32,
    state: &NotebookState,
    last_call: Option<LastCall>,
    floor: DataClass,
    plans: &[PlanRecord],
) -> DataClass {
    if state.is_done(step) {
        return touched(state, plans).into_iter().fold(floor, DataClass::max);
    }
    last_call.filter(|l| l.step == step).map_or(floor, |l| l.classification)
}

/// Every class of data the task touched (C1): each ticked or failed step's,
/// and every dispatched call's — a further call for one step, or a step later
/// replanned away, included.
pub(super) fn touched(state: &NotebookState, plans: &[PlanRecord]) -> Vec<DataClass> {
    let dispatched = plans.iter().flat_map(|r| r.plan.steps.iter().take(r.outcomes().len()).map(|s| s.classification));
    state.touched.iter().copied().chain(dispatched).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scheduler::notebook::state::fold;
    use kastellan_db::notebook::{Entry, EntryKind};
    use serde_json::json;

    /// Steps 1 (ClinicalConfidential) and 2 (Personal) done, step 3 current.
    /// Nothing in the plans, as on a resumed task.
    fn state() -> NotebookState {
        let entry = |seq, kind, payload| Entry { task_id: 1, seq, kind, payload, created_at: time::OffsetDateTime::UNIX_EPOCH };
        let step = |id| json!({"id": id, "purpose": "p", "tool": "mail", "done_when": "d"});
        let tick = |id, class| json!({"step": id, "note": "n", "findings": [], "summary": "s", "classification": class});
        fold(&[
            entry(1, EntryKind::Steps, json!({"steps": [step(1), step(2), step(3)]})),
            entry(2, EntryKind::Tick, tick(1, "ClinicalConfidential")),
            entry(3, EntryKind::Tick, tick(2, "Personal")),
        ])
        .unwrap()
    }

    fn call(step: u32, classification: DataClass) -> Option<LastCall> {
        Some(LastCall { step, classification, failed: false })
    }

    #[test]
    fn a_late_tick_gets_the_highest_class_touched_not_the_newest() {
        let class = |step, last| tick_class(step, &state(), last, DataClass::Public, &[]);
        for last in [None, call(2, DataClass::Personal), call(3, DataClass::Public)] {
            assert_eq!(class(1, last), DataClass::ClinicalConfidential);
            assert_eq!(class(2, last), DataClass::ClinicalConfidential, "nor its own step's");
        }
        assert_eq!(tick_class(1, &state(), None, DataClass::Secret, &[]), DataClass::Secret, "never below the floor");
    }

    #[test]
    fn any_other_tick_gets_its_own_calls_class_or_the_floor() {
        let class = |last| tick_class(3, &state(), last, DataClass::Public, &[]);
        assert_eq!(class(call(3, DataClass::Personal)), DataClass::Personal);
        assert_eq!(class(call(2, DataClass::Personal)), DataClass::Public, "another step's call");
        assert_eq!(class(None), DataClass::Public);
    }
}
