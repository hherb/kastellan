//! A reply that answers at once, with no tool call (issue 1105).
//!
//! A question the model can answer from what its prompt already holds (a
//! remembered fact) needs no step, and models word such a reply in ways the
//! rules refuse: an `answer` with no `steps`, or with a `tick` on a step
//! nothing listed before. Each refusal used to name one fault of a reply
//! that had two, so the one re-ask there is mended one and failed on the
//! other. These tests pin the two cures: the first refusal names both
//! faults, and a tick that says nothing the answer needs is dropped.

use super::*;

/// Parse `reply` and check it the way `ask` does: the tick an answer does
/// not need is dropped first, then the rules are applied.
fn check_as_asked(reply: Value, state: &NotebookState) -> Result<NotebookReply, String> {
    let mut r = parse_reply(&reply.to_string())?;
    drop_tick_on_own_step(&mut r, state);
    validate(&r, state).map(|()| r)
}

#[test]
fn a_first_reply_with_a_tick_and_no_steps_is_told_both_faults() {
    // DGX runs 20261224T001328 and T003930: `{"tick": …, "answer": …}`.
    let empty = NotebookState::default();
    let err = check_as_asked(json!({"tick": tick(1), "answer": {"body": "b"}}), &empty).unwrap_err();
    assert!(err.contains("must list the `steps`"), "{err}");
    assert!(err.contains("leave out the `tick`"), "the re-ask must name the second fault too: {err}");
    // The same two faults beside a call.
    let err = check_as_asked(json!({"tick": tick(1), "call": call(1)}), &empty).unwrap_err();
    assert!(err.contains("must list the `steps`") && err.contains("leave out the `tick`"), "{err}");
}

#[test]
fn a_first_reply_without_a_tick_is_told_nothing_of_one() {
    // DGX run 20261224T122441: the whole reply was `{"answer": …}`.
    let empty = NotebookState::default();
    let err = check_as_asked(json!({"answer": {"body": "b"}}), &empty).unwrap_err();
    assert!(err.contains("must list the `steps`"), "{err}");
    assert!(!err.contains("tick"), "no tick was sent, so none is named: {err}");
}

#[test]
fn an_answers_tick_on_a_step_its_own_reply_lists_is_dropped() {
    // What the re-ask got back in all three DGX cases: the steps it was
    // asked for, an answer, and a tick on the step the same reply lists.
    let empty = NotebookState::default();
    let reply = json!({"steps": [step(1)], "tick": tick(1), "answer": {"body": "b"}});
    let r = check_as_asked(reply.clone(), &empty).expect("the answer is taken");
    assert_eq!(r.tick, None, "the tick is dropped, not applied");
    assert_eq!(r.answer.as_ref().map(|a| a.body.as_str()), Some("b"));
    assert_eq!(r.steps.as_ref().map(Vec::len), Some(1), "the steps are kept");
    // The drop is what lets it through: the rules alone still refuse it.
    let err = check(reply, &empty).unwrap_err();
    assert!(err.contains("`tick.step` 1: it is not listed"), "{err}");

    // On a later turn too: a replan that adds a step and ticks it.
    let reply = json!({"steps": [step(1), step(2), step(3)], "tick": tick(3), "answer": {"body": "b"}});
    let r = check_as_asked(reply, &two_steps()).expect("the answer is taken");
    assert_eq!(r.tick, None);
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

    // A tick on a step nobody lists is a slip, and is still said to be one.
    let empty = NotebookState::default();
    let err = check_as_asked(json!({"steps": [step(1)], "tick": tick(7), "answer": {"body": "b"}}), &empty).unwrap_err();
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
