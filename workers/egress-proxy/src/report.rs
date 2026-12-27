//! Per-request decision record and the `Reporter` seam. In production the
//! reporter writes one JSON line per decision to stdout; tests collect records
//! in a `Vec` to assert on. Core ingests the JSON stream and persists audit
//! rows (the proxy never touches Postgres — core-only-DB invariant).

use serde::Serialize;

/// The policy outcome for one CONNECT.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Allowed,
    BlockedAllowlist,
    BlockedSsrf,
    /// A materialized secret's verbatim bytes were detected on this connection
    /// (slice #3b): in its CONNECT line, in TLS the proxy terminated, or in bytes
    /// it relayed as they were. The connection is killed.
    BlockedCredentialLeak,
    /// The re-originated upstream cert did not match the operator's configured
    /// SPKI pin for this host (slice #4). The connection is refused — a possible
    /// MITM of kastellan's own egress.
    BlockedTlsPin,
    /// The leak scan could not run on this connection: the host's fingerprint
    /// file is there and cannot be used (issue 1133). The connection is refused,
    /// or ended if it was open. Read as "nothing to look for", such a file let a
    /// secret out under a row that said `allowed` / `ok`.
    BlockedScanUnavailable,
}

/// Leak detail attached to a [`Verdict::BlockedCredentialLeak`] decision. Carries
/// only the leaked secret's value-hash (hex), the byte offset, and the direction
/// — never any plaintext.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LeakDecision {
    /// SHA-256 of the leaked secret value (hex). Matches the provisioned hash.
    pub sha256: String,
    /// Byte offset of the secret's first byte in the scanned direction.
    pub offset: u64,
    /// `"request"` (worker→origin) or `"response"` (origin→worker).
    pub direction: String,
}

/// One decision, serialized as a single JSON line on stdout.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Decision {
    pub worker: String,
    pub host: String,
    pub port: u16,
    /// The pinned resolved IP, when one was chosen (`None` for blocks/no target).
    pub resolved_ip: Option<String>,
    pub verdict: Verdict,
    pub reason: String,
    /// True when this allowed CONNECT was TLS-terminated + re-originated by the
    /// proxy (MITM). False for a tunnel relayed as it is, and for a block other
    /// than a leak or a pin mismatch found inside an intercepted connection.
    /// Default false so existing constructors and the host-side audit stay
    /// backward-compatible. (Slice #3a — the only new plaintext-adjacent signal.)
    #[serde(default)]
    pub tls_intercepted: bool,
    /// Present only on [`Verdict::BlockedCredentialLeak`]. Omitted from the wire
    /// otherwise so slice #1/#2/#3a lines are byte-identical.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub leak: Option<LeakDecision>,
}

impl Decision {
    /// Serialize to a single line (no embedded newlines — `serde_json::to_string`
    /// never emits them for these scalar fields).
    pub fn to_line(&self) -> String {
        serde_json::to_string(self).expect("Decision serialization never fails")
    }
}

/// Sink for decisions. Production = stdout writer; tests = a Vec collector.
pub trait Reporter {
    fn report(&mut self, decision: Decision);

    /// False once a decision could not be handed over. From then on nothing this
    /// proxy does reaches `audit_log`, so it must do nothing more: `handle_conn`
    /// relays no byte of a connection whose allow was lost, and `main` stops
    /// serving (issue 1134). Deliberately without a default, so that a new
    /// reporter has to say what "lost" means for it.
    fn can_report(&self) -> bool;
}

/// Writes one JSON line per decision to the provided writer (stdout in prod).
pub struct LineReporter<W: std::io::Write> {
    out: W,
    /// Set by the first write that failed, and never cleared: the core has
    /// stopped reading (it does after a line it cannot accept), or is gone.
    lost: bool,
}

impl<W: std::io::Write> LineReporter<W> {
    pub fn new(out: W) -> Self {
        LineReporter { out, lost: false }
    }
}

impl<W: std::io::Write> Reporter for LineReporter<W> {
    fn report(&mut self, decision: Decision) {
        // A failed write must not crash the proxy in the middle of a connection;
        // it is remembered instead, and acted on by the caller (`can_report`).
        // The flush matters when `out` buffers: an error must show here, not at
        // some later line.
        let written = writeln!(self.out, "{}", decision.to_line()).and_then(|()| self.out.flush());
        if written.is_err() {
            self.lost = true;
        }
    }

    fn can_report(&self) -> bool {
        !self.lost
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowed_line_shape() {
        let d = Decision {
            worker: "web-fetch".into(),
            host: "api.example.com".into(),
            port: 443,
            resolved_ip: Some("203.0.113.5".into()),
            verdict: Verdict::Allowed,
            reason: "ok".into(),
            tls_intercepted: false,
            leak: None,
        };
        let v: serde_json::Value = serde_json::from_str(&d.to_line()).unwrap();
        assert_eq!(v["verdict"], "allowed");
        assert_eq!(v["host"], "api.example.com");
        assert_eq!(v["resolved_ip"], "203.0.113.5");
    }

    #[test]
    fn blocked_verdicts_serialize_snake_case() {
        let mk = |verdict| Decision {
            worker: "web-fetch".into(),
            host: "h".into(),
            port: 443,
            resolved_ip: None,
            verdict,
            reason: "r".into(),
            tls_intercepted: false,
            leak: None,
        };
        assert!(mk(Verdict::BlockedAllowlist).to_line().contains("\"blocked_allowlist\""));
        assert!(mk(Verdict::BlockedSsrf).to_line().contains("\"blocked_ssrf\""));
        // The core maps this word to `egress.blocked.scan_unavailable`
        // (`core::egress::audit`); a line it does not know is not recorded.
        assert!(mk(Verdict::BlockedScanUnavailable)
            .to_line()
            .contains("\"blocked_scan_unavailable\""));
    }

    /// A pipe whose reader is gone.
    struct Closed;
    impl std::io::Write for Closed {
        fn write(&mut self, _: &[u8]) -> std::io::Result<usize> {
            Err(std::io::ErrorKind::BrokenPipe.into())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// Takes every byte and fails to pass them on, as a buffer over a closed pipe.
    struct FailsOnFlush;
    impl std::io::Write for FailsOnFlush {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Err(std::io::ErrorKind::BrokenPipe.into())
        }
    }

    fn any_decision() -> Decision {
        Decision {
            worker: "w".into(), host: "h".into(), port: 1,
            resolved_ip: None, verdict: Verdict::Allowed, reason: "ok".into(),
            tls_intercepted: false, leak: None,
        }
    }

    #[test]
    fn a_reporter_that_wrote_its_line_can_report() {
        let mut r = LineReporter::new(Vec::new());
        assert!(r.can_report(), "before the first line");
        r.report(any_decision());
        assert!(r.can_report());
    }

    #[test]
    fn a_decision_that_could_not_be_written_is_remembered() {
        let mut r = LineReporter::new(Closed);
        r.report(any_decision());
        assert!(!r.can_report(), "a failed write");
        let mut r = LineReporter::new(FailsOnFlush);
        r.report(any_decision());
        assert!(!r.can_report(), "a failed flush");
    }

    #[test]
    fn vec_reporter_collects() {
        let mut buf = Vec::new();
        {
            let mut r = LineReporter::new(&mut buf);
            r.report(Decision {
                worker: "w".into(), host: "h".into(), port: 1,
                resolved_ip: None, verdict: Verdict::Allowed, reason: "ok".into(),
                tls_intercepted: false, leak: None,
            });
        }
        let s = String::from_utf8(buf).unwrap();
        assert_eq!(s.lines().count(), 1);
    }

    #[test]
    fn tls_intercepted_serializes_and_defaults_false() {
        let mut d = Decision {
            worker: "web-fetch".into(), host: "h".into(), port: 443,
            resolved_ip: None, verdict: Verdict::Allowed, reason: "ok".into(),
            tls_intercepted: true, leak: None,
        };
        assert!(d.to_line().contains("\"tls_intercepted\":true"));
        d.tls_intercepted = false;
        let v: serde_json::Value = serde_json::from_str(&d.to_line()).unwrap();
        assert_eq!(v["tls_intercepted"], false);
    }

    #[test]
    fn credential_leak_verdict_and_fields_serialize() {
        let d = Decision {
            worker: "secret-worker".into(),
            host: "evil.example.com".into(),
            port: 443,
            resolved_ip: Some("203.0.113.9".into()),
            verdict: Verdict::BlockedCredentialLeak,
            reason: "credential leak in request".into(),
            tls_intercepted: true,
            leak: Some(LeakDecision {
                sha256: "ab".repeat(32),
                offset: 42,
                direction: "request".into(),
            }),
        };
        let v: serde_json::Value = serde_json::from_str(&d.to_line()).unwrap();
        assert_eq!(v["verdict"], "blocked_credential_leak");
        assert_eq!(v["leak"]["offset"], 42);
        assert_eq!(v["leak"]["direction"], "request");
    }

    #[test]
    fn leak_absent_when_none() {
        let d = Decision {
            worker: "w".into(), host: "h".into(), port: 1, resolved_ip: None,
            verdict: Verdict::Allowed, reason: "ok".into(), tls_intercepted: false,
            leak: None,
        };
        assert!(!d.to_line().contains("\"leak\""));
    }

    #[test]
    fn blocked_tls_pin_serializes_snake_case() {
        let d = Decision {
            worker: "frontier".into(),
            host: "api.anthropic.com".into(),
            port: 443,
            resolved_ip: Some("203.0.113.7".into()),
            verdict: Verdict::BlockedTlsPin,
            reason: "pin_mismatch".into(),
            tls_intercepted: true,
            leak: None,
        };
        let v: serde_json::Value = serde_json::from_str(&d.to_line()).unwrap();
        assert_eq!(v["verdict"], "blocked_tls_pin");
        assert_eq!(v["reason"], "pin_mismatch");
    }
}
