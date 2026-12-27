//! The real, sandboxed proxy refuses to serve what `audit_log` could not show
//! (issues 1133 and 1134). The unit tests in `workers/egress-proxy` hold each
//! decision; these hold that the *binary* acts on them: that a refused
//! connection really is refused under the sandbox, and that the process really
//! exits.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use kastellan_core::egress::audit::decision_to_audit;
use kastellan_core::egress::leak_provision::{write_secret_hashes, SECRET_HASHES_FILE_NAME};
use kastellan_core::egress::spawn::{spawn_sidecar, Mitm, SidecarHandle, SidecarSpawn};
use kastellan_tests_common::egress_forcing::short_scratch_root;
use kastellan_tests_common::skip::skip_line;
use kastellan_tests_common::{backend, skip_if_sandbox_unavailable, unique_suffix};

use super::proxy_binary_or_skip;

/// Longer than any step here takes; reached only by a hang.
const DEADLINE: Duration = Duration::from_secs(10);

/// A sidecar that allows the loopback origin at `port` and nothing else, in a
/// scratch dir of its own. `None` (after a `[SKIP]` line) where the sandbox or
/// the binary is missing.
fn sidecar(topic: &str, port: u16) -> Option<(SidecarHandle, PathBuf)> {
    if skip_if_sandbox_unavailable() {
        return None;
    }
    let Some(binary) = proxy_binary_or_skip() else {
        eprint!("{}", skip_line("egress-proxy binary not built"));
        return None;
    };
    // Short, or `<scratch>/egress.sock` overflows `sun_path` on macOS.
    let scratch = short_scratch_root(&format!("{topic}-{}", unique_suffix()));
    std::fs::create_dir_all(&scratch).unwrap();
    // With its port: an entry without one is allowed under another reason.
    let allowlist = vec![format!("127.0.0.1:{port}")];
    let spec = SidecarSpawn {
        binary: &binary,
        allowlist: &allowlist,
        scratch: &scratch,
        worker: "web-fetch",
        cert_pins_json: None,
        mitm: Mitm::Intercept { upstream_extra_ca: None },
        long_lived: false,
    };
    let handle = spawn_sidecar(backend().as_ref(), &spec).expect("sidecar spawns and binds UDS");
    Some((handle, scratch))
}

/// An origin on loopback that answers `PONG` to whatever it reads first, for
/// every connection, and sends what it read to the returned channel.
fn origin() -> (u16, mpsc::Receiver<Vec<u8>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let (tx, saw) = mpsc::channel();
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            let Ok(mut s) = conn else { return };
            let mut buf = [0u8; 8];
            let n = s.read(&mut buf).unwrap_or(0);
            if n > 0 {
                let _ = s.write_all(b"PONG");
            }
            if tx.send(buf[..n].to_vec()).is_err() {
                return;
            }
        }
    });
    (port, saw)
}

/// Send a CONNECT for the origin at `port` and return the connection with the
/// first line of the proxy's answer.
fn connect(uds: &Path, port: u16) -> (UnixStream, String) {
    let mut client = UnixStream::connect(uds).expect("the proxy listens");
    client.set_read_timeout(Some(DEADLINE)).unwrap();
    write!(client, "CONNECT 127.0.0.1:{port} HTTP/1.1\r\n\r\n").unwrap();
    // Byte by byte up to the blank line: what follows it belongs to the tunnel.
    let mut head = Vec::new();
    let mut byte = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") && client.read(&mut byte).unwrap_or(0) == 1 {
        head.push(byte[0]);
    }
    let first = String::from_utf8_lossy(&head).lines().next().unwrap_or_default().to_string();
    (client, first)
}

/// Issue 1133. A fingerprint file the proxy cannot use used to be read as
/// "nothing provisioned": the connection was served, unscanned, and its row
/// read `egress.allowed` / `ok`.
#[test]
fn an_unusable_fingerprint_file_refuses_the_connection_and_the_row_says_why() {
    let (port, origin_saw) = origin();
    let Some((mut handle, scratch)) = sidecar("badfp", port) else {
        return;
    };
    let decisions = BufReader::new(handle.stdout().expect("child stdout piped"));

    // A file of another build's version, where the core writes its own.
    std::fs::write(scratch.join(SECRET_HASHES_FILE_NAME), r#"{"version":2,"secrets":[]}"#)
        .unwrap();
    let (_refused, answer) = connect(&handle.uds_path, port);
    assert!(answer.starts_with("HTTP/1.1 403"), "got {answer:?}");

    // The file as the core writes it: the same proxy serves again, so it was
    // the file that refused the first connection.
    write_secret_hashes(&scratch, &[]).expect("provision an empty list");
    let (mut served, answer) = connect(&handle.uds_path, port);
    assert!(answer.starts_with("HTTP/1.1 200"), "got {answer:?}");
    served.write_all(b"ping").unwrap();
    let mut pong = [0u8; 4];
    served.read_exact(&mut pong).unwrap();
    assert_eq!(&pong, b"PONG");
    // Only the served connection ever reached the origin.
    assert_eq!(origin_saw.recv_timeout(DEADLINE).unwrap(), b"ping");

    let rows: Vec<_> = decisions
        .lines()
        .map_while(Result::ok)
        .take(2)
        .map(|line| decision_to_audit(&line).expect("every line is a decision the core knows"))
        .collect();
    handle.shutdown();
    let _ = std::fs::remove_dir_all(&scratch);

    assert_eq!(rows[0].action, "egress.blocked.scan_unavailable");
    assert_eq!(
        rows[0].payload["reason"],
        "leak scan unavailable: the fingerprint file has version 2, this build reads version 1"
    );
    assert_eq!(rows[1].action, "egress.allowed");
    assert_eq!(rows[1].payload["reason"], "ok");
}

/// Issue 1134. Once the core has stopped reading the decisions, the proxy used
/// to go on serving, with every write of a decision failing unnoticed.
#[test]
fn a_proxy_whose_decisions_are_no_longer_read_stops_serving() {
    let (port, origin_saw) = origin();
    let Some((mut handle, scratch)) = sidecar("unread", port) else {
        return;
    };
    // What the core's ingest does when it gives up on the stream: it lets go of
    // the pipe.
    drop(handle.stdout().expect("child stdout piped"));

    // The proxy learns of it at its first decision. It has answered 200 by
    // then, so the refusal shows as a tunnel that carries nothing.
    let (mut client, answer) = connect(&handle.uds_path, port);
    assert!(answer.starts_with("HTTP/1.1 200"), "got {answer:?}");
    client.write_all(b"ping").unwrap();
    let mut rest = Vec::new();
    let _ = client.read_to_end(&mut rest);
    assert_eq!(rest, b"", "relayed although no audit row could be written");
    // The origin saw the connection that tests whether it answers, and no byte.
    assert_eq!(origin_saw.recv_timeout(DEADLINE).unwrap(), b"");

    // And the process is gone, which is what tells the core (`EgressSidecar::exited`).
    let started = Instant::now();
    let status = loop {
        if let Some(status) = handle.exit_status().expect("poll the sidecar") {
            break status;
        }
        assert!(started.elapsed() < DEADLINE, "the proxy is still running");
        std::thread::sleep(Duration::from_millis(20));
    };
    assert!(!status.success(), "an exit for this reason is not a clean one: {status}");
    handle.shutdown();
    let _ = std::fs::remove_dir_all(&scratch);
}
