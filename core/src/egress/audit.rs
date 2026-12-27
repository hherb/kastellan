//! Pure mapping from one egress-proxy decision JSON line to an audit row.
//! Keeps the proxy's wire format (snake_case verdicts) as the single source of
//! truth; the DB insert (PG-gated) lives in the e2e, not here.

use serde::Deserialize;

/// Canonical audit actor for egress-proxy decisions.
pub const ACTOR: &str = "egress_proxy";

/// Nested leak detail on a `blocked_credential_leak` decision line (slice #3b).
#[derive(Debug, Deserialize)]
struct LeakLine {
    sha256: String,
    offset: u64,
    direction: String,
}

/// The shape one proxy stdout line deserializes into. Mirrors
/// `egress-proxy::report::Decision`.
#[derive(Debug, Deserialize)]
struct DecisionLine {
    worker: String,
    host: String,
    port: u16,
    resolved_ip: Option<String>,
    verdict: String,
    reason: String,
    /// Whether the proxy MITM-terminated this connection's TLS (slice #3a).
    /// Absent on slice #1/#2 lines → defaults false, so old streams still parse.
    #[serde(default)]
    tls_intercepted: bool,
    /// Present only on a credential-leak line (slice #3b). Absent otherwise.
    #[serde(default)]
    leak: Option<LeakLine>,
}

/// An audit row ready for `kastellan_db::audit::insert` (actor + action + payload).
#[derive(Debug, PartialEq, Eq)]
pub struct EgressAuditRow {
    pub actor: &'static str,
    pub action: String,
    pub payload: serde_json::Value,
}

/// Why a line of the sidecar's stream produced no audit row.
///
/// Says nothing of the line's content. The sidecar terminates the worker's TLS,
/// so a compromised one holds whatever the worker sent, and what this type says
/// goes to the daemon log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unrecorded {
    /// Not the JSON of a decision.
    NotADecision,
    /// A decision with a verdict this build does not know. Binaries of one build
    /// agree on the verdicts, so this is a sidecar of another build, or noise.
    UnknownVerdict,
}

impl std::fmt::Display for Unrecorded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Unrecorded::NotADecision => "the line is not a decision",
            Unrecorded::UnknownVerdict => "the decision has a verdict this build does not know",
        })
    }
}

/// How a decision stream ended, and what was lost on the way.
#[derive(Debug, PartialEq, Eq)]
pub struct IngestEnd {
    pub why: IngestStop,
    /// Lines that produced no audit row ([`Unrecorded`]).
    pub unrecorded: u64,
}

/// Why [`ingest_decisions_into`] stopped reading.
#[derive(Debug, PartialEq, Eq)]
pub enum IngestStop {
    /// The sidecar closed its end: it was taken down with its worker. The one
    /// ordinary end.
    Eof,
    /// A line over [`MAX_DECISION_LINE_BYTES`]. A protocol fault.
    OverCap,
    /// The read failed; the OS's words for it.
    ReadFailed(String),
}

/// Drive an egress-proxy decision stream: read it line by line, map each valid
/// decision line to an [`EgressAuditRow`] via [`decision_to_audit`], and hand
/// the row to `on_row`. A line that is no valid decision is skipped (a
/// compromised proxy emitting garbage can never widen anything — it only fails
/// to produce a row) **and counted**. Returns when the reader hits EOF, a read
/// error or an over-cap line, saying which.
///
/// **Nothing ends or is skipped here without a line in the daemon log** (issue
/// 1134): a skipped line is logged once, the first time, and the total when the
/// stream ends (a sidecar that floods cannot flood the log); an end that is not
/// the sidecar's own is an error. Returning drops `reader`, which closes the
/// sidecar's stdout: its next decision cannot be written, and it stops serving
/// (`egress-proxy::main`). So a stream we stopped reading is not followed by
/// traffic that nothing records.
///
/// Pure over its I/O source + sink, so the loop is unit-testable without
/// Postgres or a live proxy; the live wrapper ([`super::net_worker`]) supplies
/// an `on_row` that inserts into `audit_log`.
pub fn ingest_decisions_into<R, F>(mut reader: R, worker: &str, mut on_row: F) -> IngestEnd
where
    R: std::io::BufRead,
    F: FnMut(EgressAuditRow),
{
    use kastellan_protocol::{read_capped_record, Record};
    let mut unrecorded = 0u64;
    let why = loop {
        // Bounded read (security audit 2026-09-02, egress F2): `lines()` grew
        // one String until `\n` with no cap, so a compromised sidecar — the
        // network-facing process that parses every origin's TLS — could stream
        // newline-free bytes and OOM the core. An over-cap record is a
        // protocol fault: stop ingesting (the sidecar dies with its worker).
        match read_capped_record(&mut reader, MAX_DECISION_LINE_BYTES) {
            Ok(Record::Line(buf)) => {
                let line = String::from_utf8_lossy(&buf);
                match decision_to_audit(&line) {
                    Ok(mut row) => {
                        // Attribution is the core's to assert, not the sidecar's
                        // to claim (audit 2026-09-02, egress F2): a compromised
                        // proxy could otherwise file its rows under another tool.
                        row.payload["worker"] = serde_json::Value::String(worker.to_string());
                        on_row(row);
                    }
                    Err(reason) => {
                        unrecorded += 1;
                        if unrecorded == 1 {
                            tracing::warn!(
                                %worker,
                                %reason,
                                "a line of the egress sidecar's decision stream produced no \
                                 audit row (the first; the total follows when the stream ends)"
                            );
                        }
                    }
                }
            }
            Ok(Record::TooLarge) => break IngestStop::OverCap,
            Ok(Record::Eof) => break IngestStop::Eof,
            Err(e) => break IngestStop::ReadFailed(e.to_string()),
        }
    };
    let end = IngestEnd { why, unrecorded };
    end.log(worker);
    end
}

impl IngestEnd {
    /// One line for an end that lost something or was not the sidecar's own.
    /// A clean EOF with every line recorded says nothing: that is every worker's
    /// teardown.
    fn log(&self, worker: &str) {
        let unrecorded = self.unrecorded;
        match &self.why {
            IngestStop::Eof if unrecorded == 0 => {}
            IngestStop::Eof => tracing::warn!(
                %worker,
                unrecorded,
                "the egress sidecar's decision stream ended; some of its lines produced no audit row"
            ),
            IngestStop::OverCap => tracing::error!(
                %worker,
                unrecorded,
                cap = MAX_DECISION_LINE_BYTES,
                "egress sidecar emitted an over-cap decision line; stopping decision ingest \
                 (the sidecar stops serving at its next decision)"
            ),
            IngestStop::ReadFailed(error) => tracing::error!(
                %worker,
                unrecorded,
                %error,
                "reading the egress sidecar's decision stream failed; stopping decision ingest \
                 (the sidecar stops serving at its next decision)"
            ),
        }
    }
}

/// Cap on one decision line from the sidecar. A real record is a few hundred
/// bytes (host, port, ip, reason, a hash); 64 KiB leaves room for a long
/// reason string and nothing else.
pub const MAX_DECISION_LINE_BYTES: usize = 64 * 1024;

/// Parse one decision line into an audit row. `Err` for a line that is no valid
/// decision ([`Unrecorded`]): the caller counts and logs it, and never trusts it
/// to widen anything.
pub fn decision_to_audit(line: &str) -> Result<EgressAuditRow, Unrecorded> {
    let d: DecisionLine =
        serde_json::from_str(line.trim()).map_err(|_| Unrecorded::NotADecision)?;
    // The words are `egress-proxy::report::Verdict`'s, in snake_case.
    let action = match d.verdict.as_str() {
        "allowed" => "egress.allowed",
        "blocked_allowlist" => "egress.blocked.allowlist",
        "blocked_ssrf" => "egress.blocked.ssrf",
        "blocked_credential_leak" => "egress.blocked.credential_leak",
        "blocked_tls_pin" => "egress.blocked.tls_pin",
        "blocked_scan_unavailable" => "egress.blocked.scan_unavailable",
        _ => return Err(Unrecorded::UnknownVerdict),
    };
    Ok(EgressAuditRow {
        actor: ACTOR,
        action: action.to_string(),
        payload: serde_json::json!({
            "worker": d.worker,
            "host": d.host,
            "port": d.port,
            "resolved_ip": d.resolved_ip,
            "reason": d.reason,
            "tls_intercepted": d.tls_intercepted,
            "leaked_sha256": d.leak.as_ref().map(|l| l.sha256.clone()),
            "leak_offset": d.leak.as_ref().map(|l| l.offset),
            "leak_direction": d.leak.as_ref().map(|l| l.direction.clone()),
        }),
    })
}

/// What the daemon log says of a decision that could not be written to
/// `audit_log`. The row is lost, so this line is all that is left of it, and it
/// carries the whole row (issue 1134: it used to name the action alone, and the
/// host, the secret's hash and the offset of a credential leak were gone).
///
/// Nothing in a row is plaintext: a leak is named by the one-way hash of the
/// secret's value, as it would have been in the table.
pub fn lost_decision_message(action: &str, payload: &serde_json::Value, error: &str) -> String {
    format!(
        "egress decision audit insert failed ({error}); the row is lost and is repeated here: \
         {action} {payload}"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowed_maps_to_action() {
        let line = r#"{"worker":"web-fetch","host":"a.example.com","port":443,"resolved_ip":"203.0.113.5","verdict":"allowed","reason":"ok"}"#;
        let row = decision_to_audit(line).unwrap();
        assert_eq!(row.actor, "egress_proxy");
        assert_eq!(row.action, "egress.allowed");
        assert_eq!(row.payload["host"], "a.example.com");
        assert_eq!(row.payload["resolved_ip"], "203.0.113.5");
    }

    #[test]
    fn allowed_row_carries_tls_intercepted_flag() {
        let line = r#"{"worker":"web-fetch","host":"a.com","port":443,"resolved_ip":"1.2.3.4","verdict":"allowed","reason":"ok","tls_intercepted":true}"#;
        let row = decision_to_audit(line).unwrap();
        assert_eq!(row.payload["tls_intercepted"], true);
    }

    #[test]
    fn missing_tls_intercepted_defaults_false() {
        // Slice #1/#2 lines (no field) must still parse, defaulting to false.
        let line = r#"{"worker":"w","host":"h","port":443,"resolved_ip":null,"verdict":"allowed","reason":"ok"}"#;
        let row = decision_to_audit(line).unwrap();
        assert_eq!(row.payload["tls_intercepted"], false);
    }

    #[test]
    fn blocked_verdicts_map() {
        let mk = |v: &str| format!(r#"{{"worker":"w","host":"h","port":443,"resolved_ip":null,"verdict":"{v}","reason":"r"}}"#);
        assert_eq!(decision_to_audit(&mk("blocked_allowlist")).unwrap().action, "egress.blocked.allowlist");
        assert_eq!(decision_to_audit(&mk("blocked_ssrf")).unwrap().action, "egress.blocked.ssrf");
    }

    #[test]
    fn a_line_that_is_no_decision_says_which_way() {
        assert_eq!(decision_to_audit("not json"), Err(Unrecorded::NotADecision));
        // A verdict, and none of a decision's other fields.
        assert_eq!(decision_to_audit(r#"{"verdict":"wat"}"#), Err(Unrecorded::NotADecision));
        let line = r#"{"worker":"w","host":"h","port":443,"resolved_ip":null,"verdict":"wat","reason":"r"}"#;
        assert_eq!(decision_to_audit(line), Err(Unrecorded::UnknownVerdict));
    }

    #[test]
    fn scan_unavailable_maps_to_its_own_action() {
        // Issue 1133. Unmapped, the proxy's block would leave no row at all.
        let line = r#"{"worker":"web-fetch","host":"a.com","port":443,"resolved_ip":"1.2.3.4","verdict":"blocked_scan_unavailable","reason":"leak scan unavailable: the fingerprint file has version 2, this build reads version 1","tls_intercepted":true}"#;
        let row = decision_to_audit(line).unwrap();
        assert_eq!(row.action, "egress.blocked.scan_unavailable");
        assert_eq!(row.payload["host"], "a.com");
        assert_eq!(row.payload["tls_intercepted"], true);
        assert!(row.payload["reason"].as_str().unwrap().starts_with("leak scan unavailable: "));
        assert!(row.payload["leaked_sha256"].is_null());
    }

    /// One decision line with `verdict`.
    fn line(verdict: &str) -> String {
        format!(
            "{{\"worker\":\"w\",\"host\":\"h\",\"port\":443,\"resolved_ip\":null,\"verdict\":\"{verdict}\",\"reason\":\"r\"}}\n"
        )
    }

    #[test]
    fn a_clean_stream_ends_at_eof_with_nothing_unrecorded() {
        let input = format!("{}{}", line("allowed"), line("blocked_ssrf"));
        let end = ingest_decisions_into(input.as_bytes(), "w", |_| {});
        assert_eq!(end, IngestEnd { why: IngestStop::Eof, unrecorded: 0 });
    }

    #[test]
    fn skipped_lines_are_counted() {
        let input = format!("not json\n{}{}\n", line("wat"), line("allowed"));
        let mut rows = 0;
        let end = ingest_decisions_into(input.as_bytes(), "w", |_| rows += 1);
        assert_eq!(rows, 1);
        // The noise, the unknown verdict, and the empty last line.
        assert_eq!(end, IngestEnd { why: IngestStop::Eof, unrecorded: 3 });
    }

    #[test]
    fn an_over_cap_line_ends_the_ingest_and_says_so() {
        let mut input = line("allowed").into_bytes();
        input.extend(vec![b'x'; MAX_DECISION_LINE_BYTES + 1]);
        input.extend(line("allowed").into_bytes());
        let mut rows = 0;
        let end = ingest_decisions_into(&input[..], "w", |_| rows += 1);
        assert_eq!(rows, 1, "nothing after the fault is read");
        assert_eq!(end, IngestEnd { why: IngestStop::OverCap, unrecorded: 0 });
    }

    /// Yields `first`, then fails every read.
    struct FailsAfter(std::io::Cursor<Vec<u8>>);
    impl std::io::Read for FailsAfter {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            match self.0.read(buf)? {
                0 => Err(std::io::Error::other("the pipe broke")),
                n => Ok(n),
            }
        }
    }

    #[test]
    fn a_failed_read_ends_the_ingest_and_says_why() {
        // It used to end the ingest exactly as an EOF does, without a word.
        let reader = std::io::BufReader::new(FailsAfter(std::io::Cursor::new(
            line("allowed").into_bytes(),
        )));
        let mut rows = 0;
        let end = ingest_decisions_into(reader, "w", |_| rows += 1);
        assert_eq!(rows, 1, "what was read before the failure is recorded");
        assert_eq!(
            end,
            IngestEnd { why: IngestStop::ReadFailed("the pipe broke".into()), unrecorded: 0 }
        );
    }

    #[test]
    fn a_lost_row_is_repeated_whole_in_the_log_line() {
        let line = r#"{"worker":"sw","host":"evil.com","port":443,"resolved_ip":"203.0.113.9","verdict":"blocked_credential_leak","reason":"credential leak in request","tls_intercepted":true,"leak":{"sha256":"abab","offset":42,"direction":"request"}}"#;
        let row = decision_to_audit(line).unwrap();
        let msg = lost_decision_message(&row.action, &row.payload, "pool timed out");
        for part in [
            "pool timed out",
            "egress.blocked.credential_leak",
            r#""host":"evil.com""#,
            r#""port":443"#,
            r#""leaked_sha256":"abab""#,
            r#""leak_offset":42"#,
            r#""leak_direction":"request""#,
        ] {
            assert!(msg.contains(part), "{part} is missing from: {msg}");
        }
    }

    #[test]
    fn ingest_maps_each_line_to_an_audit_row() {
        let input: &[u8] = b"{\"worker\":\"web-fetch\",\"host\":\"a.com\",\"port\":443,\"resolved_ip\":\"1.2.3.4\",\"verdict\":\"allowed\",\"reason\":\"ok\"}\n\
                             {\"worker\":\"web-fetch\",\"host\":\"b.com\",\"port\":443,\"resolved_ip\":null,\"verdict\":\"blocked_allowlist\",\"reason\":\"x\"}\n";
        let mut rows = Vec::new();
        ingest_decisions_into(input, "test-worker", |row| rows.push(row));
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].action, "egress.allowed");
        assert_eq!(rows[1].action, "egress.blocked.allowlist");
    }

    #[test]
    fn ingest_skips_garbage_and_unknown_verdict_lines() {
        // A compromised proxy emitting noise produces no rows for the noise —
        // it can never widen anything, only fail to record.
        let input: &[u8] = b"not json\n\
                             {\"verdict\":\"wat\"}\n\
                             {\"worker\":\"w\",\"host\":\"h\",\"port\":443,\"resolved_ip\":null,\"verdict\":\"blocked_ssrf\",\"reason\":\"r\"}\n";
        let mut rows = Vec::new();
        ingest_decisions_into(input, "test-worker", |row| rows.push(row));
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].action, "egress.blocked.ssrf");
    }

    #[test]
    fn credential_leak_maps_to_action_with_redacted_fields() {
        let line = r#"{"worker":"sw","host":"evil.com","port":443,"resolved_ip":"203.0.113.9","verdict":"blocked_credential_leak","reason":"credential leak in request","tls_intercepted":true,"leak":{"sha256":"abab","offset":42,"direction":"request"}}"#;
        let row = decision_to_audit(line).unwrap();
        assert_eq!(row.action, "egress.blocked.credential_leak");
        assert_eq!(row.payload["leaked_sha256"], "abab");
        assert_eq!(row.payload["leak_offset"], 42);
        assert_eq!(row.payload["leak_direction"], "request");
        // Never any plaintext-bearing field.
        assert!(row.payload.get("plaintext").is_none());
    }

    #[test]
    fn credential_leak_without_leak_object_still_maps() {
        // Defensive: a leak verdict line missing the nested object maps with nulls,
        // never panics.
        let line = r#"{"worker":"sw","host":"h","port":443,"resolved_ip":null,"verdict":"blocked_credential_leak","reason":"r"}"#;
        let row = decision_to_audit(line).unwrap();
        assert_eq!(row.action, "egress.blocked.credential_leak");
        assert!(row.payload["leaked_sha256"].is_null());
    }

    #[test]
    fn blocked_tls_pin_maps_to_action() {
        let line = r#"{"worker":"frontier","host":"api.anthropic.com","port":443,"resolved_ip":"203.0.113.7","verdict":"blocked_tls_pin","reason":"pin_mismatch","tls_intercepted":true}"#;
        let row = decision_to_audit(line).unwrap();
        assert_eq!(row.action, "egress.blocked.tls_pin");
        assert_eq!(row.payload["reason"], "pin_mismatch");
        assert_eq!(row.payload["tls_intercepted"], true);
    }
}
