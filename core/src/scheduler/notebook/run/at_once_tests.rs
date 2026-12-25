//! A task the model answers at once, with no tool call (issue 1105): the
//! replies that failed such a task on the DGX now end it with the answer.
//! The rules themselves are pinned in `reply/tests/at_once.rs`; these legs
//! pin that the loop reaches them and that the notebook holds what was
//! taken. Each runs on the cluster `super::tests::the_notebook_loop` brings
//! up.

use serde_json::{json, Value};

use super::*;
use crate::scheduler::notebook::test_harness::*;

/// A first reply that is the answer and nothing else, or the answer with a
/// tick on a step nobody listed, is taken as it is: no failed call, no
/// re-ask, and the notebook holds the answer alone.
pub(super) async fn an_answer_given_at_once_is_taken(pool: &sqlx::PgPool) {
    let ticked = json!({"tick": tick(1, "it is in the user profile"), "answer": {"body": "A-1042"}});
    for (first, want) in [(json!({"answer": {"body": "6 April 2027"}}), "6 April 2027"), (ticked, "A-1042")] {
        let script = Script::new(&[first]);
        let r = run(pool, &script, new_task(pool, 5).await).await;
        assert_eq!(r.result.outcome.final_state(), Some("completed"), "{:?}", r.result.outcome);
        assert_eq!(body(&r.result), want);
        assert_eq!(r.result.failed_llm_calls, 0, "the reply was usable as it came");
        assert_eq!(r.result.dispatch_count, 0, "nothing was called");
        assert!(script.reasks.lock().unwrap().is_empty(), "no re-ask");
        use EntryKind::*;
        assert_eq!(kinds(pool, r.task_id).await, vec![Answer], "no step list, and the dropped tick is not written");
        let formulated = rows(pool, r.task_id, "agent", "plan.formulate").await;
        assert_eq!(formulated.len(), 1, "{formulated:#?}");
        assert_eq!(formulated[0]["decision_kind"], "task_complete");
    }
}

/// Once the notebook lists steps, no tick is dropped (PR 1112 review). On a
/// backend that does not think, a routine turn's answer is set aside and
/// written again from the notebook, so the findings of a dropped tick would
/// be missing from the answer the user gets. A tick on a step that only the
/// same reply lists is refused there, the re-ask names the current step, and
/// the findings ticked on it reach the turn that writes the answer.
pub(super) async fn a_later_turns_tick_on_its_own_step_is_refused_not_dropped(pool: &sqlx::PgPool) {
    const FOUND: &str = "the invoice is 42 EUR";
    let mut script = Script::new(&[
        json!({"steps": steps(&[1]), "call": call(1, "a")}),
        json!({"steps": steps(&[2]), "tick": tick(2, FOUND), "answer": {"body": "a quick draft"}}),
        json!({"tick": tick(1, FOUND), "answer": {"body": "a quick draft"}}),
        json!({"answer": {"body": "the considered answer"}}),
    ]);
    script.thinks = false;
    let r = run(pool, &script, new_task(pool, 5).await).await;
    assert_eq!(r.result.outcome.final_state(), Some("completed"), "{:?}", r.result.outcome);
    assert_eq!(body(&r.result), "the considered answer");
    assert_eq!(r.result.failed_llm_calls, 1, "the reply that ticked its own step was refused");
    let reasks = script.reasks.lock().unwrap().clone();
    assert!(reasks[0].contains("`tick.step` 2: it is not listed") && reasks[0].contains("the current step is 1"), "{reasks:?}");
    use EntryKind::*;
    assert_eq!(kinds(pool, r.task_id).await, vec![Steps, Tick, Answer], "the findings are in the notebook");
    let rewrite = script.messages().pop().expect("the rewrite turn's message");
    assert!(rewrite.contains(FOUND), "the turn that writes the answer reads the findings: {rewrite}");
    let reasons: Vec<Value> = discarded(pool, r.task_id).await.into_iter().map(|r| r["reason"].clone()).collect();
    assert_eq!(reasons, ["answer_rewritten"], "the draft was set aside for the rewrite");
}

/// The one re-ask may come back in either of the shapes the DGX saw, and
/// both end the task: the answer alone (after a first reply that ended
/// nothing), and the steps with a tick on the step they list.
pub(super) async fn a_re_asked_reply_that_answers_at_once_is_taken(pool: &sqlx::PgPool) {
    // DGX run 20261225T074022, `knowledge.last_session`.
    let ends_nothing = json!({"tick": null, "steps": steps(&[1]), "call": null});
    let script = Script::new(&[ends_nothing, json!({"answer": {"body": "21 April 2027"}})]);
    let r = run(pool, &script, new_task(pool, 5).await).await;
    assert_eq!(r.result.outcome.final_state(), Some("completed"), "{:?}", r.result.outcome);
    assert_eq!(body(&r.result), "21 April 2027");
    assert_eq!(r.result.failed_llm_calls, 1, "only the first reply was unusable");
    assert!(script.reasks.lock().unwrap()[0].contains("exactly one"), "{:?}", script.reasks);
    use EntryKind::*;
    assert_eq!(kinds(pool, r.task_id).await, vec![Answer], "the refused reply's steps were never written");

    // A first call with two faults is told both; the re-asked reply lists a
    // step, ticks it and answers.
    let two_faults = json!({"tick": tick(1, "x"), "call": call(1, "a")});
    let mended = json!({"steps": steps(&[1]), "tick": tick(1, "it is in the user profile"), "answer": {"body": "A-1042"}});
    let script = Script::new(&[two_faults, mended]);
    let r = run(pool, &script, new_task(pool, 5).await).await;
    assert_eq!(r.result.outcome.final_state(), Some("completed"), "{:?}", r.result.outcome);
    assert_eq!(body(&r.result), "A-1042");
    assert_eq!(r.result.failed_llm_calls, 1);
    assert_eq!(r.result.dispatch_count, 0, "the refused call never ran");
    let reasks = script.reasks.lock().unwrap().clone();
    assert!(reasks[0].contains("must list the `steps`") && reasks[0].contains("leave out the `tick`"), "{reasks:?}");
    assert_eq!(kinds(pool, r.task_id).await, vec![Steps, Answer], "the dropped tick is not written");
    let formulated = rows(pool, r.task_id, "agent", "plan.formulate").await;
    assert_eq!(formulated.len(), 1, "{formulated:#?}");
    assert_eq!(formulated[0]["retry_count"], 1, "the answer's row is the re-asked turn's");
}
