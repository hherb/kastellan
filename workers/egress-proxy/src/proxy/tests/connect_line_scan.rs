//! The credential-leak scan on the CONNECT line itself. A host name the worker
//! chose leaves the machine in a DNS query (when a suffix entry allows it) and is
//! written to `audit_log` whether or not it is allowed, so it is scanned before
//! anything is done with it.

use kastellan_leak_scan::serialize_hashes;

use super::plaintext_scan::{secret_fp, SECRET};
use super::*;

/// A resolver that must not be reached: asking it is already the leak.
struct NoResolve;
impl Resolve for NoResolve {
    fn resolve(&self, host: &str, _port: u16) -> std::io::Result<Vec<IpAddr>> {
        panic!("resolved {host}");
    }
}

/// What the handler answers to `line`, and its decisions.
fn connect(line: &str) -> (String, Vec<Decision>) {
    connect_with(&serialize_hashes(&[secret_fp()]), line)
}

/// [`connect`], with `hashes_text` as the whole of the fingerprint file.
pub(super) fn connect_with(hashes_text: &str, line: &str) -> (String, Vec<Decision>) {
    let dir = tempfile::tempdir().unwrap();
    let hashes = dir.path().join("secret_hashes.json");
    std::fs::write(&hashes, hashes_text).unwrap();
    let (mut worker, conn) = UnixStream::pair().unwrap();
    write!(worker, "{line}\r\n\r\n").unwrap();
    let mut reporter = VecReporter::default();
    install_provider();
    let ca = test_ca();
    let mut cache = crate::leaf_cache::LeafCache::new();
    let mut mitm = MitmCtx {
        ca: &ca,
        leaf_cache: &mut cache,
        upstream_tls: webpki_upstream(),
        secret_hashes_path: Some(hashes),
        disable_mitm: false,
    };
    handle_conn(conn, "web-fetch", &al(&[".example.com"]), &NoResolve, &mut reporter, &mut mitm);
    let mut answer = String::new();
    worker.read_to_string(&mut answer).unwrap();
    (answer, reporter.0)
}

#[test]
fn a_secret_in_the_connect_line_is_blocked_unresolved_and_not_repeated() {
    let secret = std::str::from_utf8(SECRET).unwrap();
    for line in [
        format!("CONNECT {secret}.example.com:443 HTTP/1.1"), // allowed by the suffix
        format!("CONNECT {secret}:443 HTTP/1.1"),             // refused, but audited
        format!("{secret} example.com:443 HTTP/1.1"),         // no CONNECT at all
    ] {
        let (answer, decisions) = connect(&line);
        assert!(answer.starts_with("HTTP/1.1 403"), "{answer:?}");
        assert_eq!(decisions.len(), 1, "{decisions:?}");
        let block = &decisions[0];
        assert_eq!(block.verdict, Verdict::BlockedCredentialLeak);
        assert_eq!(block.leak.as_ref().unwrap().direction, "request");
        assert_eq!(block.leak.as_ref().unwrap().offset, line.find(secret).unwrap() as u64);
        assert!(!block.to_line().contains(secret), "the row repeats the secret");
    }
}
