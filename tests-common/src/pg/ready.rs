//! Waiting for a freshly started test cluster to accept connections (issue 1085).
//!
//! The harness waits the way the daemon's boot does
//! ([`kastellan_db::boot_wait::wait_for_postgres`]) with one difference: a dial
//! that gets no answer within the daemon's dial timeout is dialled again, until
//! [`BOOT_WAIT_BUDGET`] has passed, instead of ending the wait. The budget only
//! stops a new run from starting: the last run may itself take up to the
//! budget plus one dial timeout, so the worst case is about two minutes.
//!
//! The daemon treats a silent postmaster as wedged, because a starting one
//! answers at once. A test cluster started beside several others on a loaded
//! host can just be slow: a full Mac sweep (2026-12-17) failed one test on a
//! single unanswered 5 s dial, and the suite passed when run alone. The
//! daemon's rule is left as it is; only the harness waits longer.

use std::future::Future;
use std::time::Duration;

use kastellan_db::boot_wait::{wait_for_postgres, BOOT_WAIT_BUDGET, NO_ANSWER};
use kastellan_db::conn::ConnectSpec;
use kastellan_db::DbError;
use tokio::time::Instant;

/// Is this the error a dial that got no answer ends the boot wait with? Pure.
///
/// Matches on [`NO_ANSWER`], the text `boot_wait` writes for that case, so a
/// rewording there cannot quietly stop the harness from retrying.
pub(super) fn is_unanswered_dial(err: &DbError) -> bool {
    matches!(err, DbError::Connect(text) if text.contains(NO_ANSWER))
}

/// Run `wait` again while it fails with an unanswered dial and less than
/// `budget` has passed since the first run. Any other result is returned as is.
///
/// Generic over `wait` so the loop can be tested without a server. No pause
/// between runs is needed: each unanswered dial already took the dial timeout.
pub(super) async fn retry_unanswered_dials<F, Fut>(
    mut wait: F,
    budget: Duration,
) -> Result<(), DbError>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<(), DbError>>,
{
    let started = Instant::now();
    loop {
        match wait().await {
            Err(e) if is_unanswered_dial(&e) && started.elapsed() < budget => {
                // A plain line, not a `[WARN]` marker: on a loaded host this is
                // expected, and the gate counts `[WARN]`s as findings.
                eprintln!("test postgres: {e}; dialling again (issue 1085)");
            }
            other => return other,
        }
    }
}

/// The harness's readiness wait: the daemon's, with unanswered dials retried.
pub(super) async fn wait_for_test_postgres(spec: &ConnectSpec) -> Result<(), DbError> {
    retry_unanswered_dials(|| wait_for_postgres(spec), BOOT_WAIT_BUDGET).await
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::io;

    use crate::{unique_temp_root, PathGuard};

    use super::*;

    /// One unanswered dial, the way `boot_wait` reports it: sqlx's `Io`
    /// prefix in front of [`NO_ANSWER`], so a match on the start would fail.
    fn unanswered() -> DbError {
        let io = io::Error::new(io::ErrorKind::TimedOut, format!("{NO_ANSWER} 5 s"));
        DbError::Connect(format!("{} (socket directory /tmp/x)", sqlx::Error::Io(io)))
    }

    /// The fake takes the daemon's dial timeout like a real silent dial, so a
    /// paused clock moves and a mutant that drops the budget check fails on
    /// the call cap instead of hanging the binary.
    const DIAL: Duration = Duration::from_secs(5);

    /// The real error, not a fixture: a postmaster that accepts the socket and
    /// never answers makes `wait_for_postgres` fail with what the retry
    /// matches. Pins the variant and the text across the crate boundary.
    /// Takes one real dial timeout (5 s).
    #[tokio::test]
    async fn a_real_silent_postmaster_is_recognised() {
        let dir = unique_temp_root("rdy");
        std::fs::create_dir_all(&dir).unwrap();
        let _guard = PathGuard { path: dir.clone() };
        let listener = tokio::net::UnixListener::bind(dir.join(".s.PGSQL.5432")).unwrap();
        let server = tokio::spawn(async move {
            let (_sock, _) = listener.accept().await.unwrap();
            std::future::pending::<()>().await;
        });
        let spec = ConnectSpec {
            socket_dir: dir.clone(),
            user: "kastellan".into(),
            database: kastellan_db::conn::DEFAULT_APPLICATION_DB.into(),
        };
        let err = wait_for_postgres(&spec).await.unwrap_err();
        server.abort();
        assert!(is_unanswered_dial(&err), "{err}");
    }

    #[test]
    fn only_an_unanswered_dial_is_retried() {
        assert!(is_unanswered_dial(&unanswered()));
        assert!(!is_unanswered_dial(&DbError::Connect(
            "connection refused (socket directory /tmp/x)".into()
        )));
        assert!(!is_unanswered_dial(&DbError::Connect("peer authentication failed".into())));
    }

    #[tokio::test(start_paused = true)]
    async fn a_slow_cluster_is_dialled_again_until_it_answers() {
        let calls = Cell::new(0);
        retry_unanswered_dials(
            || {
                calls.set(calls.get() + 1);
                let n = calls.get();
                async move {
                    tokio::time::sleep(DIAL).await;
                    if n < 3 { Err(unanswered()) } else { Ok(()) }
                }
            },
            Duration::from_secs(60),
        )
        .await
        .expect("the third run answers");
        assert_eq!(calls.get(), 3);
    }

    #[tokio::test(start_paused = true)]
    async fn any_other_error_ends_the_wait_at_once() {
        let calls = Cell::new(0);
        let err = retry_unanswered_dials(
            || {
                calls.set(calls.get() + 1);
                // The cap turns a loop that retries everything into a red test.
                assert!(calls.get() <= 50, "runaway retry loop: a refusal was retried");
                async {
                    tokio::task::yield_now().await;
                    Err(DbError::Connect("peer authentication failed".into()))
                }
            },
            Duration::from_secs(60),
        )
        .await
        .unwrap_err();
        assert!(!is_unanswered_dial(&err), "{err}");
        assert_eq!(calls.get(), 1, "waiting will not fix this");
    }

    /// Runs start at 0, 5, …, 55 s; at 60 s the budget is spent, so the
    /// twelfth run's error is returned. A loop without the budget check
    /// trips the call cap.
    #[tokio::test(start_paused = true)]
    async fn a_cluster_that_never_answers_fails_once_the_budget_is_spent() {
        let calls = Cell::new(0);
        let started = Instant::now();
        let err = retry_unanswered_dials(
            || {
                calls.set(calls.get() + 1);
                assert!(calls.get() <= 50, "runaway retry loop: the budget no longer ends it");
                async {
                    tokio::time::sleep(DIAL).await;
                    Err(unanswered())
                }
            },
            Duration::from_secs(60),
        )
        .await
        .unwrap_err();
        assert!(is_unanswered_dial(&err), "{err}");
        assert_eq!(calls.get(), 12);
        assert_eq!(started.elapsed(), Duration::from_secs(60));
    }
}
