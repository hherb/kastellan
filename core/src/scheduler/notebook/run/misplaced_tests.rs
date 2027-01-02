//! A reply with one field out of place, through the loop (issue 1165). The
//! rules are pinned in `reply/tests/misplaced.rs`; these legs pin that such a
//! reply costs no second model call and that what it asked for happens. Each
//! runs on the cluster `super::tests::the_notebook_loop` brings up.

use serde_json::{json, Value};

use crate::scheduler::notebook::test_harness::*;

/// A call for a step nothing lists: the step is written into the notebook
/// from the call, it is the current one while its result is shown, and the
/// step that was pending is still there after it.
pub(super) async fn a_call_for_an_unlisted_step_runs_and_its_result_is_shown(pool: &sqlx::PgPool) {
    let script = Script::new(&[
        json!({"steps": steps(&[1, 2]), "call": call(1, "a")}),
        json!({"tick": tick(1, "one hit"), "call": call(9, "b")}),
        json!({"tick": tick(9, "its detail"), "call": call(2, "c")}),
        json!({"tick": tick(2, "the rest"), "answer": {"body": "done"}}),
    ]);
    let r = run(pool, &script, new_task(pool, 5).await).await;
    assert_eq!(body(&r.result), "done");
    assert_eq!(r.result.failed_llm_calls, 0, "the reply was usable as it came");
    assert!(script.reasks.lock().unwrap().is_empty(), "no re-ask");
    assert_eq!(*r.tools.dispatched.lock().unwrap(), ["a", "b", "c"]);

    let shown: Value = serde_json::from_str(&script.messages()[2]).unwrap();
    let current = &shown["current_step"];
    assert_eq!((&current["id"], &current["purpose"]), (&json!(9), &json!("r")), "{shown:#}");
    assert_eq!(current["last_result"]["call"]["method"], "b", "its result is shown: {shown:#}");
    let listed: Vec<&Value> = shown["notebook"]["steps"].as_array().unwrap().iter().map(|s| &s["id"]).collect();
    assert_eq!(listed, [&json!(1), &json!(9), &json!(2)], "{shown:#}");
}

/// The stray bracket that ended a task (campaign 20270101T011315,
/// `mail.no_answer`): the reply is used, tick and call.
pub(super) async fn a_reply_with_a_stray_bracket_is_used(pool: &sqlx::PgPool) {
    let good = json!({"tick": tick(1, "one hit"), "call": call(2, "b")}).to_string();
    // Keys are written in order of their names, so the call comes first.
    let stray = good.replacen("},\"tick\"", "}],\"tick\"", 1);
    assert_ne!(good, stray, "the test's own precondition: {good}");
    let script = Script::raw(&[
        json!({"steps": steps(&[1, 2]), "call": call(1, "a")}).to_string(),
        stray,
        json!({"tick": tick(2, "the rest"), "answer": {"body": "done"}}).to_string(),
    ]);
    let r = run(pool, &script, new_task(pool, 5).await).await;
    assert_eq!(body(&r.result), "done");
    assert!(script.reasks.lock().unwrap().is_empty(), "no re-ask");
    assert_eq!(*r.tools.dispatched.lock().unwrap(), ["a", "b"]);
    assert!(script.messages()[2].contains("one hit"), "what its tick found is in the notebook");
}
