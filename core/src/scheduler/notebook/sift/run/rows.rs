//! A sift's audit rows (#922, K12): `sift.started`, the `sift.finished` of
//! a sift an error ended, and the `injection.blocked` row of each block the
//! sift's own screen made. All best-effort: losing a row must not fail the
//! task. Moved out of `run.rs` unchanged to keep it under the size cap.

use std::time::Instant;

use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use sqlx::PgPool;

use super::super::params::{read_key, ScrapRef, SiftParams};
use super::super::summary::Stop;
use super::super::table::Counts;
use super::ACTION_SIFT_FINISHED;
use crate::scheduler::agent::FormulationMeta;
use crate::scheduler::audit::SCHEDULER_AUDIT_ACTOR;
use crate::scheduler::inner_loop::llm_failure::FAILED_ROW_ERROR_CHARS;
use crate::scheduler::inner_loop::{notebook_block_audit_payload, InnerLoopError, SinkBlock, TaskContext};

/// An error as a sift's audit row holds it (`sorter_error`,
/// `sorter_retry_error`, an error stop's `error`): its text, cut to
/// [`FAILED_ROW_ERROR_CHARS`] characters. A router error can embed up to
/// 1 KiB of a backend's response; the row needs the kind of failure. Pure.
pub(super) fn row_error(e: &dyn std::fmt::Display) -> String {
    e.to_string().chars().take(FAILED_ROW_ERROR_CHARS).collect()
}

/// The `sift.started` row; `reads` is the plan's count. When no reads plan
/// runs (`costed`: none planned, or the reply was late) there is no
/// `plan.formulate` row for this turn, so this one carries the turn's model cost.
/// For the same reason it names the floor ([`name_floor`]).
pub(super) fn started_payload(
    ctx: &TaskContext,
    scrap: &ScrapRef,
    p: &SiftParams,
    items: usize,
    reads: usize,
    costed: bool,
    meta: &FormulationMeta,
) -> Value {
    let mut v = json!({
        "task_id": ctx.task_id, "plan_count": ctx.plan_count, "scrapbook": scrap.to_string(),
        "criterion_sha256": format!("{:x}", Sha256::digest(p.keep_if.as_bytes())),
        "items": items, "reads": reads,
        "read_methods": p.read.iter().map(|t| read_key(&t.tool, &t.method)).collect::<Vec<_>>(),
        // The planner-written templates, in `read_methods`' order: without
        // them a sift that made no reads cannot be diagnosed (#956).
        "read_parameters": p.read.iter().map(|t| &t.parameters).collect::<Vec<_>>(),
    });
    name_floor(&mut v, ctx);
    if costed {
        v["latency_ms"] = json!(meta.latency_ms);
        v["llm_usage"] = serde_json::to_value(&meta.usage).expect("CompletionStats serialises");
    }
    v
}

/// Add the task's classification floor and who set it to `row`, in the keys of
/// a `plan.formulate` row: the sift may just have raised it, and a turn whose
/// sift was refused or made no reads has no such row (issue 1165).
pub(super) fn name_floor(row: &mut Value, ctx: &TaskContext) {
    row["classification_floor"] = json!(ctx.classification_floor.as_pascal_str());
    row["classification_floor_source"] = json!(ctx.classification_floor_source.as_snake_str());
}

/// The `sift.finished` row of a sift an error ended (#956): without it a
/// `sift.started` stands alone. `rows_unwritten` counts the kept and
/// withheld rows the scrapbook did not get; `head` is the row's start (the
/// task, the scrapbook, `over_older`). Returns `e`, for the caller to fail with.
pub(super) async fn error_stop(
    pool: &PgPool,
    ctx: &TaskContext,
    mut head: Value,
    started: Instant,
    counts: &Counts,
    rows_unwritten: usize,
    e: InnerLoopError,
) -> InnerLoopError {
    let error = row_error(&e);
    tracing::warn!(task_id = ctx.task_id, error = %error, rows_unwritten, "sift: an error ended the sift");
    for (k, v) in [
        ("stopped", json!(Stop::Error.as_str())),
        ("error", json!(error)),
        ("looked_at", json!(counts.looked_at)),
        ("kept", json!(counts.kept)),
        ("rows_unwritten", json!(rows_unwritten)),
        ("ms", json!(started.elapsed().as_millis() as u64)),
    ] {
        head[k] = v;
    }
    audit(pool, ACTION_SIFT_FINISHED, head).await;
    e
}

/// Best-effort, like the other loop rows: losing one must not fail the task.
pub(super) async fn audit(pool: &PgPool, action: &str, payload: Value) {
    if let Err(e) = kastellan_db::audit::insert(pool, SCHEDULER_AUDIT_ACTOR, action, payload).await {
        tracing::error!(error = %e, action, "sift audit insert failed");
    }
}

/// A `policy / injection.blocked` row per block a sift's own screen made:
/// no other screen saw that text at that cap. Best-effort.
pub(super) async fn audit_blocks(pool: &PgPool, task_id: i64, step: u32, part: &str, blocks: &[SinkBlock]) {
    for block in blocks {
        let payload = notebook_block_audit_payload(task_id, step, part, block);
        if let Err(e) = kastellan_db::audit::insert(pool, "policy", "injection.blocked", payload).await {
            tracing::error!(task_id, error = %e, "sift injection.blocked audit insert failed");
        }
    }
}
