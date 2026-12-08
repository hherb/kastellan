//! PG-gated runner-level test for agent-raised L1 promotion (issue 999): a
//! notebook task whose answer carries `l1_insight` runs through the real
//! scheduler, and `runner::drain_lane` must write the `layer = 1` memory row
//! and its `l1.promoted` audit row. `promote_l1` itself is tested in
//! `memory_l1_promote_e2e.rs`, and the loop's capture of the insight in
//! `notebook/run/agent_raised_tests.rs`; this pins the one runner line
//! between them, which no other test reaches.
//!
//! Skips with `[SKIP]` on hosts without Postgres or a reachable supervisor.
//! Run `cargo test -- --nocapture` to see skip lines.

#![cfg(any(target_os = "linux", target_os = "macos"))]

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use kastellan_core::cassandra::review::{ChainReviewStage, NoopReviewStage};
use kastellan_core::cassandra::types::PlannedStep;
use kastellan_core::entity_extraction::NoOpEntityExtractor;
use kastellan_core::memory::embedder::NoOpEmbedder;
use kastellan_core::scheduler::inner_loop::{StepDispatcher, StepOutcome};
use kastellan_core::scheduler::spawn_scheduler;
use kastellan_db::memories::MemoryLayer;
use kastellan_tests_common::scripted_notebook::{answer_reply, ScriptedNotebook};
use kastellan_tests_common::{
    bring_up_pg_cluster, pg_bin_dir_or_skip, skip_if_no_supervisor, unique_suffix, PgCluster,
};

const INSIGHT: &str = "mail.search needs a date range or it pages the whole archive";

/// A fresh cluster, or `None` (skip) when this host has no Postgres or
/// supervisor. Past that point a failure panics: a broken probe or connect
/// must not read as a skip (issue 1005).
async fn bring_up_pg() -> Option<(sqlx::PgPool, PgCluster)> {
    if skip_if_no_supervisor() {
        return None;
    }
    let bin_dir = pg_bin_dir_or_skip()?;
    let service_name = format!("kastellan-l1r-test-pg-{}", unique_suffix());
    let cluster = tokio::task::block_in_place(|| bring_up_pg_cluster(&bin_dir, "l1r-d", "l1r-l", &service_name));
    kastellan_db::probe::run(&cluster.conn_spec, "core", "startup", serde_json::json!({"purpose": "agent-raised-l1-e2e"}))
        .await
        .expect("probe");
    let pool = kastellan_db::pool::connect_runtime_pool(&cluster.conn_spec).await.expect("runtime pool");
    Some((pool, cluster))
}

/// The task makes no call, so the dispatcher is never reached.
struct NoCalls;

#[async_trait]
impl StepDispatcher for NoCalls {
    async fn dispatch_step(&self, _task_id: i64, step: &PlannedStep) -> StepOutcome {
        panic!("this task makes no call, yet {}.{} was dispatched", step.tool, step.method)
    }
}

/// A notebook task answering at once with `l1_insight` [`INSIGHT`] goes
/// through the scheduler; the runner promotes the insight to one `layer = 1`
/// row tagged `agent_raised` with the task's id, and audits it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_completed_answers_l1_insight_is_promoted_by_the_runner() {
    let Some((pool, _cluster)) = bring_up_pg().await else {
        return; // [SKIP]
    };
    // Subscribe BEFORE inserting so the NOTIFY is not missed.
    let mut listener = sqlx::postgres::PgListener::connect_with(&pool).await.expect("PgListener connect");
    listener.listen("tasks_completed").await.expect("LISTEN tasks_completed");
    let task_id = kastellan_db::tasks::insert_pending(
        &pool,
        kastellan_db::tasks::Lane::Fast,
        serde_json::json!({"instruction": "test", "max_plans": 10}),
    )
    .await
    .expect("insert_pending");

    let notebook = ScriptedNotebook::new(|_ctx| {
        let mut reply: serde_json::Value = serde_json::from_str(&answer_reply("done")).unwrap();
        reply["answer"]["l1_insight"] = INSIGHT.into();
        reply.to_string()
    });
    let scheduler = spawn_scheduler(
        pool.clone(),
        Arc::new(notebook),
        Arc::new(ChainReviewStage::new(vec![Arc::new(NoopReviewStage)])),
        Arc::new(NoCalls),
        Arc::new(NoOpEntityExtractor::new()),
        Arc::new(NoOpEmbedder::new()),
        None,
    );
    tokio::time::timeout(Duration::from_secs(10), listener.recv())
        .await
        .expect("timed out waiting for tasks_completed NOTIFY")
        .expect("PgListener recv error");
    // The listener holds a pooled connection: `pool.close()` would wait on it forever.
    drop(listener);
    scheduler.shutdown().await;

    let (state,): (String,) =
        sqlx::query_as("SELECT state FROM tasks WHERE id = $1").bind(task_id).fetch_one(&pool).await.unwrap();
    assert_eq!(state, "completed");

    let rows: Vec<(i64, String, serde_json::Value)> =
        sqlx::query_as("SELECT id, body, metadata FROM memories WHERE layer = $1")
            .bind(MemoryLayer::Index.as_db())
            .fetch_all(&pool)
            .await
            .unwrap();
    assert_eq!(rows.len(), 1, "one layer-1 row: {rows:?}");
    let (memory_id, row_body, meta) = &rows[0];
    assert_eq!(row_body, INSIGHT);
    assert_eq!(meta["source"], "agent_raised", "{meta}");
    assert_eq!(meta["task_id"], task_id, "{meta}");

    let audit = kastellan_db::audit::fetch_since(&pool, 0, 100).await.unwrap();
    let promoted: Vec<_> =
        audit.into_iter().filter(|r| r.actor == "scheduler" && r.action == "l1.promoted").map(|r| r.payload).collect();
    assert_eq!(promoted.len(), 1, "one l1.promoted row: {promoted:?}");
    let p = &promoted[0];
    assert_eq!((p["source"].as_str(), p["action"].as_str()), (Some("agent_raised"), Some("inserted")), "{p}");
    assert_eq!((&p["task_id"], &p["memory_id"]), (&task_id.into(), &(*memory_id).into()), "{p}");

    pool.close().await;
}
