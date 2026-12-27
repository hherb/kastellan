//! What a tunnel's transport does to it, and what happens when the proxy can no
//! longer report (issue 1134). Both are about one rule: `audit_log` must not show
//! less than what happened on a connection.

use std::io::{Read, Write};

use super::plaintext_scan::{open_tunnel, open_tunnel_reporting, record_all};
use super::*;

#[test]
fn an_origin_that_resets_the_connection_is_said() {
    // Before: one `allowed` / `ok` row, the same as for a request that was
    // answered. A service that resets every request could not be told from one
    // that works.
    let mut t = open_tunnel(false, |s| {
        // Closed with the request unread: the kernel answers that with a reset.
        let mut first = [0u8; 1];
        s.peek(&mut first).unwrap();
        drop(s);
        Vec::new()
    });
    t.worker.write_all(b"GET / HTTP/1.1\r\n\r\n").unwrap();

    let decisions = t.decisions();
    assert_eq!(decisions.len(), 2, "one allow, and what became of it: {decisions:?}");
    let (allow, failed) = (&decisions[0], &decisions[1]);
    assert_eq!(allow.reason, "ok");
    // Not a policy verdict: the connection was allowed, and it failed.
    assert_eq!(failed.verdict, Verdict::Allowed);
    assert!(!failed.tls_intercepted);
    assert!(
        failed.reason.starts_with("tunnel_failed: relay response read: "),
        "{}",
        failed.reason
    );
    assert_eq!(
        (&failed.worker, &failed.host, failed.port, &failed.resolved_ip),
        (&allow.worker, &allow.host, allow.port, &allow.resolved_ip),
    );
}

#[test]
fn nothing_is_relayed_on_a_plain_tunnel_whose_allow_could_not_be_reported() {
    let mut t = open_tunnel_reporting::<LostReporter>(&[], false, record_all);
    t.worker.write_all(b"payload").unwrap();

    // The handler was handed the allow and nothing after it: it went no further.
    let decisions = t.decisions();
    assert_eq!(decisions.len(), 1, "{decisions:?}");
    assert_eq!(decisions[0].verdict, Verdict::Allowed);
    assert_eq!(t.origin_saw(), b"", "relayed without an audit row");
    // And the worker's connection is closed, not left to hang.
    let mut rest = Vec::new();
    let _ = t.worker.read_to_end(&mut rest);
    assert_eq!(rest, b"");
}

#[test]
fn no_tls_session_is_opened_when_its_allow_could_not_be_reported() {
    // 0x16 is how a TLS handshake begins, so this takes the intercepting branch.
    let mut t = open_tunnel_reporting::<LostReporter>(&[], false, record_all);
    t.worker.write_all(&[0x16, 0x03, 0x01]).unwrap();

    // Had the handler gone on, the handshake would have failed on these bytes
    // and a second decision (`mitm_failed: …`) would be here.
    let decisions = t.decisions();
    assert_eq!(decisions.len(), 1, "{decisions:?}");
    assert!(decisions[0].tls_intercepted);
    // The origin saw only the connection that tests whether it answers.
    assert_eq!(t.origin_saw(), b"");
}
