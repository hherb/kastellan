//! A backend that answers a sorter call with HTTP 500 because it could not
//! read what the model wrote (issue 1117), through the whole sift. The rule
//! that tells such a body from any other 5xx is pinned in
//! `inner_loop/llm_failure/unread_reply.rs`, and the decision to ask again in
//! `sift/run/sort_call.rs`; these legs pin what the sift does with it. Each
//! runs on the cluster [`super::the_sift_loop`] brings up.

use serde_json::{json, Value};

use super::*;

/// The body of the one sorter call seen to fail this way: DGX task 558, the
/// model trial of 2026-12-07 (`qwen4:35b-a3b` on Ollama, experiment #43).
/// Ollama escapes `<` and `>` in its JSON.
const UNREAD: &str = "{\"error\":{\"message\":\"XML syntax error on line 4: element \\u003cfunction\\u003e closed by \\u003c/parameter\\u003e\",\"type\":\"api_error\",\"param\":null,\"code\":null}}\n";
/// A 500 that says nothing about the model's output.
const RUNNER_DIED: &str = "{\"error\":{\"message\":\"llama runner process has terminated: signal: killed\",\"type\":\"api_error\",\"param\":null,\"code\":null}}\n";

/// A scripted sorter call the backend answers with HTTP 500 and `body`.
fn http_500(body: &str) -> String {
    format!("{BACKEND_500}{body}")
}

/// A sift over `m1`, `m2`, `m3` with no reads, whose sorter answers `replies`
/// in order.
fn sifting(replies: &[String]) -> Script {
    let script = Script::new(&three_turns(&["m1", "m2", "m3"], None));
    *script.sorter_replies.lock().unwrap() = replies.iter().cloned().collect();
    script
}

/// `sift.finished`'s `sorter_calls`, `sorter_retries` and `sorter_error`.
fn sorter_facts(finished: &Value) -> (Value, Value, Value) {
    (finished["sorter_calls"].clone(), finished["sorter_retries"].clone(), finished["sorter_error"].clone())
}

/// The issue's own case: the sorter's call about one item met the 500, and
/// the sift stopped there with the items after it not looked at. The same
/// call is now made again once, and its reply decides the item. Each item
/// has its own second call: two items can each meet the 500 in one sift.
pub(super) async fn a_sorter_call_the_backend_could_not_read_is_asked_again(pool: &sqlx::PgPool) {
    let script =
        sifting(&[http_500(UNREAD), keep(1).to_string(), no().to_string(), http_500(UNREAD), keep(3).to_string()]);
    let r = run(pool, &script, new_task(pool, 5).await).await;
    let seen = summary_seen(&script, 2);
    assert!(seen.get("stopped").is_none(), "the sift went through the whole list: {seen}");
    assert_eq!((seen["looked_at"].clone(), seen["kept"].clone(), seen["remaining"].clone()), (json!(3), json!(2), json!(0)), "{seen}");
    assert_eq!(rows(pool, r.task_id, 2).await.len(), 2, "m1 and m3 are kept");
    let sorted = script.sorted.lock().unwrap().clone();
    assert_eq!(sorted.len(), 5, "three items, two of them asked twice");
    assert_eq!((&sorted[0], &sorted[3]), (&sorted[1], &sorted[4]), "the same item is asked again, as it was");
    assert_ne!(sorted[1], sorted[2], "and then the next item");
    // Both failed calls are counted; the planner's summary does not change.
    assert_eq!(r.result.failed_llm_calls, 2);
    assert!(seen.get("sorter_retries").is_none(), "the planner's summary is unchanged: {seen}");
    let finished = finished_row(pool, r.task_id).await;
    assert_eq!(sorter_facts(&finished), (json!(5), json!(2), Value::Null), "a call asked again with success leaves no error: {finished}");
    // What the backend said is kept, or a wrongly matched 5xx would leave no trace.
    assert!(finished["sorter_retry_error"].as_str().is_some_and(|e| e.contains("XML syntax error")), "{finished}");
}

/// The other half of the rule, as for the planner (issue 1113): a 5xx that
/// does not say the backend could not read the model's output stops the sift
/// at once. A backend that is down will be down for the next item too.
pub(super) async fn any_other_sorter_5xx_stops_the_sift_at_once(pool: &sqlx::PgPool) {
    let script = sifting(&[keep(1).to_string(), http_500(RUNNER_DIED), keep(2).to_string()]);
    let r = run(pool, &script, new_task(pool, 5).await).await;
    let seen = summary_seen(&script, 2);
    assert_eq!((seen["stopped"].clone(), seen["looked_at"].clone(), seen["next_from"].clone()), (json!("sorter_failed"), json!(1), json!(1)), "{seen}");
    assert_eq!(script.sorted.lock().unwrap().len(), 2, "not asked again");
    assert_eq!(r.result.failed_llm_calls, 1);
    let finished = finished_row(pool, r.task_id).await;
    assert_eq!((finished["sorter_calls"].clone(), finished["sorter_retries"].clone()), (json!(2), json!(0)), "{finished}");
    assert!(finished["sorter_error"].as_str().is_some_and(|e| e.contains("backend returned HTTP 500")), "{finished}");
    assert_eq!(finished["sorter_retry_error"], Value::Null, "no call was made again: {finished}");
}

/// The second call met the same 500: an item has two calls at most, so the
/// sift stops as it did before. The item is not counted, so `next_from` is
/// where it is, and what was kept before it stays.
pub(super) async fn a_second_unread_sorter_reply_stops_the_sift_and_its_item_is_next(pool: &sqlx::PgPool) {
    let script = sifting(&[keep(1).to_string(), http_500(UNREAD), http_500(UNREAD), keep(2).to_string()]);
    let r = run(pool, &script, new_task(pool, 5).await).await;
    let seen = summary_seen(&script, 2);
    assert_eq!(seen["stopped"], json!("sorter_failed"), "{seen}");
    assert_eq!((seen["looked_at"].clone(), seen["remaining"].clone(), seen["next_from"].clone()), (json!(1), json!(2), json!(1)), "m2 is next: {seen}");
    assert_eq!(rows(pool, r.task_id, 2).await.len(), 1, "what was kept before the failure stays");
    assert_eq!(script.sorted.lock().unwrap().len(), 3, "asked again once, not twice");
    assert_eq!(r.result.failed_llm_calls, 2, "both failed calls are counted");
    let finished = finished_row(pool, r.task_id).await;
    assert_eq!((finished["sorter_calls"].clone(), finished["sorter_retries"].clone()), (json!(3), json!(1)), "{finished}");
    assert!(finished["sorter_error"].as_str().is_some_and(|e| e.contains("XML syntax error")), "the second call's error: {finished}");
    assert!(finished["sorter_retry_error"].as_str().is_some_and(|e| e.contains("XML syntax error")), "and the first call's: {finished}");

    // The second call can fail another way. Each error is kept under its own
    // name: `sorter_error` is always the call that stopped the sift.
    let script = sifting(&[http_500(UNREAD), http_500(RUNNER_DIED), keep(1).to_string()]);
    let r = run(pool, &script, new_task(pool, 5).await).await;
    let seen = summary_seen(&script, 2);
    assert_eq!((seen["stopped"].clone(), seen["looked_at"].clone()), (json!("sorter_failed"), json!(0)), "{seen}");
    let finished = finished_row(pool, r.task_id).await;
    assert!(finished["sorter_error"].as_str().is_some_and(|e| e.contains("llama runner")), "{finished}");
    assert!(finished["sorter_retry_error"].as_str().is_some_and(|e| e.contains("XML syntax error")), "{finished}");
}

/// A call that fails once the deadline has passed is the deadline's stop
/// (PR #1036's review), whatever the backend said: there is no time left for
/// a second call.
pub(super) async fn an_unread_sorter_reply_past_the_deadline_is_not_asked_again(pool: &sqlx::PgPool) {
    let mut script = sifting(&[http_500(UNREAD), keep(1).to_string()]);
    script.late_sort = Some(0);
    let mut ctx = new_task(pool, 5).await;
    ctx.deadline = Some(Instant::now() + LATE_DEADLINE);
    let r = run(pool, &script, ctx).await;
    let sorted = script.sorted.lock().unwrap().len();
    assert!(sorted > 0, "{LATE_CALL_NOT_MADE}");
    assert_eq!(sorted, 1, "not asked again past the deadline");
    let seen = summary_seen(&script, 2);
    assert_eq!((seen["stopped"].clone(), seen["remaining"].clone()), (json!("time"), json!(3)), "{seen}");
    let finished = finished_row(pool, r.task_id).await;
    assert_eq!((finished["sorter_calls"].clone(), finished["sorter_retries"].clone()), (json!(1), json!(0)), "{finished}");
    assert_eq!(finished["sorter_retry_error"], Value::Null, "{finished}");
}
