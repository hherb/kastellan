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
    use crate::scheduler::asks::{restore_resume_state, resume_state_from};
    let floor = (DataClass::Public, ClassificationFloorSource::Default);
    let stored = resume_state_from(&[restored("mail", true)], &[], &[], floor);
    let st = ExecState::resumed(&restore_resume_state(Some(&stored)).unwrap().plans);
    assert!(st.invoke_used && st.dispatched_before, "{st:?}");
}

/// A record of one `python-exec` call of `code` with `params` that ended
/// with `outcome`.
pub(crate) fn python_ran(code: &str, params: serde_json::Value, outcome: StepOutcome) -> PlanRecord {
    let mut plan = restored(PY_EXEC_TOOL, false).plan;
    plan.steps[0].parameters = serde_json::json!({"code": code, "params": params});
    PlanRecord::new(plan, vec![outcome])
}

/// A Python skill over `code` declaring the `params` names `declared`.
fn py_skill(code: &str, declared: &[&str]) -> PythonSkillCandidate {
    use crate::cassandra::types::L3Param;
    let parameters = declared.iter().map(|n| L3Param { name: n.to_string(), description: "d".into() }).collect();
    PythonSkillCandidate { name: "s".into(), description: "d".into(), code: code.into(), parameters }
}

/// #1004: a Python skill is grounded only by a `python-exec` call that ran
/// exactly its code and exited 0. Code written on the spot, a call that
/// raised, a refused call or another tool's call ground nothing.
#[test]
fn only_a_clean_python_exec_run_of_the_same_code_grounds_a_python_skill() {
    use serde_json::json;
    let code = "print(sum([1, 2]))\n";
    let py = py_skill(code, &[]);
    let exited = |c: i64| StepOutcome::Ok(json!({"exit_code": c, "stdout": "3\n"}));
    assert!(ran_by_python_exec(&[restored("mail", false), python_ran(code, json!(null), exited(0))], &py));
    assert!(!ran_by_python_exec(&[], &py), "nothing ran");
    assert!(!ran_by_python_exec(&[python_ran("print(3)\n", json!(null), exited(0))], &py), "other code");
    assert!(!ran_by_python_exec(&[python_ran(code, json!(null), exited(1))], &py), "it raised");
    let refused = StepOutcome::Err { code: "POLICY_DENIED".into(), detail: "no".into() };
    assert!(!ran_by_python_exec(&[python_ran(code, json!(null), refused)], &py), "it never ran");
    let mut other = python_ran(code, json!(null), exited(0));
    other.plan.steps[0].tool = "shell-exec".into();
    assert!(!ran_by_python_exec(&[other], &py), "not python-exec");
}

/// #1065: the declared `parameters` are the names of the `params` the
/// grounding run sent, no more and no fewer (trimmed, as validation stores
/// them); a run with none (`null` or `{}`) grounds a skill declaring none.
#[test]
fn a_python_skills_declared_params_are_the_ones_its_run_sent() {
    use serde_json::json;
    let code = "print(1)\n";
    let ok = StepOutcome::Ok(json!({"exit_code": 0}));
    let ran = |params| [python_ran(code, params, ok.clone())];
    assert!(ran_by_python_exec(&ran(json!({"n": 3, "q": "x"})), &py_skill(code, &["q", " n "])));
    assert!(ran_by_python_exec(&ran(json!({})), &py_skill(code, &[])));
    assert!(!ran_by_python_exec(&ran(json!({"n": 3})), &py_skill(code, &[])), "a sent name left undeclared");
    assert!(!ran_by_python_exec(&ran(json!(null)), &py_skill(code, &["n"])), "a declared name never sent");
    assert!(!ran_by_python_exec(&ran(json!({"m": 3})), &py_skill(code, &["n"])), "another name");
}
