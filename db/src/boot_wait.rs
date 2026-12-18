//! Waiting for Postgres to accept connections at daemon boot (issue [#909]).
//!
//! # Why boot waits at all
//!
//! The daemon's first database dial used to be its only one: a refusal
//! propagated straight to a non-zero exit. On a host reboot that loses a race
//! the daemon cannot win by itself. `kastellan-postgres` is a `Type=simple`
//! systemd unit, so core's `After=kastellan-postgres.service` orders only the
//! *exec* of `postgres`, not the moment it starts listening, and launchd has
//! no ordering at all. Measured on the DGX reboot of 2026-10-25: core's first
//! start failed with `Connection refused (os error 111)`, and
//! `Restart=on-failure` recovered it 5 s later. That works, but a reboot then
//! looks like a crash in the restart count and the logs.
//!
//! # What is waited for, and what is not
//!
//! Three answers mean "Postgres is not up **yet**" ([`not_up_yet`]):
//!
//! - **connection refused**: a socket file is there (typically a stale one
//!   left by an unclean stop) but nothing listens on it yet. This is the
//!   measured one.
//! - **no such file**: the socket file has not been created yet.
//! - **SQLSTATE `57P03`** (`cannot_connect_now`): the postmaster answered,
//!   but it is still starting up or replaying WAL after a crash.
//!
//! Each is retried for up to [`BOOT_WAIT_BUDGET`]. Every other error refuses
//! at once, exactly as before: a peer-auth rejection, a missing role or a
//! protocol error will not fix itself by waiting. When the budget runs out the
//! last error is returned, so the daemon's refusal is unchanged; the wait only
//! stops a start race from looking like an outage.
//!
//! Two failures that look like the ones above refuse at once instead:
//!
//! - a missing socket **directory**. Postgres never creates it
//!   (`kastellan-db-init` does, once), so its absence is a wrong data dir or
//!   an uninitialised cluster, which no amount of waiting fixes.
//! - a dial that gets no answer within [`BOOT_DIAL_TIMEOUT`]. A starting
//!   postmaster answers at once (with `57P03` if it is not ready), so a
//!   silent one is wedged, not starting.
//!
//! This is the same shape as the guard backend's `/props` wait (#609,
//! `core/src/cassandra/guard_model/tier/props_wait.rs`).
//!
//! [#909]: https://github.com/hherb/kastellan/issues/909

use std::future::Future;
use std::io;
use std::time::Duration;

use sqlx::{Connection, PgConnection};
// tokio's clock, not std's: a paused test runtime then moves it, so the
// budget arithmetic can be pinned to the millisecond (#915).
use tokio::time::Instant;

use crate::conn::ConnectSpec;
use crate::DbError;

/// How long boot keeps dialling a Postgres that is not up yet.
///
/// 60 s: a clean start takes well under a second, so this leaves room for
/// crash recovery replaying WAL (which answers `57P03` the whole time).
/// It is still short enough that a cluster that will never come up costs one
/// minute per restart instead of hiding the refusal.
pub const BOOT_WAIT_BUDGET: Duration = Duration::from_secs(60);

/// Pause between dials. A refused UDS dial costs microseconds, so the pause
/// is set by how many log lines a slow start writes, not by load.
pub const BOOT_RETRY_INTERVAL: Duration = Duration::from_secs(1);

/// Longest a single dial may go unanswered. Without it a postmaster that
/// accepts the socket and never answers would hang boot past any budget.
pub const BOOT_DIAL_TIMEOUT: Duration = Duration::from_secs(5);

/// Text the error of a dial cut off by [`BOOT_DIAL_TIMEOUT`] contains (after
/// sqlx's own prefix). The test harness recognises that case by it and dials
/// again (issue 1085).
pub const NO_ANSWER: &str = "no answer within";

/// SQLSTATE `cannot_connect_now`: "the database system is starting up",
/// "… is not yet accepting connections", "… is shutting down".
const CANNOT_CONNECT_NOW: &str = "57P03";

/// Is this dial failure a Postgres that is not up **yet**? Pure.
///
/// Takes the error's parts, not the error, so that every arm can be unit
/// tested: a `sqlx` database error cannot be built by hand. [`not_up_yet`]
/// pulls the parts out of a real error.
pub fn not_up_yet_parts(io_kind: Option<io::ErrorKind>, sqlstate: Option<&str>) -> bool {
    matches!(io_kind, Some(io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound))
        || sqlstate == Some(CANNOT_CONNECT_NOW)
}

/// [`not_up_yet_parts`] for a real `sqlx` error.
pub fn not_up_yet(err: &sqlx::Error) -> bool {
    let io_kind = match err {
        sqlx::Error::Io(e) => Some(e.kind()),
        _ => None,
    };
    let sqlstate = err.as_database_error().and_then(|d| d.code());
    not_up_yet_parts(io_kind, sqlstate.as_deref())
}

/// Dial until one dial succeeds, while the failures are [`not_up_yet`] and
/// the next attempt still starts inside `budget`. Returns the last error
/// otherwise.
///
/// Generic over the dial so that the loop can be tested without a server.
/// The IO lives in the caller's `dial` closure; [`wait_for_postgres`] is the
/// production one. The budget limits when a new attempt may *start*, so the
/// last attempt can overrun it by however long that dial takes
/// ([`wait_for_postgres`] caps each dial at [`BOOT_DIAL_TIMEOUT`]).
pub async fn wait_until_accepting<F, Fut>(
    mut dial: F,
    budget: Duration,
    interval: Duration,
) -> Result<(), sqlx::Error>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<(), sqlx::Error>>,
{
    let started = Instant::now();
    let mut attempt = 1u32;
    loop {
        let err = match dial().await {
            Ok(()) => {
                if attempt > 1 {
                    tracing::info!(
                        attempts = attempt,
                        waited_ms = started.elapsed().as_millis() as u64,
                        "postgres is accepting connections"
                    );
                }
                return Ok(());
            }
            Err(e) => e,
        };
        if !not_up_yet(&err) {
            return Err(err);
        }
        if started.elapsed() + interval >= budget {
            // The refusal that follows names only the last error. This line
            // is what records that it was waited for, and for how long.
            tracing::warn!(
                attempts = attempt,
                waited_ms = started.elapsed().as_millis() as u64,
                error = %err,
                "postgres never accepted a connection inside the boot wait budget"
            );
            return Err(err);
        }
        tracing::warn!(
            attempt,
            error = %err,
            retry_in_ms = interval.as_millis() as u64,
            budget_ms = budget.as_millis() as u64,
            "postgres not accepting connections yet; waiting"
        );
        tokio::time::sleep(interval).await;
        attempt += 1;
    }
}

/// Wait, at daemon boot, until the cluster in `spec` accepts a connection.
///
/// Dials the maintenance database (`postgres`), because that one exists
/// before the application database has been created. Call it before
/// [`crate::probe::run`]. Returns once a dial succeeds; otherwise returns
/// the error that ended the wait (see the module docs).
pub async fn wait_for_postgres(spec: &ConnectSpec) -> Result<(), DbError> {
    let dir = &spec.socket_dir;
    // `Ok(false)` only: a directory we may not stat is left for the dial to report.
    if matches!(dir.try_exists(), Ok(false)) {
        return Err(DbError::Connect(format!(
            "socket directory {} does not exist; check KASTELLAN_DATA_DIR and that the cluster was initialised",
            dir.display()
        )));
    }
    let opts = spec.for_maintenance_db().to_pg_connect_options();
    wait_until_accepting(
        || async {
            let conn = tokio::time::timeout(BOOT_DIAL_TIMEOUT, PgConnection::connect_with(&opts))
                .await
                .map_err(|_| {
                    sqlx::Error::Io(io::Error::new(
                        io::ErrorKind::TimedOut,
                        format!("{NO_ANSWER} {} s", BOOT_DIAL_TIMEOUT.as_secs()),
                    ))
                })??;
            // Closing politely is not part of the answer, so its error is ignored.
            let _ = conn.close().await;
            Ok(())
        },
        BOOT_WAIT_BUDGET,
        BOOT_RETRY_INTERVAL,
    )
    .await
    .map_err(|e| DbError::Connect(format!("{e} (socket directory {})", dir.display())))
}

#[cfg(test)]
mod tests;
