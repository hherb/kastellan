//! Append-only audit-log writes and reads.
//!
//! ## Where rows come from
//!
//! Write sites are many and growing — the daemon's bring-up row
//! ([`crate::probe::run`]), every tool call (`core::tool_host::dispatch`),
//! memory writes, egress verdicts, secrets administration, channel I/O.
//! An enumeration here only ever went stale (it said "exactly two" long
//! after there were twenty). The invariant worth stating is that **every
//! one of them goes through [`insert`]** — so every one of them is capped
//! by [`truncate_payload`], and every one of them writes as
//! [`crate::conn::RUNTIME_ROLE`], which is what makes the GRANT below
//! load-bearing rather than advisory.
//!
//! *How* that role is assumed differs at exactly one site, and the
//! difference is worth knowing before trusting the sentence above: the
//! runtime pool sets it once per connection through the `after_connect`
//! hook on [`crate::pool::connect_runtime_pool`], whereas
//! [`crate::probe::run`] issues an explicit `SET ROLE` on the single bare
//! connection it migrates over — the pool does not exist yet at that point
//! in bring-up. Same role, same [`insert`], different mechanism.
//!
//! The shape `(actor, action, payload)` is deliberately schema-less so
//! every future write site (memory writer, channel I/O, scheduler
//! transitions) can use the same single insert path.
//!
//! ## Append-only by *both* convention and database GRANT
//!
//! Migration `0002_runtime_role.sql` REVOKEs `UPDATE, DELETE,
//! TRUNCATE` on `audit_log` from [`crate::conn::RUNTIME_ROLE`]. So a
//! compromised dispatcher path running under the runtime role gets a
//! `permission denied` from Postgres if it tries to rewrite a row.
//! The application-level discipline of "only this module writes
//! audit rows" is layered on top — defense in depth.
//!
//! ## Truncation policy
//!
//! Tool-call payloads can be arbitrarily large (a `web-fetch` worker
//! could in principle return a megabyte of HTML). Storing the entire
//! body as JSONB inflates the table, the WAL, and the JSONL mirror
//! file with no operational value — operators tail the audit log to
//! see *who did what*, not to recover request bodies.
//!
//! [`truncate_payload`] enforces a 4 KiB cap (after JSON serialisation):
//! oversize payloads are replaced with a small envelope carrying a
//! SHA-256 fingerprint of the stored (NUL-escaped, see below) bytes plus
//! their byte length. The fingerprint lets two truncated rows be compared for
//! equality without storing the bytes themselves; the length tells an
//! operator how much was elided.
//!
//! **The request is summarised rather than lost.** The premise above —
//! that operators want "who did what" and not the body — holds for a tool
//! whose bulk is a fetched document, and fails for `shell.exec`, where the
//! argv *is* the act being audited. So an over-cap payload that carried a
//! request keeps a bounded [`req_summary`] naming what ran, derived here
//! rather than at each producer because there is more than one producer and
//! a rule each of them can forget is a rule that will be forgotten
//! (issue #617). See [`req_summary`] for the shape and the reasoning.
//!
//! **[`PRESERVED_KEYS`] ride through that replacement.** "Who did what"
//! includes the outcome of a control that ran on the payload, and such a
//! record is bounded, tiny, and — unlike a request body — recoverable
//! from nowhere else. Dropping it was measured live: on 2026-08-23 two
//! 85 KB `web.fetch` rows took the guard tier's score down with them.
//! A preserved key that still cannot be afforded is named by
//! [`DROPPED_PRESERVED_KEY`] rather than vanishing, because an
//! unrecorded loss is the shape of the defect above. The row's address,
//! `task_id` and `plan_count`, rides through too (issue #967), so an
//! oversized row is still found by the task it belongs to.
//!
//! [`truncate_payload`] is pure: it returns a new `serde_json::Value` and
//! performs no I/O. Its tests — deterministic-fingerprint regression pins
//! among them — live in `audit/truncate/tests.rs`.
//!
//! ## NUL is escaped before anything else (issue #816)
//!
//! Postgres refuses U+0000 in `jsonb` and `text`, so one NUL in a
//! worker-written string used to fail the whole row — and a hostile channel
//! peer could erase its own audit trail by putting one in its id.
//! [`truncate_payload`] therefore runs [`nul_escape::escape_payload`] first:
//! each NUL becomes [`NUL_ESCAPE`] (`␀`) and the payload records how many
//! under [`NUL_ESCAPED_KEY`], which rides through truncation as a
//! [`PRESERVED_KEYS`] member. [`insert`] escapes `actor` and `action` too;
//! [`stored_form`] is that whole storage transform as one pure function.
//!
//! This closes the hazard for rows that reach `audit_log` only. A NUL still
//! fails other inserts that carry worker-written text — an inbound channel
//! message's `tasks` row among them, which then leaves no audit row at all —
//! tracked by [#815](https://github.com/hherb/kastellan/issues/815) and
//! [#818](https://github.com/hherb/kastellan/issues/818).

use std::borrow::Cow;

use sqlx::Row;

use crate::DbError;

pub mod insert_cause;
pub mod insert_outcome;
pub mod nul_escape;
pub mod req_summary;
mod truncate;

pub use crate::nul::NUL_ESCAPE;
use insert_cause::cause_of;
pub use insert_cause::{ClientFault, InsertCause, SqlState};
pub use insert_outcome::{InsertError, InsertOutcome};
use insert_outcome::outcome_of;
pub use nul_escape::NUL_ESCAPED_KEY;
pub use req_summary::{HEAD_MAX_BYTES, REQ_KEY, REQ_SUMMARY_KEY};
pub use truncate::{
    is_truncation_envelope, truncate_payload, DROPPED_PRESERVED_KEY, DROP_MARKER_RESERVE, GUARD_KEY,
    PAYLOAD_MAX_BYTES, PRESERVED_KEYS, TRUNCATED_MARKER_KEY,
};

/// One decoded `audit_log` row.
///
/// `payload` is whatever the writer stored — a `serde_json::Value`
/// (which may itself be a [`truncate_payload`] envelope). Decoding
/// happens through sqlx's `JsonValue` codec, which is enabled via the
/// workspace `sqlx` feature `"json"`.
#[derive(Clone, Debug)]
pub struct AuditRow {
    /// Strictly monotonic `BIGSERIAL` from the table.
    pub id: i64,
    /// `now()`-derived TIMESTAMPTZ from the row's `DEFAULT`. The
    /// audit-mirror task ships this verbatim (RFC 3339-ish via
    /// `time::OffsetDateTime`'s default `Display`).
    pub ts: time::OffsetDateTime,
    /// Free-form short string identifying who wrote the row.
    /// Conventions: `"core"` for daemon-internal events,
    /// `"tool:<name>"` for dispatcher-mediated tool calls,
    /// `"channel:<adapter>"` for channel I/O (Phase 2+).
    pub actor: String,
    /// Verb describing what happened: `"startup"`, `"call"`,
    /// `"deny"`, etc. Free-form, paired with `actor`.
    pub action: String,
    /// Structured details. May be a [`truncate_payload`] envelope.
    pub payload: serde_json::Value,
}

/// What [`insert`] writes for one `(actor, action, payload)`.
#[derive(Clone, Debug, PartialEq)]
pub struct StoredForm<'a> {
    /// `actor`, NUL-escaped. Borrowed when it held no NUL.
    pub actor: Cow<'a, str>,
    /// `action`, NUL-escaped. Borrowed when it held no NUL.
    pub action: Cow<'a, str>,
    /// `payload` after [`truncate_payload`].
    pub payload: serde_json::Value,
}

impl StoredForm<'_> {
    /// Whether the escape rewrote `actor` or `action`. Those columns have no
    /// payload slot for a count, so this is the only place it is known.
    pub fn columns_escaped(&self) -> bool {
        matches!(self.actor, Cow::Owned(_)) || matches!(self.action, Cow::Owned(_))
    }
}

/// Every storage transform [`insert`] and [`insert_without_id`] apply, as
/// one pure function.
///
/// `payload` goes through [`truncate_payload`] (which escapes NUL first).
/// `actor` and `action` are `text` columns, which refuse NUL just as
/// `jsonb` does, so they are escaped too ([`crate::nul::escape_str`]).
/// Both are spelled by code today, so that is a backstop; with no payload
/// of their own to carry a count, the `␀` glyph is their record.
///
/// Public so a test double can observe exactly what Postgres stores:
/// `core::tool_host::audit_sink::AuditSink::insert` calls it rather than
/// [`truncate_payload`] alone, so a storage step added here reaches every
/// double without a second edit (PR #614's class of defect).
///
/// **Idempotent**, and production depends on it: the tool path applies it
/// twice (once in the seam, once in [`insert`]). An escaped string holds no
/// NUL, and [`truncate_payload`] is idempotent.
pub fn stored_form<'a>(
    actor: &'a str,
    action: &'a str,
    payload: serde_json::Value,
) -> StoredForm<'a> {
    StoredForm {
        actor: crate::nul::escape_str(actor).0,
        action: crate::nul::escape_str(action).0,
        payload: truncate_payload(payload),
    }
}

/// Insert one row into `audit_log` and return its `id`.
///
/// The row is [`stored_form`]`(actor, action, payload)`, so the caller does
/// not have to enforce the cap — or escape NUL — themselves.
///
/// A row that carries escaped NULs is also logged at `warn`: a NUL from a
/// worker or peer is a sign of hostile or broken input, and without the log
/// an operator would learn of it only by querying for [`NUL_ESCAPED_KEY`].
/// The trigger is the stored marker, which survives the tool path's second
/// pass, so each such row logs once. A NUL in `actor`/`action` on that path
/// is NOT logged — the seam's first pass already escaped it — but there
/// both columns are spelled by code, so none can arrive.
///
/// The insert is a single round-trip (`INSERT … RETURNING id`) — there is
/// no separate SELECT.
///
/// A caller that discards the id and reports an `Err` as "not written"
/// wants [`insert_without_id`]: this one's `Err` can come after the row is
/// in the table (#829).
///
/// `executor` is generic so this works against both a `&PgPool`
/// (production: dispatcher write site) and a `&mut PgConnection`
/// (tests: deterministic single-connection setup against a per-test
/// cluster). Both implement [`sqlx::Executor`] for the
/// [`sqlx::Postgres`] backend.
///
/// Errors propagate as [`DbError::Query`] — the wrapped message includes
/// the underlying sqlx error so a `permission denied` from the runtime
/// role's REVOKEs is operator-readable in the daemon log.
pub async fn insert<'e, E>(
    executor: E,
    actor: &str,
    action: &str,
    payload: serde_json::Value,
) -> Result<i64, DbError>
where
    E: sqlx::Executor<'e, Database = sqlx::Postgres>,
{
    let stored = stored_form(actor, action, payload);
    warn_if_nul_escaped(&stored);
    let row = sqlx::query(INSERT_RETURNING_ID_SQL)
        .bind(stored.actor.as_ref())
        .bind(stored.action.as_ref())
        .bind(stored.payload)
        .fetch_one(executor)
        .await
        .map_err(|e| DbError::Query(format!("audit_log insert: {e}")))?;
    row.try_get::<i64, _>(0)
        .map_err(|e| DbError::Query(format!("decode audit_log.id: {e}")))
}

/// [`insert`], for a writer that has no use for the row's `id`: the same
/// stored row ([`stored_form`]) and the same NUL warning, with no
/// `RETURNING` and so no decode step (#829).
///
/// Why it exists: [`insert`] can fail *after* the row is written — its
/// `decode audit_log.id` error comes back once Postgres has already
/// answered `RETURNING id`. A writer that reports a failed insert as "not
/// written" (the channel bus's `[audit-lost]` lines) would then say so of a
/// row that is in the table. Here an `Err` comes before or from the
/// statement: no connection was handed out, Postgres refused it, or the
/// connection failed before an answer came back.
///
/// In that last case the row may still have been committed — no client can
/// tell — so the `Err` says whether the row is known not to be there (#858):
/// [`InsertError::outcome`] is [`InsertOutcome::NotWritten`] or
/// [`InsertOutcome::Unknown`] ([`insert_outcome::outcome_of`] has the rules).
/// A writer reporting the loss words the unknown case "may not have been
/// written". The rules are for an autocommitted statement — `executor` a pool
/// or a bare connection; inside a transaction a "not written" holds only if
/// the transaction is not committed after all. [`InsertError::cause`] says
/// what kind of failure it was (#859), so a writer thinning its lines past a
/// flood can still give a new fault one.
///
/// One step `insert` had for free is kept: its `fetch_one` fails on a
/// statement that writes no row, and `execute` would not, so the count is
/// checked (`one_row_written`). Nothing on `audit_log` can suppress a row
/// today (its one trigger runs AFTER INSERT); a BEFORE trigger or a rule
/// that ever does must not turn a dropped row into a silent `Ok`.
pub async fn insert_without_id<'e, E>(
    executor: E,
    actor: &str,
    action: &str,
    payload: serde_json::Value,
) -> Result<(), InsertError>
where
    E: sqlx::Executor<'e, Database = sqlx::Postgres>,
{
    let stored = stored_form(actor, action, payload);
    warn_if_nul_escaped(&stored);
    let done = sqlx::query(INSERT_SQL)
        .bind(stored.actor.as_ref())
        .bind(stored.action.as_ref())
        .bind(stored.payload)
        .execute(executor)
        .await
        .map_err(|e| {
            let error = DbError::Query(format!("audit_log insert: {e}"));
            InsertError::new(outcome_of(&e), cause_of(&e), error)
        })?;
    one_row_written(done.rows_affected())
}

/// Pure: [`insert_without_id`]'s verdict on the statement's row count —
/// `Ok` for exactly the one row it inserts. No row is a row not written;
/// more than one is a row written (and then some), so "not written" would
/// be untrue and the outcome is unknown (#858).
fn one_row_written(rows_affected: u64) -> Result<(), InsertError> {
    match rows_affected {
        1 => Ok(()),
        n => Err(InsertError::new(
            if n == 0 { InsertOutcome::NotWritten } else { InsertOutcome::Unknown },
            InsertCause::RowCount,
            DbError::Query(format!("audit_log insert: {n} rows written, expected 1")),
        )),
    }
}

/// The statement both inserts run, as a literal so [`INSERT_RETURNING_ID_SQL`]
/// can extend it at compile time (sqlx takes only `'static` SQL text).
macro_rules! insert_sql {
    () => {
        "INSERT INTO audit_log (actor, action, payload) VALUES ($1, $2, $3)"
    };
}

/// [`insert_without_id`]'s statement.
const INSERT_SQL: &str = insert_sql!();

/// [`insert`]'s: the same statement, returning the new row's `id`.
const INSERT_RETURNING_ID_SQL: &str = concat!(insert_sql!(), " RETURNING id");

/// Log a row that carried escaped NULs at `warn` — see [`insert`] for why.
fn warn_if_nul_escaped(stored: &StoredForm<'_>) {
    let payload_nuls = stored.payload.get(NUL_ESCAPED_KEY);
    if payload_nuls.is_some() || stored.columns_escaped() {
        tracing::warn!(
            actor = %stored.actor,
            action = %stored.action,
            payload_nuls = payload_nuls.and_then(serde_json::Value::as_u64).unwrap_or(0),
            columns_escaped = stored.columns_escaped(),
            "audit row carried NUL; escaped to U+2400 before storing (#816)"
        );
    }
}

/// Fetch one row by `id`. Used by the audit-mirror task to expand a
/// NOTIFY payload (which carries only the id) into the full row that
/// gets written to the JSONL file.
///
/// Returns [`DbError::Query`] if the row does not exist — which can
/// happen legitimately when the listener catches a NOTIFY for a row
/// that was rolled back between trigger fire and SELECT. Callers
/// should treat "row not found" as a benign skip, not a hard error.
pub async fn fetch_by_id<'e, E>(executor: E, id: i64) -> Result<AuditRow, DbError>
where
    E: sqlx::Executor<'e, Database = sqlx::Postgres>,
{
    let row = sqlx::query(
        "SELECT id, ts, actor, action, payload \
         FROM audit_log WHERE id = $1",
    )
    .bind(id)
    .fetch_one(executor)
    .await
    .map_err(|e| DbError::Query(format!("audit_log fetch_by_id({id}): {e}")))?;
    decode_audit_row(&row)
}

/// Fetch every row with `id > since`, ordered by `id`. The mirror task
/// uses this on first start (since=0 → drain the whole table) and on
/// listener reconnect (since=last_seen_id → catch up on rows committed
/// while we weren't listening).
///
/// `limit` caps the number of rows pulled in one call so a multi-day
/// outage doesn't OOM the listener. The caller loops until the result
/// is shorter than `limit`.
pub async fn fetch_since<'e, E>(
    executor: E,
    since: i64,
    limit: i64,
) -> Result<Vec<AuditRow>, DbError>
where
    E: sqlx::Executor<'e, Database = sqlx::Postgres>,
{
    let rows = sqlx::query(
        "SELECT id, ts, actor, action, payload \
         FROM audit_log WHERE id > $1 ORDER BY id LIMIT $2",
    )
    .bind(since)
    .bind(limit)
    .fetch_all(executor)
    .await
    .map_err(|e| DbError::Query(format!("audit_log fetch_since({since}): {e}")))?;
    rows.iter().map(decode_audit_row).collect()
}

/// Fetch the rows whose id is in `ids`, ordered by `id`. An id with no row
/// gives no row and is no error.
///
/// The mirror task asks this for the ids it passed over (issue 1096). A row
/// takes its id when it is inserted and shows when its transaction commits,
/// so id 7 can turn up after id 8 was read; and an id whose transaction
/// rolled back never turns up at all. `fetch_since` cannot find the first
/// kind, because it only looks above the highest id seen.
pub async fn fetch_by_ids<'e, E>(executor: E, ids: &[i64]) -> Result<Vec<AuditRow>, DbError>
where
    E: sqlx::Executor<'e, Database = sqlx::Postgres>,
{
    let rows = sqlx::query(
        "SELECT id, ts, actor, action, payload \
         FROM audit_log WHERE id = ANY($1) ORDER BY id",
    )
    .bind(ids)
    .fetch_all(executor)
    .await
    .map_err(|e| DbError::Query(format!("audit_log fetch_by_ids({} ids): {e}", ids.len())))?;
    rows.iter().map(decode_audit_row).collect()
}

/// Is there an `actor`/`action` row written within the last `window` whose
/// payload contains `payload` (JSONB `@>`), with no `actor`/`reset_action`
/// row written after it?
///
/// For a writer that thins its own rows across process restarts, where no
/// in-memory state survives: the guard tier's boot refusal (#906) writes one
/// row per distinct payload per window, however often a crash loop restarts
/// it. `reset_action` ends an episode early — a successful boot in between
/// means the next refusal is a new outage, which gets its own row at once.
/// The clock is Postgres's `now()`, the same clock that stamped `ts`.
pub async fn exists_within<'e, E>(
    executor: E,
    actor: &str,
    action: &str,
    payload: &serde_json::Value,
    window: std::time::Duration,
    reset_action: &str,
) -> Result<bool, DbError>
where
    E: sqlx::Executor<'e, Database = sqlx::Postgres>,
{
    sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM audit_log r \
         WHERE r.actor = $1 AND r.action = $2 AND r.payload @> $3 \
         AND r.ts > now() - make_interval(secs => $4) \
         AND NOT EXISTS (SELECT 1 FROM audit_log b \
             WHERE b.actor = $1 AND b.action = $5 AND b.ts > r.ts))",
    )
    .bind(actor)
    .bind(action)
    .bind(payload)
    .bind(window.as_secs_f64())
    .bind(reset_action)
    .fetch_one(executor)
    .await
    .map_err(|e| DbError::Query(format!("audit_log exists_within({action}): {e}")))
}

fn decode_audit_row(row: &sqlx::postgres::PgRow) -> Result<AuditRow, DbError> {
    Ok(AuditRow {
        id: row
            .try_get(0)
            .map_err(|e| DbError::Query(format!("decode audit_log.id: {e}")))?,
        ts: row
            .try_get(1)
            .map_err(|e| DbError::Query(format!("decode audit_log.ts: {e}")))?,
        actor: row
            .try_get(2)
            .map_err(|e| DbError::Query(format!("decode audit_log.actor: {e}")))?,
        action: row
            .try_get(3)
            .map_err(|e| DbError::Query(format!("decode audit_log.action: {e}")))?,
        payload: row
            .try_get(4)
            .map_err(|e| DbError::Query(format!("decode audit_log.payload: {e}")))?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #829: a statement that wrote no row — a BEFORE trigger or a rule
    /// suppressing it — is an `Err`, as `insert`'s `fetch_one` makes it.
    #[test]
    fn only_the_one_row_is_a_written_row() {
        assert!(one_row_written(1).is_ok());
        for n in [0, 2] {
            let err = one_row_written(n).expect_err("not one row").to_string();
            assert!(err.contains(&format!("{n} rows written, expected 1")), "{err}");
        }
    }

    /// #858: a statement that wrote no row did not write it; one that wrote
    /// two did write it, so "not written" would be untrue — say unknown.
    #[test]
    fn a_wrong_row_count_says_what_it_knows() {
        let outcome = |n| one_row_written(n).expect_err("not one row").outcome();
        assert_eq!(outcome(0), InsertOutcome::NotWritten);
        assert_eq!(outcome(2), InsertOutcome::Unknown);
        for n in [0, 2] {
            assert_eq!(one_row_written(n).expect_err("not one row").cause(), InsertCause::RowCount);
        }
    }
}
