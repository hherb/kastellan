//! A fingerprint file that is there and cannot be used (issue 1133).
//!
//! Read as "nothing provisioned", such a file turned the scan off, and the
//! connection's audit row read `allowed` / `ok`: the same as "scanned and clean".
//! Now a connection is not served while nobody knows what to look for on it, and
//! the row says so (`blocked_scan_unavailable`).
//!
//! The file here has a `version` this build does not know, which is what a core
//! and a proxy of different builds would give each other.

use std::io::{Read, Write};

use super::connect_line_scan::connect_with;
use super::plaintext_scan::{open_tunnel_knowing, record_all, replace_with};
use super::tls_scan::tls_session;
use super::*;

/// A fingerprint file of another build.
const UNUSABLE: &str = r#"{"version":2,"secrets":[]}"#;

/// What the block's reason reads. It names the fault and holds none of the file.
const REASON: &str =
    "leak scan unavailable: the fingerprint file has version 2, this build reads version 1";

#[test]
fn a_connect_is_refused_before_anything_is_resolved_or_dialled() {
    // `connect_with` resolves through a resolver that panics when asked.
    let (answer, decisions) = connect_with(UNUSABLE, "CONNECT api.example.com:443 HTTP/1.1");
    assert!(answer.starts_with("HTTP/1.1 403"), "{answer:?}");
    assert_eq!(decisions.len(), 1, "{decisions:?}");
    let block = &decisions[0];
    assert_eq!(block.verdict, Verdict::BlockedScanUnavailable);
    assert_eq!(block.reason, REASON);
    // The line was not scanned, so nothing of it is repeated.
    assert_eq!((block.host.as_str(), block.port, &block.resolved_ip), ("", 0, &None));
    assert!(block.leak.is_none());
}

/// The block that follows the allow of a connection that was open: it names the
/// connection, and the reason says the scan could not run.
fn assert_ended_unscanned(decisions: &[Decision], tls_intercepted: bool) {
    assert_eq!(decisions.len(), 2, "one allow, one block: {decisions:?}");
    let (allow, block) = (&decisions[0], &decisions[1]);
    assert_eq!(allow.verdict, Verdict::Allowed);
    assert_eq!(block.verdict, Verdict::BlockedScanUnavailable);
    assert_eq!(block.reason, REASON);
    assert_eq!(block.tls_intercepted, tls_intercepted);
    assert!(block.resolved_ip.is_some());
    assert_eq!(
        (&block.worker, &block.host, block.port, &block.resolved_ip),
        (&allow.worker, &allow.host, allow.port, &allow.resolved_ip),
    );
    assert!(block.leak.is_none());
}

#[test]
fn a_file_that_goes_bad_ends_an_open_plain_tunnel_before_the_next_byte() {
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

        replace_with(&t.hashes, UNUSABLE);
        t.worker.write_all(b"not a secret, as far as anyone can tell").unwrap();

        assert_ended_unscanned(&t.decisions(), false);
        assert_eq!(t.origin_saw(), b"G", "disable_mitm: {disable_mitm}");
    }
}

#[test]
fn a_file_that_goes_bad_ends_an_open_tls_session_before_the_next_byte() {
    let (decisions, origin_saw) = tls_session(
        |hashes| replace_with(hashes, UNUSABLE),
        b"not a secret, as far as anyone can tell",
    );
    assert_ended_unscanned(&decisions, true);
    assert_eq!(origin_saw, b"G");
}
