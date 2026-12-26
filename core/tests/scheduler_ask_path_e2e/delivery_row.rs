//! The delivery row of a task's first ask, read with a wait (issue 1124,
//! item 9).
//!
//! `raise_and_suspend` commits the ask and the suspension first, and writes
//! the row that says how the ask was delivered **last**, two audit inserts
//! later (`ask.raised`, then the delivery row). That order is by design:
//! delivery is best-effort and must not undo a committed ask.
//!
//! So a test that waits for the task's state to read `awaiting_operator` and
//! then reads the delivery row **once** can be early. It was, once, in a
//! sweep on a loaded host (2026-12-22): `None` where
//! `task_has_no_channel_origin` was expected. The same single read made the
//! opposite assertion ("no `ask.undelivered` row") pass before any delivery
//! row existed, which proves nothing.
//!
//! [`first`] waits for the row, whichever of the three delivery actions it
//! carries, so both kinds of assertion are made about a row that is there.

use kastellan_core::scheduler::audit::{
    ACTION_ASK_DELIVERED, ACTION_ASK_DELIVERY_FAILED, ACTION_ASK_UNDELIVERED,
};

/// How long [`first`] waits for the row. The row follows the suspension by
/// two inserts, which is milliseconds; ten seconds is for a host under a
/// full sweep, and a row that is missing after that is a real fault.
const WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// How often [`first`] looks while it waits.
const POLL: std::time::Duration = std::time::Duration::from_millis(50);

/// What a delivery row says: which of the three actions it is, and the
/// `reason` in its payload (`ask.delivered` has none).
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct DeliveryRow {
    pub(crate) action: String,
    pub(crate) reason: Option<String>,
}

impl DeliveryRow {
    /// The row of an ask that reached no channel, for `reason`.
    pub(crate) fn undelivered(reason: &str) -> Self {
        Self { action: ACTION_ASK_UNDELIVERED.to_owned(), reason: Some(reason.to_owned()) }
    }

    /// The row of an ask that was queued to its channel.
    pub(crate) fn delivered() -> Self {
        Self { action: ACTION_ASK_DELIVERED.to_owned(), reason: None }
    }
}

/// The delivery row of the **first** ask raised for `task_id`: polled until
/// it is there or [`WAIT`] has passed. `None` means no delivery row was
/// written in that time, which the caller's assertion then reports.
///
/// The first row and not the newest: a task that is approved and escalates
/// again gets a second ask and a second row, and a test that asks how *the*
/// ask was delivered means the one it watched being raised.
pub(crate) async fn first(pool: &sqlx::PgPool, task_id: i64) -> Option<DeliveryRow> {
    let deadline = std::time::Instant::now() + WAIT;
    loop {
        let row = read_first(pool, task_id).await;
        if row.is_some() || std::time::Instant::now() > deadline {
            return row;
        }
        tokio::time::sleep(POLL).await;
    }
}

/// One read, no wait: the lowest-id row for `task_id` among the three
/// delivery actions.
async fn read_first(pool: &sqlx::PgPool, task_id: i64) -> Option<DeliveryRow> {
    let actions = [ACTION_ASK_DELIVERED, ACTION_ASK_UNDELIVERED, ACTION_ASK_DELIVERY_FAILED];
    sqlx::query_as::<_, (String, Option<String>)>(
        "SELECT action, payload->>'reason' FROM audit_log \
         WHERE action = ANY($1) AND payload->>'task_id' = $2::text ORDER BY id LIMIT 1",
    )
    .bind(&actions[..])
    .bind(task_id)
    .fetch_optional(pool)
    .await
    .expect("read the ask's delivery row")
    .map(|(action, reason)| DeliveryRow { action, reason })
}
