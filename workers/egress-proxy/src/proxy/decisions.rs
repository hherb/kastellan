//! The decisions `handle_conn` reports, built in one place so that a row reads
//! the same whichever path produced it. All of it is pure.

use std::net::IpAddr;

use crate::mitm::relay::Stop;
use crate::report::{Decision, LeakDecision, Verdict};

/// A refusal before anything was dialled.
pub(super) fn blocked(worker: &str, host: &str, port: u16, verdict: Verdict, reason: &str) -> Decision {
    Decision {
        worker: worker.into(), host: host.into(), port,
        resolved_ip: None, verdict, reason: reason.into(), tls_intercepted: false,
        leak: None,
    }
}

/// An allowed CONNECT to the pinned `ip`. `reason` is `ok` (or the host-only
/// marker) for the allow itself, and `<what>_failed: …` for a transport failure
/// on a connection that policy had allowed: that is not a policy verdict, so the
/// verdict stays `Allowed` and the reason says what went wrong.
pub(super) fn allowed(
    worker: &str,
    host: &str,
    port: u16,
    ip: IpAddr,
    tls_intercepted: bool,
    reason: impl Into<String>,
) -> Decision {
    Decision {
        worker: worker.into(), host: host.into(), port,
        resolved_ip: Some(ip.to_string()), verdict: Verdict::Allowed,
        reason: reason.into(), tls_intercepted, leak: None,
    }
}

/// The decision for a connection the proxy ended itself ([`Stop`]): a secret was
/// seen on it, or the scan could not run. One function for both relays and the
/// CONNECT line, so the audit row reads the same whether or not the TLS was
/// terminated here (`tls_intercepted` says which).
pub(super) fn stop_block(
    worker: &str,
    host: &str,
    port: u16,
    ip: Option<IpAddr>,
    tls_intercepted: bool,
    stop: Stop,
) -> Decision {
    let (verdict, reason, leak) = match stop {
        Stop::Leak(report) => {
            let direction = report.direction.as_str();
            (
                Verdict::BlockedCredentialLeak,
                format!("credential leak in {direction}"),
                Some(LeakDecision {
                    sha256: report.sha256_hex,
                    offset: report.offset,
                    direction: direction.to_string(),
                }),
            )
        }
        // `why` says where the file is wrong and never what it holds
        // (`kastellan_leak_scan::HashesError`).
        Stop::ScanUnavailable(why) => (
            Verdict::BlockedScanUnavailable,
            format!("{SCAN_UNAVAILABLE}: {why}"),
            None,
        ),
    };
    Decision {
        worker: worker.into(),
        host: host.into(),
        port,
        resolved_ip: ip.map(|ip| ip.to_string()),
        verdict,
        reason,
        tls_intercepted,
        leak,
    }
}

/// How the reason of a [`Verdict::BlockedScanUnavailable`] decision begins.
pub(super) const SCAN_UNAVAILABLE: &str = "leak scan unavailable";

/// Classify an `intercept` error string into the decision it should produce.
/// A pin mismatch (the verifier's marker) is a security *block*
/// (`BlockedTlsPin` / `pin_mismatch`); anything else is a transport failure on
/// an already-allowed CONNECT (`Allowed` / `mitm_failed: …`).
pub(super) fn classify_mitm_error(err: &str) -> (Verdict, String) {
    if err.contains(crate::pins::PIN_MISMATCH_MARKER) {
        (Verdict::BlockedTlsPin, "pin_mismatch".to_string())
    } else {
        (Verdict::Allowed, format!("mitm_failed: {err}"))
    }
}
