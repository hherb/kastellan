//! Tests for the resolve-time endpoint guard.
//!
//! Lifted out of `endpoint_guard.rs` unchanged (only the module wrapper and
//! its indentation went), in a movement-only commit.

use super::*;

#[test]
fn a_dead_row_is_withheld_from_the_advertisement_but_live_rows_survive() {
    // The planner must not be told `localhost` is reachable when the screen
    // has just computed that it is not — that invents the failure #533 fixes.
    let rows = vec!["example.org".to_string(), "localhost".to_string()];
    let (live, withheld) = partition_dead_rows(&rows, &net(&["example.org:443", "localhost:443"]), &net(&["localhost:443"]));
    assert_eq!(live, vec!["example.org".to_string()], "live row survives");
    assert_eq!(withheld, vec!["localhost".to_string()], "dead row withheld");
}

#[test]
fn withholding_every_row_degrades_to_withholding_nothing() {
    // A `Warn` is by definition a PROPER subset, so an all-dead match means
    // the net entries and the rows do not correspond (e.g. entries built
    // from endpoint env vars). Withholding all of them would flip the
    // advertisement to "nothing is permitted" — a stronger claim than the
    // screen supports, and probably false.
    let rows = vec!["example.org".to_string()];
    let (live, withheld) = partition_dead_rows(&rows, &net(&["example.org:443"]), &net(&["example.org:443"]));
    assert_eq!(live, rows, "all-withheld degrades to withholding nothing");
    assert!(withheld.is_empty(), "and reports nothing withheld: {withheld:?}");
}

#[test]
fn an_empty_screen_withholds_nothing() {
    let rows = vec!["example.org".to_string()];
    let (live, withheld) = partition_dead_rows(&rows, &net(&["example.org:443"]), &[]);
    assert_eq!(live, rows);
    assert!(withheld.is_empty());
}

#[test]
fn ip_literals_are_not_flagged_even_when_loopback_or_private() {
    // The egress proxy's operator-allowlisted-literal carve-out
    // (`egress-proxy::proxy::decide`) dials an allowlisted literal IP with
    // the SSRF range check skipped — so at the PROXY layer a literal
    // endpoint is dialable when force-routed and must never be flagged as
    // statically dead. (Worker-side rules are separate and still apply:
    // plain `http` is loopback-only and the host must be allowlisted, so
    // e.g. the http+private rows below would be SchemeDenied by the worker
    // itself — not the proxy — which is out of this predicate's scope.)
    for ep in [
        "http://127.0.0.1:8888/search",
        "https://127.1.2.3/",
        "http://[::1]:8888/search",
        "http://10.0.0.5:8080/",
        "http://172.16.5.5/",
        "http://192.168.1.1:11434/v1/embeddings",
        "http://169.254.1.1/",
        "http://100.64.0.1/", // CGNAT
        "http://[fd12:3456::1]/", // ULA
    ] {
        assert!(!endpoint_is_localhost_name(ep), "{ep} must not be flagged (carve-out)");
    }
}

#[test]
fn localhost_names_are_flagged() {
    // RFC 6761 names take the proxy's HOSTNAME path: resolve → loopback →
    // range-denied → BlockedSsrf. The one statically-knowable dead class.
    assert!(endpoint_is_localhost_name("http://localhost:8888/search"));
    assert!(endpoint_is_localhost_name("http://LOCALHOST/"));
    assert!(endpoint_is_localhost_name("https://searx.localhost/search"));
    assert!(endpoint_is_localhost_name("http://localhost./")); // FQDN trailing dot
}

#[test]
fn public_hosts_and_ips_are_not_flagged() {
    assert!(!endpoint_is_localhost_name("https://searx.example.org/search"));
    assert!(!endpoint_is_localhost_name("https://searx.example.org:8888/search"));
    assert!(!endpoint_is_localhost_name("http://203.0.113.5:8888/"));
    assert!(!endpoint_is_localhost_name("http://[2606:4700:4700::1111]/"));
}

#[test]
fn rebinding_lookalike_domain_is_not_flagged() {
    // A hostname merely *containing* "localhost" is still an ordinary
    // domain — what it resolves to is the connect-time proxy's job.
    assert!(!endpoint_is_localhost_name("http://127.0.0.1.attacker.example/"));
    assert!(!endpoint_is_localhost_name("http://localhost.attacker.example/"));
}

#[test]
fn unset_unparseable_or_hostless_endpoints_are_not_flagged() {
    assert!(!endpoint_is_localhost_name(""));
    assert!(!endpoint_is_localhost_name("not a url")); // Url::parse Err
    // Url::parse Err too: a scheme cannot start with a digit.
    assert!(!endpoint_is_localhost_name("127.0.0.1:8888/search"));
    // The realistic scheme-less typo: this PARSES (scheme `localhost`,
    // host None) and takes the `_ => false` arm — the worker's own
    // validate_endpoint rejects it at startup ("endpoint has no host"),
    // which is the diagnostic the operator should get.
    assert!(!endpoint_is_localhost_name("localhost:8888/search"));
}

#[test]
fn allowlist_hosts_classify_like_endpoint_hosts() {
    assert!(host_is_localhost_name("localhost"));
    assert!(host_is_localhost_name("LOCALHOST"));
    assert!(host_is_localhost_name("foo.localhost"));
    assert!(host_is_localhost_name(".localhost")); // wildcard entry form
    assert!(host_is_localhost_name("localhost.")); // FQDN trailing dot
    assert!(!host_is_localhost_name("docs.example.org"));
    assert!(!host_is_localhost_name(".example.org"));
    assert!(!host_is_localhost_name("127.0.0.1")); // literal: carve-out
    assert!(!host_is_localhost_name("localhost.attacker.example"));
}

#[test]
fn microvm_always_force_routes_regardless_of_flag() {
    let unset = |_k: &str| None;
    assert!(egress_will_force_route(true, &unset));
    let off = |_k: &str| Some("0".to_string());
    assert!(egress_will_force_route(true, &off));
}

#[test]
fn host_mode_follows_the_force_routing_flag_truthiness() {
    // Mirrors force_route::env_flag_enabled: 1|true|yes|on, trimmed,
    // case-insensitive.
    for v in ["1", "true", "yes", "on", " TRUE "] {
        let on =
            move |k: &str| (k == "KASTELLAN_EGRESS_FORCE_ROUTING").then(|| v.to_string());
        assert!(egress_will_force_route(false, &on), "{v:?} should enable");
    }
    for v in ["0", "false", "off", "", "banana"] {
        let off =
            move |k: &str| (k == "KASTELLAN_EGRESS_FORCE_ROUTING").then(|| v.to_string());
        assert!(!egress_will_force_route(false, &off), "{v:?} must not enable");
    }
    let unset = |_k: &str| None;
    assert!(!egress_will_force_route(false, &unset));
}

#[test]
fn misconfig_builder_composes_env_endpoint_and_remedy() {
    let d = forced_localhost_misconfig(
        "KASTELLAN_TEST_ENDPOINT",
        "http://localhost:8888/search",
        true,
        "Do the remedy thing.",
    )
    .expect("forced + localhost name must produce a detail");
    assert!(d.contains("KASTELLAN_TEST_ENDPOINT"), "detail: {d}");
    assert!(d.contains("http://localhost:8888/search"), "detail: {d}");
    assert!(d.contains("Do the remedy thing."), "detail: {d}");
    // Not force-routed, or not a localhost name: no message.
    assert!(forced_localhost_misconfig(
        "E",
        "http://localhost:8888/search",
        false,
        "r"
    )
    .is_none());
    assert!(
        forced_localhost_misconfig("E", "http://127.0.0.1:8888/search", true, "r").is_none()
    );
}

#[test]
fn host_is_malformed_flags_nonbracketed_embedded_colon() {
    // The residual-#3 double-port shape: a `localhost:8888` DB row maps to
    // `localhost:8888:443`, and host_of_entry strips only the trailing
    // :443 — leaving a host that still carries a colon.
    assert!(host_is_malformed("localhost:8888"));
    assert!(host_is_malformed("evil.example.org:1234"));
    // A legacy argv0-shaped row under a domain-kind tool: `web-fetch`
    // could hold `/example.org` before the entry-kind split, and 0021
    // backfills it kind='argv0' where it still satisfies the CHECK.
    assert!(host_is_malformed("/example.org"));
    assert!(host_is_malformed("/usr/bin/echo"));
    // Well-formed hosts and bracketed IPv6 are NOT malformed.
    assert!(!host_is_malformed("localhost"));
    assert!(!host_is_malformed("example.org"));
    assert!(!host_is_malformed(".example.org")); // wildcard entries survive
    assert!(!host_is_malformed("127.0.0.1"));
    assert!(!host_is_malformed("[::1]"));
    assert!(!host_is_malformed("[2606:4700:4700::1111]"));
}

#[test]
fn malformed_entries_are_screened_even_when_not_force_routed() {
    // A `localhost` NAME is dead only under force-routing, but a host with
    // an embedded port or a slash cannot be dialled in ANY mode — so the
    // malformed half of the screen is deliberately ungated.
    for entry in ["localhost:8888:443", "/example.org:443"] {
        let entries = vec![entry.to_string()];
        assert!(
            matches!(
                screen_net_allowlist("web-fetch", &entries, false),
                NetScreen::Refuse { .. }
            ),
            "{entry} must be refused even unforced"
        );
    }
    // A plain `localhost` entry stays Ok when unforced (unchanged).
    assert!(matches!(
        screen_net_allowlist("web-fetch", &["localhost:443".to_string()], false),
        NetScreen::Ok
    ));
}

#[test]
fn refuse_detail_names_only_the_cause_that_fired() {
    // Malformed-only must NOT be explained as an SSRF/force-routing problem.
    let malformed = vec!["localhost:8888:443".to_string()];
    match screen_net_allowlist("web-fetch", &malformed, true) {
        NetScreen::Refuse { detail } => {
            assert!(detail.contains("embedded port or path separator"), "{detail}");
            assert!(
                !detail.contains("SSRF"),
                "malformed-only refusal must not cite SSRF: {detail}"
            );
        }
        other => panic!("expected Refuse, got {other:?}"),
    }
    // localhost-only keeps the original SSRF explanation.
    let localhost = vec!["localhost:443".to_string()];
    match screen_net_allowlist("web-fetch", &localhost, true) {
        NetScreen::Refuse { detail } => {
            assert!(detail.contains("SSRF"), "{detail}");
            assert!(!detail.contains("path separator"), "{detail}");
        }
        other => panic!("expected Refuse, got {other:?}"),
    }
}

#[test]
fn screen_flags_double_port_entry_as_dead() {
    // A single all-dead malformed entry ⇒ Refuse.
    let entries = vec!["localhost:8888:443".to_string()];
    assert!(matches!(
        screen_net_allowlist("web-fetch", &entries, true),
        NetScreen::Refuse { .. }
    ));
    // A live host alongside a malformed one ⇒ Warn naming the dead entry.
    let mixed = vec![
        "docs.example.org:443".to_string(),
        "localhost:8888:443".to_string(),
    ];
    match screen_net_allowlist("web-fetch", &mixed, true) {
        NetScreen::Warn { dead } => {
            assert_eq!(dead, vec!["localhost:8888:443".to_string()])
        }
        other => panic!("expected Warn, got {other:?}"),
    }
    // A legitimate bracketed-IPv6 entry is never flagged.
    let ipv6 = vec!["[::1]:443".to_string()];
    assert!(matches!(
        screen_net_allowlist("web-fetch", &ipv6, true),
        NetScreen::Ok
    ));
    // A wildcard entry survives the mapping and is never flagged.
    let wildcard = vec![".example.org:443".to_string()];
    assert!(matches!(
        screen_net_allowlist("web-fetch", &wildcard, true),
        NetScreen::Ok
    ));
    // Unforced is NOT a reprieve for a malformed entry — see
    // `malformed_entries_are_screened_even_when_not_force_routed`.
    assert!(matches!(
        screen_net_allowlist("web-fetch", &entries, false),
        NetScreen::Refuse { .. }
    ));
}

#[test]
fn host_of_entry_strips_only_a_trailing_digit_port() {
    assert_eq!(host_of_entry("localhost:443"), "localhost");
    assert_eq!(host_of_entry("localhost"), "localhost"); // bare DB row (browser-driver)
    assert_eq!(host_of_entry("example.org:8080"), "example.org");
    assert_eq!(host_of_entry("[::1]:443"), "[::1]"); // bracketed v6 stays whole
    assert_eq!(host_of_entry("[::1]"), "[::1]");
    // Defensive: a non-digit "port" is not a port — return the entry as-is
    // (it then classifies false, which is the safe no-flag direction).
    assert_eq!(host_of_entry("example.org:https"), "example.org:https");
}

#[test]
fn screen_is_ok_when_not_forced_or_list_is_empty() {
    let dead_only = vec!["localhost:443".to_string()];
    assert!(matches!(screen_net_allowlist("t", &dead_only, false), NetScreen::Ok));
    // Empty allowlist = the broker/zero-egress posture: deliberately exempt.
    assert!(matches!(screen_net_allowlist("t", &[], true), NetScreen::Ok));
}

#[test]
fn screen_is_ok_when_no_entry_is_a_localhost_name() {
    let entries = vec![
        "searx.example.org:8888".to_string(),
        "docs.example.org".to_string(), // bare row form
        "127.0.0.1:8888".to_string(),   // literal: carve-out, never flagged
        "[::1]:443".to_string(),        // v6 literal: carve-out
    ];
    assert!(matches!(screen_net_allowlist("t", &entries, true), NetScreen::Ok));
}

#[test]
fn screen_warns_on_a_proper_subset_of_dead_entries() {
    let entries = vec![
        "docs.example.org:443".to_string(),
        "localhost:443".to_string(),
        "foo.localhost".to_string(),
    ];
    match screen_net_allowlist("t", &entries, true) {
        NetScreen::Warn { dead } => {
            assert_eq!(dead, vec!["localhost:443".to_string(), "foo.localhost".to_string()]);
        }
        other => panic!("expected Warn, got {other:?}"),
    }
}

#[test]
fn screen_refuses_when_every_entry_is_dead() {
    let entries = vec!["localhost:443".to_string(), "svc.localhost:8080".to_string()];
    match screen_net_allowlist("deadtool", &entries, true) {
        NetScreen::Refuse { detail } => {
            assert!(detail.contains("deadtool"), "detail: {detail}");
            assert!(detail.contains("localhost:443"), "detail: {detail}");
            assert!(detail.contains("svc.localhost:8080"), "detail: {detail}");
            assert!(detail.contains("literal"), "remedy missing: {detail}");
        }
        other => panic!("expected Refuse, got {other:?}"),
    }
}

#[test]
fn every_row_dead_beside_a_live_entry_withholds_every_row() {
    // A declared local endpoint (or a search endpoint from the environment)
    // keeps the screen at `Warn` while every row is dead; passing the rows
    // through would advertise a dead host. Nobody tells the function that the
    // other entry is live: it reads the net list (issue 1124, item 5).
    let rows = vec!["localhost".to_string()];
    for other in ["127.0.0.1:18711", "10.0.0.5:8888", "[::1]:18712"] {
        let (live, withheld) = partition_dead_rows(
            &rows,
            &net(&["localhost:443", other]),
            &net(&["localhost:443"]),
        );
        assert!(live.is_empty(), "{other}: {live:?}");
        assert_eq!(withheld, vec!["localhost".to_string()], "{other}");
    }
}

#[test]
fn an_empty_net_list_withholds_no_row() {
    // No entry at all is not "some entry is live": the rows and the net list
    // do not describe the same thing, so nothing is withheld.
    let rows = vec!["localhost".to_string()];
    let (live, withheld) = partition_dead_rows(&rows, &[], &net(&["localhost:443"]));
    assert_eq!(live, rows);
    assert!(withheld.is_empty(), "{withheld:?}");
}

/// Net entries from literals.
fn net(entries: &[&str]) -> Vec<String> {
    entries.iter().map(|e| e.to_string()).collect()
}
