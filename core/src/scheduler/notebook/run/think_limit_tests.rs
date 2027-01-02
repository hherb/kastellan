//! A thinking turn cut off at the operator's time limit (issue 1172,
//! `KASTELLAN_LLM_THINK_TIMEOUT_MS`), through the whole loop: it is asked
//! again once without thinking, and a timeout that was not the limit's is
//! handled as before. Each runs on the cluster
//! `super::tests::the_notebook_loop` brings up.
//!
//! The timeouts are real `reqwest` request timeouts of 150 ms
//! ([`real_request_timeout`]), so a limit of [`LIMIT`] is one the call
//! outran and [`NEVER_REACHED`] one it did not. The scripted model does not
//! shorten its own call: that half is `ceiling::think_timeout`'s, tested
//! there and, through the real agent, in `router_agent_mock_e2e`.

use std::time::{Duration, Instant};

use kastellan_llm_router::ThinkingPolicy;
use serde_json::{json, Value};

use super::ANSWER_DIRECTIVE;
use crate::scheduler::notebook::test_harness::*;

/// A think limit shorter than the scripted timeout's 150 ms.
const LIMIT: Duration = Duration::from_millis(100);
/// A think limit the scripted timeout never reaches.
const NEVER_REACHED: Duration = Duration::from_secs(10);

/// The task's `plan.formulate_failed` rows, oldest first.
async fn failed_rows(pool: &sqlx::PgPool, task_id: i64) -> Vec<Value> {
    rows(pool, task_id, "agent", "plan.formulate_failed").await
}

/// Is `message` the forced-answer turn's?
fn forced(message: &str) -> bool {
    let m: Value = serde_json::from_str(message).unwrap();
    m["turn_budget"] == json!({"directive": ANSWER_DIRECTIVE})
}

fn script_with_limit(replies: &[String], limit: Duration) -> Script {
    let mut script = Script::raw(replies);
    script.think_limit = Some(limit);
    script
}

/// A thinking turn that reaches the limit is asked again once with thinking
/// suppressed, and the task goes on from its reply: the forced-answer turn
/// is not spent (after gathering) and the task does not fail (before).
pub(super) async fn a_turn_cut_at_the_think_limit_is_asked_again_without_thinking(pool: &sqlx::PgPool) {
    let script = script_with_limit(
        &[
            json!({"steps": steps(&[1, 2]), "call": call(1, "a")}).to_string(),
            TIMEOUT.into(),
            json!({"tick": tick(1, "invoice A"), "call": call(2, "b")}).to_string(),
            json!({"tick": tick(2, "invoice B"), "answer": {"body": "A and B"}}).to_string(),
        ],
        LIMIT,
    );
    let r = run(pool, &script, new_task(pool, 5).await).await;
    assert_eq!(body(&r.result), "A and B");
    assert_eq!((r.result.plan_count, r.result.dispatch_count), (3, 2), "the task went on gathering after the cut");
    assert_eq!(r.result.failed_llm_calls, 1);
    let thinking = script.thinking.lock().unwrap().clone();
    assert_eq!(
        thinking,
        [ThinkingPolicy::Allow, ThinkingPolicy::RouterDefault, ThinkingPolicy::Suppress, ThinkingPolicy::RouterDefault],
        "only the re-ask is suppressed: the turn after it thinks again"
    );
    assert!(script.reasks.lock().unwrap().is_empty(), "asked again as it was, not shown back with a reason");
    let m = script.messages();
    assert_eq!(m[1], m[2], "the same turn is asked again");
    assert!(!m.iter().any(|msg| forced(msg)), "the forced-answer turn was never spent");
    let failed = failed_rows(pool, r.task_id).await;
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert_eq!((&failed[0]["request_timeout"], &failed[0]["thinking"]), (&json!(true), &json!(true)), "{}", failed[0]);
    assert_eq!(failed[0]["think_limit_ms"], 100, "the row names the limit the call ran under: {}", failed[0]);
    assert_eq!(failed[0]["retry"], false, "{}", failed[0]);
    let retries: Vec<Value> =
        rows(pool, r.task_id, "agent", "plan.formulate").await.iter().map(|p| p["retry_count"].clone()).collect();
    assert_eq!(retries, [json!(0), json!(1), json!(0)], "the re-asked turn counts its retry");

    // Before anything was gathered the first turn is asked again too: the
    // plan is written without thinking, and later turns think again.
    let script = script_with_limit(
        &[
            TIMEOUT.into(),
            json!({"steps": steps(&[1]), "call": call(1, "a")}).to_string(),
            json!({"tick": tick(1, "invoice A"), "answer": {"body": "A"}}).to_string(),
        ],
        LIMIT,
    );
    let r = run(pool, &script, new_task(pool, 5).await).await;
    assert_eq!(body(&r.result), "A");
    let thinking = script.thinking.lock().unwrap().clone();
    assert_eq!(thinking, [ThinkingPolicy::Allow, ThinkingPolicy::Suppress, ThinkingPolicy::RouterDefault]);
}

/// The re-ask without thinking failed too: the turn is out of room, as a
/// timeout always was. After gathering the forced-answer turn is spent;
/// before it the task fails, saying the model was already asked again.
pub(super) async fn a_cut_turn_whose_re_ask_fails_is_out_of_room(pool: &sqlx::PgPool) {
    let script = script_with_limit(
        &[
            json!({"steps": steps(&[1, 2]), "call": call(1, "a")}).to_string(),
            TIMEOUT.into(),
            TIMEOUT.into(),
            json!({"tick": tick(1, "invoice A"), "answer": {"body": "A"}}).to_string(),
        ],
        LIMIT,
    );
    let r = run(pool, &script, new_task(pool, 5).await).await;
    assert_eq!(body(&r.result), "A");
    assert_eq!(r.result.failed_llm_calls, 2);
    assert!(forced(script.messages().last().unwrap()), "the answer came from the forced turn");
    let failed = failed_rows(pool, r.task_id).await;
    assert_eq!(failed.len(), 2, "{failed:?}");
    assert_eq!(failed[1]["thinking_suppressed_retry"], true, "{}", failed[1]);
    assert_eq!(failed[1]["thinking"], false, "{}", failed[1]);
    assert!(failed[1].get("think_limit_ms").is_none(), "the re-ask did not think, so ran under no limit: {}", failed[1]);

    // The re-ask came back unusable (prose, not a plan): the first call
    // still ran out, so the findings are answered from, not thrown away,
    // and the prose is not shown back (a turn makes at most two calls).
    let script = script_with_limit(
        &[
            json!({"steps": steps(&[1, 2]), "call": call(1, "a")}).to_string(),
            TIMEOUT.into(),
            "Sure! Here is what I found.".into(),
            json!({"tick": tick(1, "invoice A"), "answer": {"body": "A"}}).to_string(),
        ],
        LIMIT,
    );
    let r = run(pool, &script, new_task(pool, 5).await).await;
    assert_eq!(body(&r.result), "A");
    assert_eq!(r.result.failed_llm_calls, 2);
    assert!(script.reasks.lock().unwrap().is_empty(), "no third call for this turn");
    assert!(forced(script.messages().last().unwrap()), "the answer came from the forced turn");

    let script = script_with_limit(&[TIMEOUT.into(), TIMEOUT.into()], LIMIT);
    let r = run(pool, &script, new_task(pool, 5).await).await;
    let Outcome::Failed(d) = &r.result.outcome else { panic!("{:?}", r.result.outcome) };
    assert!(
        d.starts_with("The language model thought past its time limit, so it was asked again without thinking. "),
        "{d}"
    );
    assert!(d.contains("ran out of time before it finished planning"), "the timeout's own wording: {d}");
    assert!(d.contains("timed out"), "the timeout query still finds it: {d}");
    assert_eq!(script.messages().len(), 2, "asked again once, not twice");
}

/// A timeout the limit did not cause is not asked again: it is the task's
/// time that ran out, and the forced-answer turn answers as it always did.
pub(super) async fn a_timeout_that_is_not_the_limits_is_not_asked_again(pool: &sqlx::PgPool) {
    let gather_then_time_out = [
        json!({"steps": steps(&[1, 2]), "call": call(1, "a")}).to_string(),
        TIMEOUT.into(),
        json!({"tick": tick(1, "invoice A"), "answer": {"body": "A"}}).to_string(),
    ];

    // The call timed out well before the limit.
    let script = script_with_limit(&gather_then_time_out, NEVER_REACHED);
    let r = run(pool, &script, new_task(pool, 5).await).await;
    assert_eq!(body(&r.result), "A");
    let m = script.messages();
    assert_eq!(m.len(), 3, "no re-ask");
    assert!(forced(&m[2]), "the forced-answer turn answered: {}", m[2]);
    let failed = failed_rows(pool, r.task_id).await;
    assert_eq!(failed[0]["think_limit_ms"], 10_000, "{}", failed[0]);

    // The turn that timed out did not think (a backend configured not to,
    // and a routine turn): it ran under no limit, however long it took.
    let mut script = script_with_limit(&gather_then_time_out, LIMIT);
    script.thinks = false;
    let r = run(pool, &script, new_task(pool, 5).await).await;
    assert_eq!(body(&r.result), "A");
    let m = script.messages();
    assert_eq!(m.len(), 3, "no re-ask");
    assert!(forced(&m[2]), "{}", m[2]);
    let failed = failed_rows(pool, r.task_id).await;
    assert_eq!(failed[0]["thinking"], false, "{}", failed[0]);
    assert!(failed[0].get("think_limit_ms").is_none(), "{}", failed[0]);

    // The task's deadline passed while the turn thought: the next turn is
    // the forced answer anyway, so the cut turn is not asked again first.
    let mut script = script_with_limit(&gather_then_time_out, LIMIT);
    script.late_turn = Some(1);
    let mut ctx = new_task(pool, 5).await;
    ctx.deadline = Some(Instant::now() + LATE_DEADLINE);
    let r = run(pool, &script, ctx).await;
    assert_eq!(body(&r.result), "A");
    let m = script.messages();
    assert_eq!(m.len(), 3, "no re-ask past the deadline");
    assert!(forced(&m[2]), "{}", m[2]);
    assert_eq!(r.result.failed_llm_calls, 1);
}
