use std::cell::Cell;
use std::path::{Path, PathBuf};

use kastellan_tests_common::{unique_temp_root, PathGuard};
use sqlx::postgres::{PgConnectOptions, PgSslMode};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use super::*;

#[test]
fn only_a_starting_postgres_is_waited_for() {
    use io::ErrorKind::*;
    assert!(not_up_yet_parts(Some(ConnectionRefused), None), "the measured DGX race");
    assert!(not_up_yet_parts(Some(NotFound), None), "the socket file is not there yet");
    assert!(not_up_yet_parts(None, Some("57P03")), "starting up / recovering");
    for kind in [PermissionDenied, ConnectionReset, TimedOut, InvalidData, Other] {
        assert!(!not_up_yet_parts(Some(kind), None), "{kind:?}");
    }
    // 28000 = peer auth refused, 3D000 = no such database, 53300 = too many connections.
    for code in ["28000", "3D000", "53300"] {
        assert!(!not_up_yet_parts(None, Some(code)), "{code}");
    }
    assert!(!not_up_yet_parts(None, None));
}

fn refused(n: u32) -> sqlx::Error {
    sqlx::Error::Io(io::Error::new(io::ErrorKind::ConnectionRefused, format!("attempt {n}")))
}

const FAST: Duration = Duration::from_millis(5);

#[tokio::test]
async fn a_refused_dial_is_waited_out() {
    let calls = Cell::new(0);
    wait_until_accepting(
        || {
            calls.set(calls.get() + 1);
            let n = calls.get();
            async move { if n < 3 { Err(refused(n)) } else { Ok(()) } }
        },
        Duration::from_secs(5),
        FAST,
    )
    .await
    .expect("the third dial is accepted");
    assert_eq!(calls.get(), 3);
}

#[tokio::test]
async fn any_other_error_refuses_on_the_first_dial() {
    let calls = Cell::new(0);
    let err = wait_until_accepting(
        || {
            calls.set(calls.get() + 1);
            async { Err(sqlx::Error::Protocol("not postgres".into())) }
        },
        Duration::from_secs(5),
        FAST,
    )
    .await
    .unwrap_err();
    assert!(matches!(err, sqlx::Error::Protocol(_)), "{err:?}");
    assert_eq!(calls.get(), 1, "waiting will not turn this into Postgres");
}

/// On a paused clock the arithmetic is exact. Dials start at 0, 100, …,
/// 1100 ms; one at 1200 ms would not start *inside* a 1200 ms budget, so
/// the wait ends after the 12th, at 1100 ms. The budget is a multiple of
/// the interval on purpose: only then do `>=` and `>` differ. Both `>` and
/// a check without `+ interval` make 13 dials and end at 1200.
///
/// Each attempt's error names its number, so "the last error" is proven
/// rather than any refusal passing. The fake yields like I/O, and the whole
/// wait sits under a timeout, so a mutant that drops the budget check is a
/// red test rather than a hung binary. The timeout alone does not cover a
/// mutant that drops the pause: the fake never sleeps, so the paused clock
/// never advances and the timeout never fires. The dial cap catches that.
#[tokio::test(start_paused = true)]
async fn a_postgres_that_never_comes_up_is_refused_once_the_budget_is_spent() {
    let calls = Cell::new(0);
    let started = Instant::now();
    let err = tokio::time::timeout(
        Duration::from_secs(60),
        wait_until_accepting(
            || {
                calls.set(calls.get() + 1);
                let n = calls.get();
                assert!(n <= 50, "runaway dial loop: the interval no longer paces it");
                async move {
                    tokio::task::yield_now().await;
                    Err(refused(n))
                }
            },
            Duration::from_millis(1200),
            Duration::from_millis(100),
        ),
    )
    .await
    .expect("the budget ends the wait")
    .unwrap_err();
    let n = calls.get();
    assert_eq!(err.to_string(), refused(n).to_string(), "the last error, not the first");
    assert_eq!(n, 12, "one dial per interval, none past the budget");
    assert_eq!(started.elapsed(), Duration::from_millis(1100), "ends at the last dial");
}

/// The budget counts the dials' own time, not just the pauses: 250 ms
/// dials paced 100 ms apart start at 0, 350 and 700 ms; one at 1050 ms
/// would not start inside a 1000 ms budget. A loop that summed only its
/// sleeps would make 10 dials. Under a timeout for the same reason as above.
#[tokio::test(start_paused = true)]
async fn slow_dials_spend_the_budget_too() {
    let calls = Cell::new(0);
    let started = Instant::now();
    tokio::time::timeout(
        Duration::from_secs(60),
        wait_until_accepting(
            || {
                calls.set(calls.get() + 1);
                let n = calls.get();
                async move {
                    tokio::time::sleep(Duration::from_millis(250)).await;
                    Err(refused(n))
                }
            },
            Duration::from_millis(1000),
            Duration::from_millis(100),
        ),
    )
    .await
    .expect("the budget ends the wait")
    .unwrap_err();
    assert_eq!(calls.get(), 3);
    assert_eq!(started.elapsed(), Duration::from_millis(950), "the third dial's end");
}

// The tests below drive the real `sqlx` client, because the hand-built
// errors above cannot stand in for what it actually returns.

fn tcp_opts(port: u16) -> PgConnectOptions {
    PgConnectOptions::new()
        .host("127.0.0.1")
        .port(port)
        .username("kastellan")
        .database("postgres")
        .ssl_mode(PgSslMode::Disable)
}

/// A port with nothing listening on it gives the same refusal as the
/// DGX race.
#[tokio::test]
async fn sqlx_reports_a_refused_dial_as_not_up_yet() {
    let port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    }; // dropped, so nothing listens on it now
    let err = PgConnection::connect_with(&tcp_opts(port)).await.unwrap_err();
    assert!(not_up_yet(&err), "{err:?}");
}

/// A fresh, existing socket directory, removed when the guard drops.
fn socket_dir() -> (PathBuf, PathGuard) {
    let dir = unique_temp_root("bw");
    std::fs::create_dir_all(&dir).unwrap();
    (dir.clone(), PathGuard { path: dir })
}

fn uds_opts(dir: &Path) -> PgConnectOptions {
    PgConnectOptions::new()
        .host(&dir.to_string_lossy())
        .username("kastellan")
        .database("postgres")
}

fn spec_for(dir: &Path) -> ConnectSpec {
    ConnectSpec {
        socket_dir: dir.to_path_buf(),
        user: "kastellan".into(),
        database: crate::conn::DEFAULT_APPLICATION_DB.into(),
    }
}

/// `ConnectSpec` dials a socket directory. A directory with no
/// `.s.PGSQL.5432` in it yet is a Postgres that has not started.
#[tokio::test]
async fn sqlx_reports_a_missing_socket_as_not_up_yet() {
    let (dir, _guard) = socket_dir();
    let err = PgConnection::connect_with(&uds_opts(&dir)).await.unwrap_err();
    assert!(not_up_yet(&err), "{err:?}");
}

/// The measured DGX race, on the transport it happened on: a socket file
/// left behind with nothing listening on it.
#[tokio::test]
async fn sqlx_reports_a_stale_unix_socket_as_not_up_yet() {
    let (dir, _guard) = socket_dir();
    drop(std::os::unix::net::UnixListener::bind(dir.join(".s.PGSQL.5432")).unwrap());
    let err = PgConnection::connect_with(&uds_opts(&dir)).await.unwrap_err();
    assert!(not_up_yet(&err), "{err:?}");
}

/// Postgres never creates its socket directory, so a missing one is
/// refused at once rather than waited on for the whole budget.
#[tokio::test]
async fn a_missing_socket_directory_is_refused_at_once() {
    let dir = unique_temp_root("bw-none");
    let started = Instant::now();
    let err = wait_for_postgres(&spec_for(&dir)).await.unwrap_err().to_string();
    assert!(started.elapsed() < BOOT_RETRY_INTERVAL, "no wait: {:?}", started.elapsed());
    assert!(err.contains(&dir.display().to_string()), "names the directory: {err}");
}

/// The postmaster's `ErrorResponse` for a FATAL error with `code`.
fn fatal(code: &str, message: &str) -> Vec<u8> {
    let mut fields = Vec::new();
    for (tag, value) in [(b'S', "FATAL"), (b'V', "FATAL"), (b'C', code), (b'M', message)] {
        fields.push(tag);
        fields.extend_from_slice(value.as_bytes());
        fields.push(0);
    }
    fields.push(0);
    let mut msg = vec![b'E'];
    msg.extend_from_slice(&(fields.len() as i32 + 4).to_be_bytes());
    msg.extend_from_slice(&fields);
    msg
}

/// Read the client's StartupMessage body, first declining TLS if it
/// asks (sqlx's default `Prefer` does, even over a Unix socket).
async fn read_startup<S: AsyncRead + AsyncWrite + Unpin>(sock: &mut S) -> Vec<u8> {
    const SSL_REQUEST: [u8; 4] = 80877103i32.to_be_bytes();
    loop {
        let len = sock.read_i32().await.unwrap() as usize;
        let mut body = vec![0u8; len - 4];
        sock.read_exact(&mut body).await.unwrap();
        if body != SSL_REQUEST {
            return body;
        }
        sock.write_all(b"N").await.unwrap();
    }
}

/// A server that answers the startup message the way a starting
/// postmaster does: `FATAL 57P03 the database system is starting up`.
async fn starting_up_server(listener: tokio::net::TcpListener) {
    let (mut sock, _) = listener.accept().await.unwrap();
    read_startup(&mut sock).await;
    let _ = sock.write_all(&fatal(CANNOT_CONNECT_NOW, "the database system is starting up")).await;
}

/// The production dial goes to the maintenance database (the application
/// one may not exist yet), and its refusal names where it dialled.
#[tokio::test]
async fn wait_for_postgres_dials_the_maintenance_db_and_names_the_socket_dir() {
    let (dir, _guard) = socket_dir();
    let listener = tokio::net::UnixListener::bind(dir.join(".s.PGSQL.5432")).unwrap();
    let server = tokio::spawn(async move {
        let (mut sock, _) = listener.accept().await.unwrap();
        let startup = read_startup(&mut sock).await;
        let _ = sock.write_all(&fatal("28000", "peer authentication failed")).await;
        startup
    });
    let err = wait_for_postgres(&spec_for(&dir)).await.unwrap_err().to_string();
    let startup = server.await.unwrap();
    let wanted = format!("database\0{}\0", crate::conn::MAINTENANCE_DB);
    assert!(
        startup.windows(wanted.len()).any(|w| w == wanted.as_bytes()),
        "startup message: {:?}",
        String::from_utf8_lossy(&startup)
    );
    assert!(err.contains("28000") || err.contains("peer authentication"), "{err}");
    assert!(err.contains(&dir.display().to_string()), "names the directory: {err}");
}

/// A postmaster that accepts the socket and never answers is wedged, not
/// starting: the dial times out and the wait ends instead of hanging boot.
#[tokio::test]
async fn a_postmaster_that_never_answers_ends_the_wait() {
    let (dir, _guard) = socket_dir();
    let listener = tokio::net::UnixListener::bind(dir.join(".s.PGSQL.5432")).unwrap();
    let server = tokio::spawn(async move {
        let (_sock, _) = listener.accept().await.unwrap();
        std::future::pending::<()>().await;
    });
    let err = tokio::time::timeout(BOOT_DIAL_TIMEOUT * 2, wait_for_postgres(&spec_for(&dir)))
        .await
        .expect("the dial timeout ends the wait")
        .unwrap_err()
        .to_string();
    server.abort();
    assert!(err.contains("no answer within"), "{err}");
}

#[tokio::test]
async fn sqlx_reports_starting_up_as_not_up_yet() {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(starting_up_server(listener));
    let err = PgConnection::connect_with(&tcp_opts(port)).await.unwrap_err();
    server.await.unwrap();
    assert!(not_up_yet(&err), "{err:?}");
}
