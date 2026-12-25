//! A reply that answers at once, with no tool call (issue 1105).
//!
//! A question the model can answer from what its prompt already holds (a
//! remembered fact) needs no step, and models word such a reply in ways the
//! rules used to refuse: an `answer` with no `steps`, or with a `tick` on a
//! step that nothing listed before. The refusals failed real tasks whose
//! reply held the right answer. These tests pin the cures:
//!
//! * only a `call` needs a step list: a reply that ends the task is taken
//!   without one;
//! * a tick in a reply that ends the task, before the notebook lists any
//!   step, is dropped, because nothing reads it; once steps are listed the
//!   notebook judges every tick, since a later turn's answer may be set
//!   aside and written again from the findings;
//! * a first `call` that has two faults (no steps, and a tick) is told both,
//!   since there is one re-ask.

use super::*;

/// Parse `reply` and check it the way `ask` does: the tick an ending reply
/// does not need is dropped first, then the rules are applied.
fn check_as_asked(reply: Value, state: &NotebookState) -> Result<NotebookReply, String> {
    let mut r = parse_reply(&reply.to_string())?;
    drop_unlisted_closing_tick(&mut r, state);
    validate(&r, state).map(|()| r)
}

#[test]
fn a_first_reply_that_ends_the_task_needs_no_steps() {
    // DGX runs 20261224T122441 and 20261225T074022: the whole reply was
    // `{"answer": …}`, once as the first reply and once as the re-asked one.
    let empty = NotebookState::default();
    let r = check_as_asked(json!({"answer": {"body": "b"}}), &empty).expect("an answer needs no step");
    assert_eq!(r.answer.map(|a| a.body), Some("b".to_string()));
    // Nor does a task that cannot be done.
    check_as_asked(json!({"infeasible": {"reason": "no such tool"}}), &empty).expect("infeasible needs no step");
}

#[test]
fn a_first_call_still_needs_its_steps() {
    let empty = NotebookState::default();
    let err = check_as_asked(json!({"call": call(1)}), &empty).unwrap_err();
    assert!(err.contains("must list the `steps`"), "{err}");
    assert!(!err.contains("tick"), "no tick was sent, so none is named: {err}");
}

#[test]
fn a_first_call_with_a_tick_and_no_steps_is_told_both_faults() {
    let empty = NotebookState::default();
    let err = check_as_asked(json!({"tick": tick(1), "call": call(1)}), &empty).unwrap_err();
    assert!(err.contains("must list the `steps`"), "{err}");
    assert!(err.contains("leave out the `tick`"), "the re-ask must name the second fault too: {err}");
}

#[test]
fn an_ending_replys_tick_before_any_step_was_listed_is_dropped() {
    // DGX runs 20261224T001328 and T003930: `{"tick": …, "answer": …}`.
    let empty = NotebookState::default();
    let r = check_as_asked(json!({"tick": tick(1), "answer": {"body": "b"}}), &empty).expect("the answer is taken");
    assert_eq!(r.tick, None, "the tick is dropped, not applied");
    let r = check_as_asked(json!({"tick": tick(1), "infeasible": {"reason": "r"}}), &empty).expect("so is infeasible");
    assert_eq!(r.tick, None);
}

#[test]
fn an_ending_replys_tick_on_a_step_its_own_reply_lists_is_dropped() {
    // What the re-ask got back in three DGX cases: the steps it was asked
    // for, an answer, and a tick on the step the same reply lists.
    let empty = NotebookState::default();
    let reply = json!({"steps": [step(1)], "tick": tick(1), "answer": {"body": "b"}});
    let r = check_as_asked(reply.clone(), &empty).expect("the answer is taken");
    assert_eq!(r.tick, None, "the tick is dropped, not applied");
    assert_eq!(r.answer.as_ref().map(|a| a.body.as_str()), Some("b"));
    assert_eq!(r.steps.as_ref().map(Vec::len), Some(1), "the steps are kept");
    // The drop is what lets it through: the rules alone still refuse it.
    let err = check(reply, &empty).unwrap_err();
    assert!(err.contains("`tick.step` 1: it is not listed"), "{err}");
}

#[test]
fn once_the_notebook_lists_steps_a_tick_on_the_replys_own_step_is_refused() {
    // A later turn's answer does not always end the task: on a backend that
    // does not think it is set aside and written again from the notebook, so
    // the findings of a dropped tick would be missing from the answer the
    // user gets (PR 1112 review). Refused, and the re-ask names the step to
    // tick instead.
    for listed in [json!([step(1), step(2), step(3)]), json!([step(3)])] {
        let reply = json!({"steps": listed, "tick": tick(3), "answer": {"body": "b"}});
        let err = check_as_asked(reply, &two_steps()).unwrap_err();
        assert!(err.contains("`tick.step` 3: it is not listed"), "{err}");
        assert!(err.contains("the current step is 1"), "{err}");
    }
}

#[test]
fn a_tick_the_notebook_can_judge_is_kept() {
    // A tick on a step the notebook lists is the notebook's to accept or
    // refuse: here the current step, closed as the task ends. The reply
    // lists that step again (models re-send the whole list), which must not
    // be read as "its own step".
    let reply = json!({"tick": tick(1), "steps": [step(1), step(2)], "answer": {"body": "b"}});
    let r = check_as_asked(reply, &two_steps()).expect("a tick on the current step with the answer");
    assert!(r.tick.is_some(), "its findings belong in the notebook");

    // Once steps are listed, a tick on a step nobody lists is a slip (a
    // wrong id for a step whose findings a rewrite turn may still need),
    // and is still said to be one.
    let err = check_as_asked(json!({"tick": tick(7), "answer": {"body": "b"}}), &two_steps()).unwrap_err();
    assert!(err.contains("`tick.step` 7: it is not listed"), "{err}");
}

#[test]
fn a_tick_beside_a_call_is_never_dropped() {
    // With a call the task goes on, and a step ticked before any call ran
    // would stand in the notebook as done with nothing behind it.
    let empty = NotebookState::default();
    let err = check_as_asked(json!({"steps": [step(1)], "tick": tick(1), "call": call(1)}), &empty).unwrap_err();
    assert!(err.contains("`tick.step` 1: it is not listed"), "{err}");
}
