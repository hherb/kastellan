//! The credential-leak scan on a tunnel the proxy does **not** TLS-terminate
//! (issue 1124, item 2): plain `http` to a declared local endpoint, any other
//! non-TLS bytes a worker sends to an allowlisted host, and every connection of
//! a worker whose TLS we do not intercept.
//!
//! Each test drives the real [`handle_conn`] over a real Unix socket, with a
//! real TCP origin on loopback and a real `secret_hashes.json`.
//!
//! The proxy serves one connection at a time (`main`'s accept loop joins each
//! handler before the next), so "the handler returns" is part of the contract:
//! a handler that hangs takes the worker's whole network with it. The harness
//! therefore waits for the decisions with a deadline, never with a bare `join`.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::Duration;

use kastellan_leak_scan::{fingerprint_value, serialize_hashes, SecretFingerprint};

use super::*;

pub(super) const SECRET: &[u8] = b"sk-local-endpoint-secret-0001";

/// Longer than any step of these tests takes; reached only by a hang.
pub(super) const DEADLINE: Duration = Duration::from_secs(10);

/// The origin's own read timeout. Longer than [`DEADLINE`], or the origin giving
/// up would end a tunnel that the handler failed to end, and hide the hang.
pub(super) const ORIGIN_TIMEOUT: Duration = Duration::from_secs(30);

/// A write that makes no progress for this long has filled every buffer between
/// the two ends.
const STALLED: Duration = Duration::from_millis(500);

/// One CONNECT tunnel, established: the worker's end, and where the handler's
/// decisions and the origin's record of what reached it will arrive.
pub(super) struct Tunnel {
    pub(super) worker: UnixStream,
    decisions: mpsc::Receiver<Vec<Decision>>,
    origin_saw: mpsc::Receiver<Vec<u8>>,
    pub(super) hashes: PathBuf,
    /// Holds the socket and `secret_hashes.json` for the test's length.
    _dir: tempfile::TempDir,
}

/// Replace the fingerprint file as the core does: a new file, renamed over it.
pub(super) fn provision(hashes: &Path, fps: &[SecretFingerprint]) {
    replace_with(hashes, &serialize_hashes(fps));
}

/// Put `text` in the fingerprint file's place, by a rename as the core does it,
/// so that a reader sees the old file or the new one and never half of one.
pub(super) fn replace_with(hashes: &Path, text: &str) {
    let tmp = hashes.with_extension("tmp");
    std::fs::write(&tmp, text).unwrap();
    std::fs::rename(&tmp, hashes).unwrap();
}

pub(super) fn secret_fp() -> SecretFingerprint {
    fingerprint_value(SECRET).unwrap()
}

/// Start an origin that runs `serve`, a handler that knows `SECRET`, and a
/// worker that has read its `200`. `serve` returns the bytes that reached it.
pub(super) fn open_tunnel(
    disable_mitm: bool,
    serve: impl FnOnce(TcpStream) -> Vec<u8> + Send + 'static,
) -> Tunnel {
    open_tunnel_knowing(&[secret_fp()], disable_mitm, serve)
}

/// [`open_tunnel`], with a handler that knows `fps` when the tunnel opens.
pub(super) fn open_tunnel_knowing(
    fps: &[SecretFingerprint],
    disable_mitm: bool,
    serve: impl FnOnce(TcpStream) -> Vec<u8> + Send + 'static,
) -> Tunnel {
    open_tunnel_reporting::<VecReporter>(fps, disable_mitm, serve)
}

/// [`open_tunnel_knowing`], with a handler that reports to an `R`.
pub(super) fn open_tunnel_reporting<R: Recorded>(
    fps: &[SecretFingerprint],
    disable_mitm: bool,
    serve: impl FnOnce(TcpStream) -> Vec<u8> + Send + 'static,
) -> Tunnel {
    let origin = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = origin.local_addr().unwrap();
    let (saw_tx, origin_saw) = mpsc::channel();
    std::thread::spawn(move || {
        let (s, _) = origin.accept().unwrap();
        s.set_read_timeout(Some(ORIGIN_TIMEOUT)).unwrap();
        let _ = saw_tx.send(serve(s));
    });

    let dir = tempfile::tempdir().unwrap();
    let hashes = dir.path().join("secret_hashes.json");
    provision(&hashes, fps);
    let sock = dir.path().join("egress.sock");
    let listener = UnixListener::bind(&sock).unwrap();
    let allow = eps(&[&addr.to_string()]);
    let hashes_for_handler = hashes.clone();
    let (dec_tx, decisions) = mpsc::channel();
    std::thread::spawn(move || {
        let (conn, _) = listener.accept().unwrap();
        let mut reporter = R::default();
        install_provider();
        let ca = test_ca();
        let mut cache = crate::leaf_cache::LeafCache::new();
        let mut mitm = MitmCtx {
            ca: &ca,
            leaf_cache: &mut cache,
            upstream_tls: webpki_upstream(),
            secret_hashes_path: Some(hashes_for_handler),
            disable_mitm,
        };
        handle_conn(conn, "web-fetch", &allow, &StdResolve, &mut reporter, &mut mitm);
        let _ = dec_tx.send(reporter.decisions());
    });

    let mut worker = UnixStream::connect(&sock).unwrap();
    worker.set_read_timeout(Some(DEADLINE)).unwrap();
    write!(worker, "CONNECT {addr} HTTP/1.1\r\n\r\n").unwrap();
    let mut head = [0u8; 39]; // "HTTP/1.1 200 Connection Established\r\n\r\n"
    worker.read_exact(&mut head).unwrap();
    assert!(head.starts_with(b"HTTP/1.1 200"));
    Tunnel { worker, decisions, origin_saw, hashes, _dir: dir }
}

impl Tunnel {
    /// The handler's decisions, once it has returned.
    pub(super) fn decisions(&self) -> Vec<Decision> {
        self.decisions.recv_timeout(DEADLINE).expect("the handler never returned")
    }
    /// Every byte that reached the origin.
    pub(super) fn origin_saw(&self) -> Vec<u8> {
        self.origin_saw.recv_timeout(DEADLINE).expect("the origin never finished")
    }
}

/// Origin that only records, until its peer closes (or resets) the connection.
pub(super) fn record_all(mut s: TcpStream) -> Vec<u8> {
    let mut got = Vec::new();
    let _ = s.read_to_end(&mut got);
    got
}

/// Write until nothing more is taken: every buffer up to the far end is full, and
/// the relay is blocked in its own write.
macro_rules! fill {
    ($stream:expr) => {{
        $stream.set_write_timeout(Some(STALLED)).unwrap();
        while $stream.write(&[b'x'; 64 * 1024]).is_ok() {}
        $stream.set_write_timeout(None).unwrap();
    }};
}

/// The last decision is the block: of the connection that was allowed, naming
/// the secret by its hash. Exactly one allow comes before it.
pub(super) fn assert_leak(
    decisions: &[Decision],
    tls_intercepted: bool,
    direction: &str,
    offset: u64,
) {
    assert_eq!(decisions.len(), 2, "one allow, one block: {decisions:?}");
    let (allow, block) = (&decisions[0], &decisions[1]);
    assert_eq!(allow.verdict, Verdict::Allowed);
    assert_eq!(block.verdict, Verdict::BlockedCredentialLeak);
    assert_eq!(block.tls_intercepted, tls_intercepted);
    assert_eq!(block.reason, format!("credential leak in {direction}"));
    assert!(block.resolved_ip.is_some());
    assert_eq!(
        (&block.worker, &block.host, block.port, &block.resolved_ip),
        (&allow.worker, &allow.host, allow.port, &allow.resolved_ip),
    );
    let leak = block.leak.as_ref().expect("a leak block carries its detail");
    let sha256: String = secret_fp().sha256.iter().map(|b| format!("{b:02x}")).collect();
    assert_eq!(leak.sha256, sha256, "the row names the secret that leaked");
    assert_eq!(leak.direction, direction);
    assert_eq!(leak.offset, offset);
}

#[test]
fn a_secret_in_a_plain_http_request_never_reaches_the_origin() {
    let mut t = open_tunnel(false, record_all);
    let mut req = b"GET /?key=".to_vec();
    req.extend_from_slice(SECRET);
    req.extend_from_slice(b" HTTP/1.1\r\n\r\n");
    t.worker.write_all(&req).unwrap();

    assert_leak(&t.decisions(), false, "request", 10);
    assert_eq!(t.origin_saw(), b"", "the chunk that holds the secret is not forwarded");
}

#[test]
fn a_secret_split_over_two_writes_is_not_completed() {
    // The origin answers the first half, so the test knows it was relayed on
    // its own before the second half is sent.
    let mut t = open_tunnel(false, |mut s| {
        let mut got = vec![0u8; 9];
        s.read_exact(&mut got).unwrap();
        s.write_all(b"+").unwrap();
        got.extend(record_all(s));
        got
    });
    t.worker.write_all(&SECRET[..9]).unwrap();
    let mut ack = [0u8; 1];
    t.worker.read_exact(&mut ack).unwrap();
    t.worker.write_all(&SECRET[9..]).unwrap();

    assert_leak(&t.decisions(), false, "request", 0);
    assert_eq!(t.origin_saw(), &SECRET[..9], "the half that completes it is held back");
}

#[test]
fn a_secret_in_a_plain_http_response_never_reaches_the_worker() {
    // The origin keeps its connection open after the leak: the handler has to
    // end the tunnel itself.
    let mut t = open_tunnel(false, |mut s| {
        let mut buf = [0u8; 4];
        s.read_exact(&mut buf).unwrap();
        s.write_all(b"token=").unwrap();
        s.write_all(SECRET).unwrap();
        record_all(s)
    });
    t.worker.write_all(b"ping").unwrap();

    let mut got = Vec::new();
    let _ = t.worker.read_to_end(&mut got);
    // The origin's two writes may arrive as one chunk, which is then held back
    // whole.
    assert!(b"token=".starts_with(&got[..]), "the worker read {} bytes", got.len());
    assert_leak(&t.decisions(), false, "response", 6);
}

#[test]
fn a_transparent_tunnel_is_scanned_too() {
    // `disable_mitm` leaves TLS alone; it does not excuse bytes sent in clear.
    let mut t = open_tunnel(true, record_all);
    t.worker.write_all(SECRET).unwrap();

    assert_leak(&t.decisions(), false, "request", 0);
    assert_eq!(t.origin_saw(), b"");
}

#[test]
fn a_transparent_tunnel_is_scanned_behind_a_tls_looking_first_byte() {
    // One 0x16 in front must not turn the scan off: nothing here checks that
    // what follows is TLS.
    let mut t = open_tunnel(true, record_all);
    let mut bytes = vec![0x16];
    bytes.extend_from_slice(SECRET);
    t.worker.write_all(&bytes).unwrap();

    assert_leak(&t.decisions(), false, "request", 1);
    assert_eq!(t.origin_saw(), b"");
}

#[test]
fn clean_traffic_passes_whole_and_an_origin_that_closes_ends_the_tunnel() {
    // More than one read buffer each way, so nothing is lost between chunks.
    let body: Vec<u8> = (0..100_000u32).map(|i| (i % 251) as u8).collect();
    let (up, down) = (body.clone(), body.clone());
    let mut t = open_tunnel(false, move |mut s| {
        let mut got = vec![0u8; up.len() + 1];
        s.read_exact(&mut got).unwrap();
        s.write_all(&down).unwrap();
        got
    });
    // A leading `G`: a first byte of 0x16 would be taken for TLS.
    let mut req = vec![b'G'];
    req.extend_from_slice(&body);
    t.worker.write_all(&req).unwrap();
    let mut got = Vec::new();
    t.worker.read_to_end(&mut got).unwrap();
    assert!(got == body, "the response arrived changed ({} bytes)", got.len());
    assert!(t.origin_saw() == req, "the request arrived changed");

    // `worker` is still open here. The handler must not wait for it.
    let decisions = t.decisions();
    assert_eq!(decisions.len(), 1, "no block for clean traffic: {decisions:?}");
    assert_eq!(decisions[0].verdict, Verdict::Allowed);
}

#[test]
fn a_worker_that_finishes_sending_still_gets_its_answer() {
    // The origin answers only once it has seen the end of the request.
    let mut t = open_tunnel(false, |mut s| {
        let mut got = Vec::new();
        s.read_to_end(&mut got).expect("the end of the request reaches the origin");
        s.write_all(b"answer").unwrap();
        got
    });
    t.worker.write_all(b"request").unwrap();
    t.worker.shutdown(std::net::Shutdown::Write).unwrap();

    let mut got = Vec::new();
    t.worker.read_to_end(&mut got).unwrap();
    assert_eq!(got, b"answer");
    assert_eq!(t.origin_saw(), b"request");
    assert_eq!(t.decisions().len(), 1);
}

#[test]
fn a_secret_provisioned_after_the_tunnel_opened_is_caught() {
    // A compromised worker can open its tunnel before a call hands it a secret.
    // The core writes the fingerprint before it hands over the value.
    for disable_mitm in [false, true] {
        let mut t = open_tunnel_knowing(&[], disable_mitm, |mut s| {
            let mut got = vec![0u8; 1];
            s.read_exact(&mut got).unwrap();
            s.write_all(b"+").unwrap();
            got.extend(record_all(s));
            got
        });
        t.worker.write_all(b"G").unwrap();
        let mut ack = [0u8; 1];
        t.worker.read_exact(&mut ack).unwrap();

        provision(&t.hashes, &[secret_fp()]);
        t.worker.write_all(SECRET).unwrap();

        assert_leak(&t.decisions(), false, "request", 1);
        assert_eq!(t.origin_saw(), b"G", "disable_mitm: {disable_mitm}");
    }
}

#[test]
fn a_request_leak_ends_a_tunnel_whose_worker_does_not_read() {
    // The response direction is blocked writing to the worker when the leak is
    // seen. It must be woken, or the block is never reported.
    let (full_tx, full) = mpsc::channel();
    let mut t = open_tunnel(false, move |mut s| {
        let mut first = [0u8; 1];
        s.read_exact(&mut first).unwrap();
        fill!(s);
        full_tx.send(()).unwrap();
        record_all(s)
    });
    t.worker.write_all(b"G").unwrap();
    full.recv_timeout(DEADLINE).unwrap();
    t.worker.write_all(SECRET).unwrap();

    assert_leak(&t.decisions(), false, "request", 1);
    assert_eq!(t.origin_saw(), b"");
}

#[test]
fn a_response_leak_ends_a_tunnel_whose_origin_does_not_read() {
    // The mirror case: the request direction is blocked writing to the origin.
    let (full_tx, full) = mpsc::channel::<()>();
    let (done_tx, done) = mpsc::channel::<()>();
    let mut t = open_tunnel(false, move |mut s| {
        full.recv_timeout(DEADLINE).unwrap();
        s.write_all(SECRET).unwrap();
        let _ = done.recv_timeout(ORIGIN_TIMEOUT); // open, and unread
        Vec::new()
    });
    fill!(t.worker);
    full_tx.send(()).unwrap();

    assert_leak(&t.decisions(), false, "response", 0);
    drop(done_tx);
}

#[test]
fn an_origin_that_half_closes_without_reading_ends_the_tunnel() {
    let (full_tx, full) = mpsc::channel::<()>();
    let (done_tx, done) = mpsc::channel::<()>();
    let mut t = open_tunnel(false, move |s| {
        full.recv_timeout(DEADLINE).unwrap();
        s.shutdown(std::net::Shutdown::Write).unwrap();
        let _ = done.recv_timeout(ORIGIN_TIMEOUT); // open, and unread
        Vec::new()
    });
    fill!(t.worker);
    full_tx.send(()).unwrap();

    assert_eq!(t.decisions().len(), 1);
    drop(done_tx);
}

#[test]
fn a_worker_that_goes_away_ends_the_tunnel_while_the_origin_still_sends() {
    let mut t = open_tunnel(false, |mut s| {
        while s.write(&[b'x'; 64 * 1024]).is_ok() {}
        Vec::new()
    });
    t.worker.write_all(b"G").unwrap();
    t.worker.shutdown(std::net::Shutdown::Both).unwrap();

    // The handler returns (that is the hang this test is for), and says that the
    // origin's answer did not all arrive (issue 1134).
    let decisions = t.decisions();
    assert_eq!(decisions.len(), 2, "{decisions:?}");
    assert_eq!(decisions[1].verdict, Verdict::Allowed);
    assert!(
        decisions[1].reason.starts_with("tunnel_failed: relay response write: "),
        "{}",
        decisions[1].reason
    );
}
