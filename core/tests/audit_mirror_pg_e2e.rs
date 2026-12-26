//! PG-gated e2e for the audit mirror's place in `audit_log`, through the
//! daemon's own door (`spawn_mirror`) and a real Postgres:
//!
//! - issue 1120: a second start goes on where the first stopped. Before the
//!   fix every start wrote the whole table to the JSONL files again.
//! - issue 1096: a row that commits after a row with a higher id is still
//!   written. Here the order is made on purpose, with one transaction held
//!   open across another's commit.
//!
//! The orders themselves, and the ones that are awkward to make with a real
//! database (another database's files, a restored table, a stop in the
//! middle of a drain), are unit tests beside the code
//! (`core/src/audit_mirror/drain/tests.rs`). Skip-as-pass without a
//! supervisor or Postgres; `bash scripts/run-e2e-gate.sh pg` demands it.

#![cfg(any(target_os = "linux", target_os = "macos"))]

use std::path::Path;
use std::time::{Duration, Instant};

use kastellan_core::audit_mirror::spawn_mirror;
use kastellan_db::audit;
use kastellan_tests_common::{
    bring_up_pg_cluster, pg_bin_dir_or_skip, skip_if_no_supervisor, unique_suffix,
};

/// The id of every line in every `audit-*.jsonl` file, files by name and
/// lines in their order. A line that is not a JSON object with an integer
/// `id` fails the test: a reader could not use it either.
fn ids_on_disk(state_dir: &Path) -> Vec<i64> {
    let mut files: Vec<_> = std::fs::read_dir(state_dir)
        .expect("read the state dir")
        .map(|entry| entry.expect("a dir entry").path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("audit-") && name.ends_with(".jsonl"))
        })
        .collect();
    files.sort();
    let mut ids = Vec::new();
    for file in files {
        let body = std::fs::read_to_string(&file).expect("read an audit file");
        for line in body.lines() {
            let value: serde_json::Value = serde_json::from_str(line)
                .unwrap_or_else(|e| panic!("{file:?}: a line no reader can parse ({e}): {line:?}"));
            ids.push(value["id"].as_i64().expect("an integer id"));
        }
    }
    ids
}

/// How often `id` is in the files.
fn times_on_disk(state_dir: &Path, id: i64) -> usize {
    ids_on_disk(state_dir).iter().filter(|on_disk| **on_disk == id).count()
}

async fn eventually(what: &str, cond: impl Fn() -> bool) {
    // Above the mirror's own 5 s catch-up tick, so a lost NOTIFY is no flake.
    let deadline = Instant::now() + Duration::from_secs(20);
    while !cond() {
        assert!(Instant::now() < deadline, "timed out waiting for: {what}");
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
}

async fn insert(pool: &sqlx::PgPool, action: &str) -> i64 {
    audit::insert(pool, "test", action, serde_json::json!({})).await.expect("audit insert")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_restarted_mirror_goes_on_where_it_stopped_and_writes_a_late_commit() {
    if skip_if_no_supervisor() {
        return;
    }
    let Some(bin_dir) = pg_bin_dir_or_skip() else { return };
    let suffix = unique_suffix();
    let cluster = bring_up_pg_cluster(
        &bin_dir,
        "amir-d",
        "amir-l",
        &format!("kastellan-supervisor-test-pg-amir-{suffix}"),
    );
    kastellan_db::probe::run(
        &cluster.conn_spec,
        "core",
        "startup",
        serde_json::json!({"version": "test", "purpose": "audit-mirror-e2e"}),
    )
    .await
    .expect("probe");
    let pool = kastellan_db::pool::connect_runtime_pool(&cluster.conn_spec).await.expect("pool");
    let state = tempfile::tempdir().expect("a state dir");
    let dir = state.path();

    // ---------- a first start: the table as it stands, each row once ----------
    let mut newest = 0;
    for n in 0..5 {
        newest = insert(&pool, &format!("before.{n}")).await;
    }
    let in_table: Vec<i64> =
        audit::fetch_since(&pool, 0, 1000).await.expect("fetch").iter().map(|r| r.id).collect();
    assert!(in_table.len() >= 6, "the probe's row and five more: {in_table:?}");

    let mirror = spawn_mirror(pool.clone(), dir.to_path_buf()).await.expect("first start");
    eventually("the first start's rows", || ids_on_disk(dir).contains(&newest)).await;
    mirror.shutdown().await;
    assert_eq!(ids_on_disk(dir), in_table, "the whole table, once, in order");

    // ---------- issue 1120: a second start goes on, it does not begin again ----------
    let while_stopped = insert(&pool, "while.stopped").await;
    let mirror = spawn_mirror(pool.clone(), dir.to_path_buf()).await.expect("second start");
    let after_restart = insert(&pool, "after.restart").await;
    eventually("the rows since the first stop", || ids_on_disk(dir).contains(&after_restart)).await;
    let mut expected = in_table.clone();
    expected.extend([while_stopped, after_restart]);
    assert_eq!(
        ids_on_disk(dir),
        expected,
        "a second start writes the rows that came since, and no row a second time"
    );

    // ---------- issue 1096: the lower id commits after the higher ----------
    let mut slow = pool.begin().await.expect("begin the slow transaction");
    let lower = audit::insert(&mut *slow, "test", "commits.late", serde_json::json!({}))
        .await
        .expect("insert in the open transaction");
    let higher = insert(&pool, "commits.first").await;
    assert!(lower < higher, "the open transaction took its id first: {lower} < {higher}");
    eventually("the row that committed first", || ids_on_disk(dir).contains(&higher)).await;
    assert_eq!(times_on_disk(dir, lower), 0, "not committed, not mirrored");

    slow.commit().await.expect("commit the slow transaction");
    eventually("the row that committed late", || ids_on_disk(dir).contains(&lower)).await;

    // Room for a wrong second copy (one catch-up tick and a bit).
    tokio::time::sleep(Duration::from_secs(6)).await;
    mirror.shutdown().await;
    expected.extend([higher, lower]);
    assert_eq!(ids_on_disk(dir), expected, "the late row after the other, each once");

    // ---------- a rolled-back id is not waited for at a third start ----------
    let mut undone = pool.begin().await.expect("begin");
    let never = audit::insert(&mut *undone, "test", "rolled.back", serde_json::json!({}))
        .await
        .expect("insert");
    undone.rollback().await.expect("roll back");
    let last = insert(&pool, "after.rollback").await;
    let mirror = spawn_mirror(pool.clone(), dir.to_path_buf()).await.expect("third start");
    eventually("the row after the rolled-back one", || ids_on_disk(dir).contains(&last)).await;
    mirror.shutdown().await;
    expected.push(last);
    assert_eq!(ids_on_disk(dir), expected);
    assert_eq!(times_on_disk(dir, never), 0, "a rolled-back row is in no file");

    pool.close().await;
}
