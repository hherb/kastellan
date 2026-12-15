//! What an operator-answered ask must not lose: the task's classification
//! (#713).
//!
//! The suspended run called step 1, which raised the task's floor to
//! `Personal` and was itself classified `ClinicalConfidential`, then
//! escalated on step 2. The task's payload names no floor, so anything the
//! resumed run knows about its class came back through the ask.

use super::*;

/// [`call_with_param`]`(1)`, raising the floor to `Personal` and handling
/// `ClinicalConfidential` data. The two differ on purpose: the floor is what
/// a resumed run goes on at, the step's class is what it must still count
/// once its history is gone.
fn raising_call() -> String {
    let mut reply: serde_json::Value = serde_json::from_str(&call_with_param(1)).unwrap();
    reply["call"]["floor_request"] = serde_json::json!("Personal");
    reply["call"]["classification"] = serde_json::json!("ClinicalConfidential");
    reply.to_string()
}

/// How a task ended, and what its rows say about its class.
struct Resumed {
    state: String,
    asks: i64,
    /// `(floor, source)` of every `plan.formulate` row, oldest first.
    floors: Vec<(String, String)>,
    task: kastellan_db::tasks::Task,
    turn_class: Option<String>,
}

/// Run the task above to its suspension, apply `damage` (SQL over
/// `asks.resume_state`) to the stored state, approve, and wait for `want`.
/// The resumed run calls step 2 again, then answers.
async fn resume_with(label: &str, verdicts: Vec<Verdict>, damage: Option<&str>, want: &str) -> Option<Resumed> {
    let (pool, _cluster) = bring_up_pg(label).await?;
    let task_id = seed_channel_task(&pool).await;
    let turn = Mutex::new(0);
    let nb = ScriptedNotebook::new(move |_ctx| {
        let mut n = turn.lock().unwrap();
        *n += 1;
        match *n {
            1 => raising_call(),
            2 | 3 => call_with_param(2),
            _ => answer_reply("ok"),
        }
    });
    let handle = spawn_with(&pool, Arc::new(nb), scripted(verdicts));
    assert_eq!(await_state(&pool, task_id, "awaiting_operator", 20).await, "awaiting_operator");
    let ask = kastellan_db::asks::list_pending(&pool, 10).await.expect("list")[0].clone();
    if let Some(expr) = damage {
        // The test's own constant, never input: `AssertSqlSafe` says so.
        let sql = format!("UPDATE asks SET resume_state = {expr} WHERE id = $1");
        let done = sqlx::query(sqlx::AssertSqlSafe(sql)).bind(ask.id).execute(&pool).await.expect("damage");
        assert_eq!(done.rows_affected(), 1);
    }
    let approve = serde_json::json!({"choice": "approve"});
    assert!(kastellan_db::asks::resolve(&pool, ask.id, "operator", &approve).await.expect("resolve"));
    let state = await_state(&pool, task_id, want, 30).await;

    let floors = sqlx::query_as(
        "SELECT payload->>'classification_floor', payload->>'classification_floor_source' \
         FROM audit_log WHERE action = 'plan.formulate' AND payload->>'task_id' = $1::text ORDER BY id",
    )
    .bind(task_id)
    .fetch_all(&pool)
    .await
    .expect("read plan.formulate rows");
    let turn_class = sqlx::query_scalar("SELECT turn_record->>'data_class' FROM tasks WHERE id = $1")
        .bind(task_id)
        .fetch_one(&pool)
        .await
        .expect("read turn_record");
    let asks = count_asks_for(&pool, task_id).await;
    let task = tasks::get(&pool, task_id).await.expect("get").expect("a task");
    handle.shutdown().await;
    Some(Resumed { state, asks, floors, task, turn_class })
}

fn escalate() -> Verdict {
    Verdict::Escalate("needs a human".to_string(), Severity::High)
}

fn floor(class: &str) -> (String, String) {
    (class.to_string(), "agent_raised".to_string())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_resumed_run_goes_on_at_the_floor_it_was_suspended_at() {
    // Step 2 escalates on both runs. The call declares `Public` and is lifted
    // to the floor, so the approved digest only covers the replan when both
    // runs have the same floor; a lost one asks the operator twice.
    let verdicts = vec![Verdict::Approve, escalate(), escalate()];
    let Some(r) = resume_with("floor-kept", verdicts, None, "completed").await else { return };
    assert_eq!((r.state.as_str(), r.asks), ("completed", 1), "{:?}", r.floors);
    assert_eq!(r.floors, vec![floor("Personal"); 4], "two turns before the suspension, two after");
    assert_eq!(r.turn_class.as_deref(), Some("ClinicalConfidential"));
}

/// The call that raises the floor is itself the one escalated. The resumed
/// run is shown the raised floor, so it makes the same call with no
/// `floor_request`: the approval must still cover it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_approved_floor_raising_call_is_covered_without_asking_for_the_raise_again() {
    let Some((pool, _cluster)) = bring_up_pg("floor-raiser").await else { return };
    let task_id = seed_task(&pool).await;
    let turn = Mutex::new(0);
    let nb = ScriptedNotebook::new(move |_ctx| {
        let mut n = turn.lock().unwrap();
        *n += 1;
        let mut reply: serde_json::Value = serde_json::from_str(&raising_call()).unwrap();
        match *n {
            1 => reply["call"]["floor_request"] = serde_json::json!("ClinicalConfidential"),
            2 => drop(reply["call"].as_object_mut().unwrap().remove("floor_request")),
            _ => return answer_reply("ok"),
        }
        reply.to_string()
    });
    let handle = spawn_with(&pool, Arc::new(nb), scripted(vec![escalate(), escalate()]));
    assert_eq!(await_state(&pool, task_id, "awaiting_operator", 20).await, "awaiting_operator");
    let ask = kastellan_db::asks::list_pending(&pool, 10).await.expect("list")[0].clone();
    let approve = serde_json::json!({"choice": "approve"});
    assert!(kastellan_db::asks::resolve(&pool, ask.id, "operator", &approve).await.expect("resolve"));
    let state = await_state(&pool, task_id, "completed", 30).await;
    assert_eq!((state.as_str(), count_asks_for(&pool, task_id).await), ("completed", 1));
    handle.shutdown().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_resumed_run_that_lost_its_history_goes_on_at_the_class_it_had_touched() {
    let verdicts = vec![Verdict::Approve, escalate()];
    let lost = "jsonb_set(resume_state, '{plans}', '[7]')";
    let Some(r) = resume_with("floor-lost-plans", verdicts, Some(lost), "completed").await else { return };
    assert_eq!(r.state, "completed");
    assert_eq!(r.floors[2..], vec![floor("ClinicalConfidential"); 2], "{:?}", r.floors);
    assert_eq!(
        r.turn_class.as_deref(),
        Some("ClinicalConfidential"),
        "the next turn of the conversation inherits this, and step 1's plan is gone",
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_resumed_run_whose_class_is_unreadable_fails_before_it_plans() {
    let verdicts = vec![Verdict::Approve, escalate()];
    let bad = "jsonb_set(resume_state, '{classification_floor}', '\"TopSecret\"')";
    let Some(r) = resume_with("floor-unreadable", verdicts, Some(bad), "failed").await else { return };
    assert_eq!((r.state.as_str(), r.floors.len()), ("failed", 2), "no turn after the approval");
    let result = r.task.result.expect("a failed task says why").to_string();
    assert!(result.contains("classification"), "{result}");
}
