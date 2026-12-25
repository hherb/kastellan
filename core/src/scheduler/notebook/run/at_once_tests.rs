//! A task the model answers at once, with no tool call (issue 1105): the
//! three replies the DGX saw fail such a task now end it with the answer.
//! The rules themselves are pinned in `reply/tests/at_once.rs`; these legs
//! pin that the loop's one re-ask reaches them and that the notebook holds
//! what was taken. Each runs on the cluster
//! `super::tests::the_notebook_loop` brings up.

use serde_json::json;

use super::*;
use crate::scheduler::notebook::test_harness::*;

/// The reply every re-ask got back on the DGX: the steps it was asked for,
/// the answer, and a tick on the step the same reply lists.
fn steps_tick_and_answer(body: &str) -> serde_json::Value {
    json!({"steps": steps(&[1]), "tick": tick(1, "it is in the user profile"), "answer": {"body": body}})
}

/// A first reply that is the answer and nothing else is refused for its
/// missing steps, and the re-asked reply, which adds a tick of its own
/// accord, is taken: the task completes with one failed call, not two.
pub(super) async fn an_answer_alone_completes_after_the_one_re_ask(pool: &sqlx::PgPool) {
    let script = Script::new(&[json!({"answer": {"body": "6 April 2027"}}), steps_tick_and_answer("6 April 2027")]);
    let r = run(pool, &script, new_task(pool, 5).await).await;
    assert_eq!(r.result.outcome.final_state(), Some("completed"), "{:?}", r.result.outcome);
    assert_eq!(body(&r.result), "6 April 2027");
    assert_eq!(r.result.failed_llm_calls, 1, "only the first reply was unusable");
    assert_eq!(r.result.dispatch_count, 0, "nothing was called");
    let reasks = script.reasks.lock().unwrap().clone();
    assert_eq!(reasks.len(), 1, "one re-ask: {reasks:?}");
    assert!(reasks[0].contains("must list the `steps`"), "{reasks:?}");
    assert!(!reasks[0].contains("tick"), "the first reply held no tick: {reasks:?}");
    use EntryKind::*;
    assert_eq!(kinds(pool, r.task_id).await, vec![Steps, Answer], "the dropped tick is not written");
}

/// A first reply that ticks and answers without steps has two faults, and
/// the one re-ask names both; the re-asked reply that mends only the first
/// (it keeps its tick) is taken all the same.
pub(super) async fn a_tick_and_an_answer_complete_after_the_one_re_ask(pool: &sqlx::PgPool) {
    let first = json!({"tick": tick(1, "it is in the user profile"), "answer": {"body": "A-1042"}});
    let script = Script::new(&[first, steps_tick_and_answer("A-1042")]);
    let r = run(pool, &script, new_task(pool, 5).await).await;
    assert_eq!(r.result.outcome.final_state(), Some("completed"), "{:?}", r.result.outcome);
    assert_eq!(body(&r.result), "A-1042");
    assert_eq!(r.result.failed_llm_calls, 1, "only the first reply was unusable");
    let reasks = script.reasks.lock().unwrap().clone();
    assert_eq!(reasks.len(), 1, "one re-ask: {reasks:?}");
    assert!(reasks[0].contains("must list the `steps`") && reasks[0].contains("leave out the `tick`"), "{reasks:?}");
    use EntryKind::*;
    assert_eq!(kinds(pool, r.task_id).await, vec![Steps, Answer], "the dropped tick is not written");
    // The answer's row is the re-asked turn's, and says so.
    let formulated = rows(pool, r.task_id, "agent", "plan.formulate").await;
    assert_eq!(formulated.len(), 1, "{formulated:#?}");
    assert_eq!(formulated[0]["retry_count"], 1);
}
