//! An approval covers the same call described in other words (issue 1082).

use super::*;

/// The planner writes a call's `returns` and `done_when` afresh on every
/// turn. Neither changes what runs, so the operator must not be asked again.
/// A call with other `parameters` still is asked about:
/// `a_different_replan_raises_a_second_ask_rather_than_riding_the_first_approval`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_approval_covers_the_same_call_in_other_words() {
    let Some((pool, _cluster)) = bring_up_pg("reworded").await else {
        return; // [SKIP]
    };
    let task_id = seed_task(&pool).await;
    let turn = Mutex::new(0);
    let nb = ScriptedNotebook::new(move |_ctx| {
        let mut n = turn.lock().unwrap();
        *n += 1;
        let (returns, done_when) = match *n {
            1 => ("the invoice PDF's text", "the text is read"),
            2 => ("text of the invoice", "I have the invoice's text"),
            _ => return answer_reply("ok"),
        };
        let step = PlannedStep { returns: returns.into(), done_when: done_when.into(), ..step_with_param(1) };
        call_reply(1, &step)
    });
    let escalate = || Verdict::Escalate("needs a human".to_string(), Severity::High);
    let handle = spawn_with(&pool, Arc::new(nb), scripted(vec![escalate(), escalate()]));
    assert_eq!(await_state(&pool, task_id, "awaiting_operator", 20).await, "awaiting_operator");
    let ask = kastellan_db::asks::list_pending(&pool, 10).await.expect("list")[0].clone();
    let approve = serde_json::json!({"choice": "approve"});
    assert!(kastellan_db::asks::resolve(&pool, ask.id, "operator", &approve).await.expect("resolve"));
    let state = await_state(&pool, task_id, "completed", 20).await;
    assert_eq!((state.as_str(), count_asks_for(&pool, task_id).await), ("completed", 1));
    assert_eq!(count_audit_rows(&pool, ACTION_ASK_APPROVAL_APPLIED, task_id).await, 1);
    handle.shutdown().await;
}
