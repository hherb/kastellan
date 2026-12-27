//! The per-tool records of the `registry.loaded` audit row, and the row's
//! payload.
//!
//! Re-exported from `registry_build`, so `kastellan_core::registry_build::…`
//! paths are the same as before the split.
//!
//! # What the row is for, and what must not happen to it
//!
//! The daemon writes one `registry.loaded` row at every start. An auditor
//! reads in it what the daemon let each tool do. Programs read the **names** of
//! the registered tools out of it: `kastellan-cli memory l3 approve` and
//! `memory l3 pin` from the newest row (no names, no approval:
//! `memory::l3_approval::extract_tool_names`, fail-closed), and kbench from the
//! audit files.
//!
//! The audit layer replaces any payload over 4096 bytes by a fingerprint
//! (`kastellan_db::audit::truncate_payload`), names and all. So what is added
//! to this row must not cost it its names: the network records of issue 1124's
//! item 7 are left out again, step by step and with a flag, when the row would
//! not fit with them ([`build_registry_loaded_payload`]).
//!
//! # Who enforces the entries
//!
//! The recorded list is the tool's `Net::Allowlist`. The sandbox does not read
//! its entries: the egress proxy enforces them, and only a force-routed worker
//! has one. With force-routing off a worker shares the host's network and only
//! its own check holds it to the list; the `egress.force_routing_disabled` row
//! of the same start says when that is so.

use kastellan_sandbox::Net;

/// One per-tool record carried in the `registry.loaded` audit-row payload.
#[derive(serde::Serialize)]
pub struct LoadedToolRecord {
    pub name: String,
    pub binary: String,
    pub allowlist_len: usize,
    /// SHA-256 of the canonical-form allowlist: `argv0_1 || '\n' || …`
    /// (lexicographically sorted, trailing newline after the last entry;
    /// empty list → SHA-256 of the empty string).
    pub allowlist_sha256: String,
    /// The hosts this tool is allowed to dial. `None`, and then absent from the
    /// row, for a tool that has no net allowlist: the record of such a tool is
    /// the four keys above, as it always was. Also absent when even the counts
    /// would not fit; the row then says `"net_lists_dropped": true`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub net: Option<NetGrant>,
}

/// A registered tool's net allowlist (issue 1124, item 7). Who enforces it is
/// in the module comment.
///
/// `allowlist_len` and `allowlist_sha256` describe the `tool_allowlists`
/// rows. They never said what the daemon's **environment** added to them: a
/// declared local endpoint (`KASTELLAN_WEB_LOCAL_ENDPOINTS`), a search or
/// embed endpoint. Those reach the tool's net allowlist without any row, so
/// the audit log did not say what the registry had allowed. This is that list
/// itself, whoever granted each entry.
#[derive(serde::Serialize, Debug, Clone, PartialEq, Eq)]
pub struct NetGrant {
    /// How many entries the list holds.
    pub len: usize,
    /// SHA-256 of the entries in the canonical form of [`sha256_argv0_list`]
    /// (sorted, a newline after each). Always present, so that a row whose
    /// lists were left out can still be held against a list an auditor
    /// rebuilds.
    pub sha256: String,
    /// The entries (`host:port`), in the order of the tool's policy.
    /// `None`, and then absent from the row, when the row would not have fit
    /// under the audit cap with the lists in it (the row then says
    /// `"net_lists_dropped": true`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub entries: Option<Vec<String>>,
    /// The entries that are declared local endpoints: the ones the tool may
    /// reach over plain `http`, with no certificate to pin. Empty, and then
    /// absent, for a tool with none, and left out with `entries`.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub local_endpoints: Vec<String>,
}

impl NetGrant {
    /// The record of `net`, or `None` for a policy without an entry to record:
    /// `Net::Deny`, or an empty allowlist, which is how a tool that reaches the
    /// world only through a broker is spawned. (`Net::ProxyEgress` is the
    /// egress proxy's own policy, open outbound; no tool has it.)
    /// `local_endpoints` are the tool's declared local endpoints, from its own
    /// policy env. Pure.
    pub fn of(net: &Net, local_endpoints: &[String]) -> Option<Self> {
        let Net::Allowlist(entries) = net else { return None };
        if entries.is_empty() {
            return None;
        }
        Some(Self {
            len: entries.len(),
            sha256: sha256_argv0_list(entries),
            entries: Some(entries.clone()),
            local_endpoints: local_endpoints.to_vec(),
        })
    }

    /// The same record without its two lists: the count and the hash, which
    /// have a fixed size.
    fn without_lists(&self) -> Self {
        Self {
            len: self.len,
            sha256: self.sha256.clone(),
            entries: None,
            local_endpoints: Vec::new(),
        }
    }
}

impl LoadedToolRecord {
    /// The same record with `net` in place of its own network record.
    fn with_net(&self, net: Option<NetGrant>) -> Self {
        Self {
            name: self.name.clone(),
            binary: self.binary.clone(),
            allowlist_len: self.allowlist_len,
            allowlist_sha256: self.allowlist_sha256.clone(),
            net,
        }
    }
}

/// SHA-256 of the canonical-form (sorted, newline-joined) argv0 allowlist.
/// A trailing newline follows each entry including the last; an empty list
/// hashes the empty string (zero bytes fed to the hasher).
pub fn sha256_argv0_list(argv0s: &[String]) -> String {
    use sha2::{Digest, Sha256};
    let mut sorted: Vec<&String> = argv0s.iter().collect();
    sorted.sort();
    let mut hasher = Sha256::new();
    for argv0 in sorted {
        hasher.update(argv0.as_bytes());
        hasher.update(b"\n");
    }
    hex_encode(&hasher.finalize())
}

fn hex_encode(bytes: &[u8]) -> String {
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        use std::fmt::Write as _;
        let _ = write!(s, "{:02x}", b);
    }
    s
}

/// The key that says the row left its network lists out to stay under the
/// audit cap. Present only then, and then `true`.
pub const NET_LISTS_DROPPED_KEY: &str = "net_lists_dropped";

/// Pure payload builder for the `registry.loaded` audit row. The daemon
/// calls this then `kastellan_db::audit::insert`; the CLI never does.
///
/// `{"tools": [...]}`, each tool with its network lists, if the audit layer
/// would store that whole. If it would not (see the module comment for what
/// is lost then), the lists are left out of every tool and the payload says
/// so under [`NET_LISTS_DROPPED_KEY`]; each tool keeps its count and its hash.
/// If that does not fit either, the whole network record is left out of every
/// tool, under the same flag. Each step is all or nothing: a row that named the
/// entries of some tools and not of others would read as if the others had
/// none.
///
/// "Would store whole" is asked of the audit layer itself
/// ([`kastellan_db::audit::truncate_payload`]), not of a copy of its limit.
///
/// A payload that is over the cap even then is returned all the same: the tool
/// names and binary paths alone (and the flag's few bytes) are too long, and
/// that is not this function's to hide.
pub fn build_registry_loaded_payload(tools: &[LoadedToolRecord]) -> serde_json::Value {
    let full = serde_json::json!({ "tools": tools });
    if stored_whole(&full) {
        return full;
    }
    let flagged = |net: fn(&NetGrant) -> Option<NetGrant>| {
        let tools: Vec<LoadedToolRecord> =
            tools.iter().map(|t| t.with_net(t.net.as_ref().and_then(net))).collect();
        serde_json::json!({ "tools": tools, NET_LISTS_DROPPED_KEY: true })
    };
    let counts_only = flagged(|net| Some(net.without_lists()));
    if stored_whole(&counts_only) {
        return counts_only;
    }
    flagged(|_net| None)
}

/// True iff the audit layer would store `payload` as it is, and not replace it
/// by a fingerprint.
fn stored_whole(payload: &serde_json::Value) -> bool {
    use kastellan_db::audit::{is_truncation_envelope, truncate_payload};
    !is_truncation_envelope(&truncate_payload(payload.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use kastellan_db::audit::PAYLOAD_MAX_BYTES;

    /// A tool whose allowlist holds `hosts` entries of about 30 bytes each,
    /// two of them declared local endpoints.
    fn tool(name: &str, hosts: usize) -> LoadedToolRecord {
        let entries: Vec<String> =
            (0..hosts).map(|i| format!("host-number-{i:04}.example.org:443")).collect();
        let local = vec!["127.0.0.1:18711".to_string(), "[::1]:18712".to_string()];
        LoadedToolRecord {
            name: name.to_string(),
            binary: format!("/home/agent/.local/lib/kastellan/kastellan-worker-{name}"),
            allowlist_len: hosts,
            allowlist_sha256: sha256_argv0_list(&entries),
            net: NetGrant::of(&Net::Allowlist(entries), &local),
        }
    }

    fn size(payload: &serde_json::Value) -> usize {
        serde_json::to_vec(payload).expect("a JSON value serialises").len()
    }

    #[test]
    fn a_row_that_fits_keeps_its_lists_and_says_nothing_was_dropped() {
        let payload = build_registry_loaded_payload(&[tool("web-fetch", 3)]);

        assert!(size(&payload) <= PAYLOAD_MAX_BYTES);
        assert_eq!(payload["tools"][0]["net"]["entries"].as_array().map(Vec::len), Some(3));
        assert_eq!(payload["tools"][0]["net"]["local_endpoints"].as_array().map(Vec::len), Some(2));
        assert!(payload.get(NET_LISTS_DROPPED_KEY).is_none(), "{payload}");
    }

    #[test]
    fn a_row_the_lists_would_push_over_the_cap_drops_them_and_keeps_every_name() {
        // 200 entries of 30 bytes: 6 KB of lists in one tool, beside a second
        // tool that would have fit by itself.
        let tools = [tool("web-fetch", 200), tool("web-research", 2)];
        let payload = build_registry_loaded_payload(&tools);

        // The audit layer stores it whole: the names survive.
        assert!(size(&payload) <= PAYLOAD_MAX_BYTES, "{} bytes", size(&payload));
        assert!(stored_whole(&payload));
        let names = crate::memory::l3_approval::extract_tool_names(&payload);
        assert_eq!(
            names.into_iter().collect::<Vec<_>>(),
            ["web-fetch", "web-research"],
            "the approval gate still reads both names"
        );

        // It says what it left out, of every tool, and keeps count and hash.
        assert_eq!(payload[NET_LISTS_DROPPED_KEY], true);
        for (i, t) in tools.iter().enumerate() {
            let net = &payload["tools"][i]["net"];
            assert!(net.get("entries").is_none(), "tool {i}: {net}");
            assert!(net.get("local_endpoints").is_none(), "tool {i}: {net}");
            let before = t.net.as_ref().expect("built with a net");
            assert_eq!(net["len"], before.len);
            assert_eq!(net["sha256"], before.sha256.as_str());
        }
    }

    #[test]
    fn the_lists_are_dropped_exactly_when_the_row_would_be_fingerprinted() {
        // Walk the size up one entry at a time across the cap: the flag
        // appears at the first size the audit layer would not store, and not
        // one entry sooner.
        let mut flipped_at = None;
        for hosts in 1..200 {
            let tools = [tool("web-fetch", hosts)];
            let full = serde_json::json!({ "tools": tools });
            let payload = build_registry_loaded_payload(&tools);
            let dropped = payload.get(NET_LISTS_DROPPED_KEY).is_some();
            assert_eq!(dropped, size(&full) > PAYLOAD_MAX_BYTES, "{hosts} entries");
            if dropped && flipped_at.is_none() {
                flipped_at = Some(hosts);
            }
        }
        assert!(flipped_at.is_some_and(|n| n > 50), "the cap was crossed in range: {flipped_at:?}");
    }

    #[test]
    fn a_row_that_fitted_before_the_net_records_keeps_its_names() {
        // Grow the binary paths until even the names and paths alone are over
        // the cap. As long as those fit (with the flag), what this payload
        // adds must not cost the row its names, the counts and hashes included.
        let mut left_out_whole = false;
        for pad in 0..PAYLOAD_MAX_BYTES {
            let mut tools = [tool("web-fetch", 2), tool("web-research", 2), tool("mail", 2)];
            for t in &mut tools {
                t.binary = format!("/{}", "p".repeat(pad));
            }
            let mut bare = serde_json::json!({ "tools": tools, NET_LISTS_DROPPED_KEY: true });
            for t in bare["tools"].as_array_mut().expect("an array") {
                t.as_object_mut().expect("an object").remove("net");
            }
            if size(&bare) > PAYLOAD_MAX_BYTES {
                break;
            }
            let payload = build_registry_loaded_payload(&tools);
            assert!(stored_whole(&payload), "{pad}: {} bytes", size(&payload));
            assert_eq!(crate::memory::l3_approval::extract_tool_names(&payload).len(), 3);
            if payload["tools"][0].get("net").is_none() {
                assert_eq!(payload[NET_LISTS_DROPPED_KEY], true, "and it says so");
                left_out_whole = true;
            }
        }
        assert!(left_out_whole, "the walk reached the size where the counts do not fit");
    }

    #[test]
    fn a_policy_that_dials_nothing_has_no_record() {
        assert_eq!(NetGrant::of(&Net::Deny, &[]), None);
        assert_eq!(NetGrant::of(&Net::Allowlist(Vec::new()), &[]), None);
        // A local endpoint with no allowlist entry cannot be: it is an entry.
        let one = NetGrant::of(&Net::Allowlist(vec!["127.0.0.1:18711".into()]), &[])
            .expect("one entry is a record");
        assert_eq!(one.len, 1);
    }
}
