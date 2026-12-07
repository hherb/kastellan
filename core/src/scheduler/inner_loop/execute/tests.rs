use super::*;

#[test]
fn a_plan_is_capped_by_the_per_plan_cap_and_stops_at_a_failure() {
    assert_eq!(StepPolicy::Plan.cap(), MAX_STEPS_PER_PLAN);
    assert!(StepPolicy::Plan.stops_on_error());
}

#[test]
fn a_sifts_reads_take_their_own_cap_and_run_past_a_failure() {
    assert_eq!(StepPolicy::SiftReads { cap: 200 }.cap(), 200);
    assert!(!StepPolicy::SiftReads { cap: 200 }.stops_on_error());
}

/// A record a resumed run brings back (C3): one `tool` call that ran, a
/// skill's call when `invoked`.
pub(crate) fn restored(tool: &str, invoked: bool) -> PlanRecord {
    use crate::scheduler::notebook::sift::chain::tests::sift_record;
    let mut plan = sift_record(serde_json::json!({}), serde_json::json!("found")).plan;
    plan.steps[0].tool = tool.into();
    if invoked {
        plan.invoke_skill = Some(serde_json::from_value(serde_json::json!({"name": "s"})).unwrap());
    }
    PlanRecord::new(plan, vec![StepOutcome::Ok(serde_json::json!("found"))])
}

/// Issue 1006: a resumed run's earlier calls ground its answer's skill, as
/// the calls this run makes do; a fresh run has none.
#[test]
fn a_resumed_runs_earlier_calls_ground_its_skill() {
    assert!(!ExecState::resumed(&[]).may_crystallise(false), "nothing ran");
    let st = ExecState::resumed(&[restored("mail", false)]);
    assert!(st.gathered && st.may_crystallise(false), "{st:?}");
    assert!(!st.may_crystallise(true), "never off the forced answer");
}

/// A sift's own record holds its summary, not a call: alone it grounds
/// nothing (its reads' record, when it made reads, does).
#[test]
fn a_restored_sift_summary_alone_grounds_nothing() {
    use crate::scheduler::notebook::sift::SIFT_TOOL;
    assert!(!ExecState::resumed(&[restored(SIFT_TOOL, false)]).may_crystallise(false));
}

/// #1011 across a resume: a skill invoked before the pause still bars the
/// answer's skill.
#[test]
fn a_skill_invoked_before_the_pause_still_bars_crystallising() {
    let st = ExecState::resumed(&[restored("mail", true)]);
    assert!(st.invoke_used && !st.may_crystallise(false), "{st:?}");
}

/// This run's own calls ground the skill; an invoke that ran bars it.
#[test]
fn this_runs_calls_ground_the_skill_and_an_invoke_bars_it() {
    let mut st = ExecState { dispatch_count: 1, ..ExecState::default() };
    assert!(st.may_crystallise(false));
    st.invoke_used = true;
    assert!(!st.may_crystallise(false));
}

/// The resume state an ask stores carries `invoke_skill`, so a skill invoked
/// before the pause still bars the answer's skill after the real round trip.
#[test]
fn an_invoke_survives_the_stored_resume_state() {
    use crate::scheduler::asks::pure::{restore_resume_state, resume_state_from};
    let stored = resume_state_from(&[restored("mail", true)], &[], &[]);
    let st = ExecState::resumed(&restore_resume_state(Some(&stored)).plans);
    assert!(st.invoke_used && st.dispatched_before, "{st:?}");
}
