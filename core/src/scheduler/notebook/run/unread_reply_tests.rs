//! A backend that answers HTTP 500 because it could not read what the model
//! wrote (issue 1113), through the whole loop. The rule that tells such a
//! body from any other 5xx is pinned in
//! `inner_loop/llm_failure/unread_reply.rs`; these legs pin what the loop
//! does with it. Each runs on the cluster `super::tests::the_notebook_loop`
//! brings up.

use kastellan_llm_router::ThinkingPolicy;
use serde_json::{json, Value};

use super::ANSWER_DIRECTIVE;
use crate::scheduler::notebook::test_harness::*;

/// The body of the kbench run that found the issue (2026-12-25): the model
/// wrote a native tool call in place of a notebook reply, and Ollama's
/// parser for the model's template refused it.
const UNREAD: &str = "{\"error\":{\"message\":\"invalid Inkling2 tool name \\\"shell.exec\\\" for header \\\"shell-exec\\\"\",\"type\":\"api_error\",\"param\":null,\"code\":null}}\n";
/// A 500 that says nothing about the model's output.
const RUNNER_DIED: &str = "{\"error\":{\"message\":\"llama runner process has terminated: signal: killed\",\"type\":\"api_error\",\"param\":null,\"code\":null}}\n";

/// A scripted call the backend answers with HTTP 500 and `body`.
fn http_500(body: &str) -> String {
    format!("{BACKEND_500}{body}")
}

fn failed_detail(r: &InnerLoopResult) -> &str {
    match &r.outcome {
        Outcome::Failed(d) => d,
        o => panic!("expected Failed, got {o:?}"),
    }
}

/// The task's `plan.formulate_failed` rows, oldest first.
async fn failed_rows(pool: &sqlx::PgPool, task_id: i64) -> Vec<Value> {
    rows(pool, task_id, "agent", "plan.formulate_failed").await
}

/// Each failed row's `retry`, `thinking_suppressed_retry` and `thinking`.
fn flags(failed: &[Value]) -> Vec<(bool, bool, bool)> {
    let flag = |v: &Value, key: &str| v[key].as_bool().unwrap_or_else(|| panic!("{key} in {v}"));
    failed.iter().map(|v| (flag(v, "retry"), flag(v, "thinking_suppressed_retry"), flag(v, "thinking"))).collect()
}

/// The issue's own case: the task's first call met the 500 and the task
/// failed after 9 s with no plan. The same turn is now asked again once, with
/// thinking suppressed, and its reply is taken. The failed call is counted
/// and has its row; nothing is shown back, because no reply arrived.
pub(super) async fn a_reply_the_backend_could_not_read_is_asked_again_without_thinking(pool: &sqlx::PgPool) {
    let script = Script::raw(&[http_500(UNREAD), json!({"answer": {"body": "42"}}).to_string()]);
    let r = run(pool, &script, new_task(pool, 5).await).await;
    assert_eq!(body(&r.result), "42");
    assert_eq!(r.result.failed_llm_calls, 1);
    let thinking = script.thinking.lock().unwrap().clone();
    assert_eq!(thinking, [ThinkingPolicy::Allow, ThinkingPolicy::Suppress]);
    assert!(script.reasks.lock().unwrap().is_empty(), "asked again as it was, not shown back with a reason");
    let m = script.messages();
    assert_eq!(m[0], m[1], "the same turn is asked again");
    let failed = failed_rows(pool, r.task_id).await;
    assert_eq!(flags(&failed), [(false, false, true)], "{failed:?}");
    assert!(failed[0]["error"].as_str().is_some_and(|e| e.contains("backend returned HTTP 500")), "{}", failed[0]);
    let retries: Vec<Value> =
        rows(pool, r.task_id, "agent", "plan.formulate").await.iter().map(|p| p["retry_count"].clone()).collect();
    assert_eq!(retries, [json!(1)], "the re-asked turn counts its retry");

    // A later turn that did not think is asked again as well: the model is
    // not sampled greedily, so the same request can come back readable.
    let script = Script::raw(&[
        json!({"steps": steps(&[1, 2]), "call": call(1, "a")}).to_string(),
        http_500(UNREAD),
        json!({"tick": tick(1, "invoice A"), "answer": {"body": "A"}}).to_string(),
    ]);
    let r = run(pool, &script, new_task(pool, 5).await).await;
    assert_eq!(body(&r.result), "A");
    let thinking = script.thinking.lock().unwrap().clone();
    assert_eq!(thinking, [ThinkingPolicy::Allow, ThinkingPolicy::RouterDefault, ThinkingPolicy::Suppress]);
    let last: Value = serde_json::from_str(script.messages().last().unwrap()).unwrap();
    assert_ne!(last["turn_budget"], json!({"directive": ANSWER_DIRECTIVE}), "not the forced-answer turn: {last}");
}

/// The second half of the operator's decision: a 5xx that does not say the
/// backend could not read the model's output fails the task at once, so a
/// backend that is down does not cost every task a second call.
pub(super) async fn any_other_5xx_fails_the_task_at_once(pool: &sqlx::PgPool) {
    let script = Script::raw(&[http_500(RUNNER_DIED), json!({"answer": {"body": "42"}}).to_string()]);
    let r = run(pool, &script, new_task(pool, 5).await).await;
    let d = failed_detail(&r.result);
    assert!(d.starts_with("llm: router: backend returned HTTP 500"), "{d}");
    assert_eq!(script.messages().len(), 1, "not asked again");
    assert_eq!(r.result.failed_llm_calls, 1);
    let failed = failed_rows(pool, r.task_id).await;
    assert_eq!(flags(&failed), [(false, false, true)], "{failed:?}");
}

/// The re-ask met the same 500: a turn makes two calls at most, so the task
/// fails, in words, with the router's error last. After gathering it fails as
/// well: the forced-answer turn is for a turn that ran out of time or room,
/// and this one did neither.
pub(super) async fn a_second_unread_reply_fails_the_task_in_words(pool: &sqlx::PgPool) {
    let script = Script::raw(&[http_500(UNREAD), http_500(UNREAD), json!({"answer": {"body": "42"}}).to_string()]);
    let r = run(pool, &script, new_task(pool, 5).await).await;
    let d = failed_detail(&r.result);
    assert!(d.starts_with("The language model's first reply could not be used, so it was asked again."), "{d}");
    assert!(d.contains("The language model's backend could not read what the model wrote"), "{d}");
    assert!(d.contains("[llm: router: backend returned HTTP 500"), "{d}");
    assert_eq!(script.messages().len(), 2, "asked again once, not twice");
    assert_eq!(r.result.failed_llm_calls, 2);
    let failed = failed_rows(pool, r.task_id).await;
    assert_eq!(flags(&failed), [(false, false, true), (true, true, false)], "{failed:?}");

    let script = Script::raw(&[
        json!({"steps": steps(&[1, 2]), "call": call(1, "a")}).to_string(),
        http_500(UNREAD),
        http_500(UNREAD),
        json!({"tick": tick(1, "invoice A"), "answer": {"body": "A"}}).to_string(),
    ]);
    let r = run(pool, &script, new_task(pool, 5).await).await;
    let d = failed_detail(&r.result);
    assert!(d.contains("The language model's backend could not read what the model wrote"), "{d}");
    assert_eq!(script.messages().len(), 3, "the forced-answer turn is not spent");
}

/// A reply that was shown back with a reason (#945) and whose re-ask met the
/// 500 is not asked a third time. The task fails in the 500's words, since
/// that is the call that ended it.
pub(super) async fn an_unread_re_ask_is_not_asked_a_third_time(pool: &sqlx::PgPool) {
    let script = Script::raw(&["Sure!".into(), http_500(UNREAD), json!({"answer": {"body": "42"}}).to_string()]);
    let r = run(pool, &script, new_task(pool, 5).await).await;
    let d = failed_detail(&r.result);
    assert!(d.contains("The language model's backend could not read what the model wrote"), "{d}");
    assert_eq!(script.messages().len(), 2, "a turn makes two calls at most");
    let failed = failed_rows(pool, r.task_id).await;
    assert_eq!(flags(&failed), [(false, false, true), (true, true, false)], "{failed:?}");
}

/// The forced-answer turn never thinks, and it is asked again all the same:
/// what makes a second call worth it is the sampling, not the thinking.
pub(super) async fn an_unread_forced_answer_is_asked_again_too(pool: &sqlx::PgPool) {
    let script = Script::raw(&[
        json!({"steps": steps(&[1, 2]), "call": call(1, "a")}).to_string(),
        json!({"tick": tick(1, "invoice A"), "call": call(2, "b")}).to_string(),
        http_500(UNREAD),
        json!({"tick": tick(2, "invoice B"), "answer": {"body": "A and B"}}).to_string(),
    ]);
    // max_plans 1 → 2 turns; turn 3 is the forced answer.
    let r = run(pool, &script, new_task(pool, 1).await).await;
    assert_eq!(body(&r.result), "A and B");
    let m = script.messages();
    assert_eq!(m.len(), 4, "the forced-answer turn is asked again");
    assert_eq!(m[2], m[3], "the same turn");
    let last: Value = serde_json::from_str(&m[3]).unwrap();
    assert_eq!(last["turn_budget"], json!({"directive": ANSWER_DIRECTIVE}));
    let failed = failed_rows(pool, r.task_id).await;
    assert_eq!(flags(&failed), [(false, false, false)], "{failed:?}");
}
