//! A tick of a step that is already done (issue 1162).
//!
//! In six mail campaigns 37 replies were refused for it, 21 minutes of
//! planner time. The usual pattern: the model ticks step 1 and calls step 2,
//! and on the next turn it tells what step 2 brought under the number 1,
//! beside its next `call`. The re-asked reply mostly had no tick at all (21
//! of the 24 that went on to a call), so what the first one had found was
//! lost. Such a tick is now taken as a *late* one. These tests pin the rule;
//! `state/tests.rs` pins what a late tick does to the notebook.

use super::*;

/// Step 1 done, step 2 current: where 21 of the 37 replies stood.
fn first_done() -> NotebookState {
    fold(&[
        entry(1, EntryKind::Steps, json!({"steps": [step(1), step(2)]})),
        entry(2, EntryKind::Tick, json!({"step": 1, "note": "n", "findings": [], "summary": "s", "classification": "Public"})),
    ])
    .unwrap()
}

#[test]
fn a_tick_of_a_done_step_beside_a_call_is_taken_as_late() {
    // The three shapes of the campaigns: the current step called again, with
    // and without listing it again, and a new step in its place.
    for reply in [
        json!({"tick": tick(1), "call": call(2)}),
        json!({"tick": tick(1), "steps": [step(2)], "call": call(2)}),
        json!({"tick": tick(1), "steps": [step(3)], "call": call(3)}),
    ] {
        let r = check(reply.clone(), &first_done()).unwrap_or_else(|e| panic!("{reply}: {e}"));
        let p = r.tick_payload(&first_done(), DataClass::Personal).unwrap();
        assert!(p.late && !p.partial, "{p:?}");
        assert_eq!((p.step, p.findings.len()), (1, 1), "the step it named, with what it found");
    }
}

#[test]
fn a_late_tick_may_come_with_the_answer() {
    let r = check(json!({"tick": tick(1), "answer": {"body": "b"}}), &first_done()).expect("the task ends");
    assert!(r.tick_payload(&first_done(), DataClass::Public).unwrap().late);
}

#[test]
fn a_late_tick_needs_no_current_step() {
    // Task 448 and campaign 20261230T082657: a done step ticked again when
    // the only other step had failed, beside a new step and its call.
    let none_pending = fold(&[
        entry(1, EntryKind::Steps, json!({"steps": [step(1), step(2)]})),
        entry(2, EntryKind::Tick, json!({"step": 1, "note": "n", "findings": [], "summary": "s", "classification": "Public"})),
        entry(3, EntryKind::FailedStep, json!({"step": 2, "code": "E", "detail": "d", "classification": "Public"})),
    ])
    .unwrap();
    check(json!({"tick": tick(1), "steps": [step(3)], "call": call(3)}), &none_pending).expect("a late tick");
}

#[test]
fn a_late_tick_does_not_reopen_its_step() {
    // The tick is fine; the call is what is refused, and the reason says so.
    let err = check(json!({"tick": tick(1), "steps": [step(1)], "call": call(1)}), &first_done()).unwrap_err();
    assert!(err.contains("`call.step` 1 is not a pending step: it is done"), "{err}");
    assert!(!err.contains("tick"), "the re-ask must not blame the tick: {err}");
}

#[test]
fn a_tick_of_a_pending_or_failed_step_is_judged_as_before() {
    // On the current step it is no late tick.
    let r = check(json!({"tick": tick(2), "call": call(2)}), &first_done()).unwrap();
    let p = r.tick_payload(&first_done(), DataClass::Public).unwrap();
    assert!(p.partial && !p.late, "{p:?}");
    // A pending step that is not the current one, a step nobody listed.
    let err = check(json!({"tick": tick(2), "call": call(2)}), &two_steps()).unwrap_err();
    assert!(err.contains("`tick.step` 2: it is pending but not the current step"), "{err}");
    let err = check(json!({"tick": tick(9), "call": call(2)}), &first_done()).unwrap_err();
    assert!(err.contains("`tick.step` 9: it is not listed"), "{err}");
    // Progress on a failed step.
    let failed = fold(&[
        entry(1, EntryKind::Steps, json!({"steps": [step(1), step(2)]})),
        entry(2, EntryKind::FailedStep, json!({"step": 1, "code": "E", "detail": "d", "classification": "Public"})),
    ])
    .unwrap();
    let err = check(json!({"tick": tick(1), "steps": [step(1)], "call": call(1)}), &failed).unwrap_err();
    assert!(err.contains("`tick.step` 1: it failed"), "{err}");
}
