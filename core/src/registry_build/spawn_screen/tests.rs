use super::*;

const CA_ON_V4: &str = r#"{"127.0.0.1":"/etc/kastellan/localmail-ca.pem"}"#;

/// A daemon env with force-routing on and this extra-CA value.
fn forced(extra_ca: &'static str) -> impl Fn(&str) -> Option<String> {
    move |k: &str| match k {
        "KASTELLAN_EGRESS_FORCE_ROUTING" => Some("1".to_string()),
        "KASTELLAN_EGRESS_UPSTREAM_EXTRA_CA" => Some(extra_ca.to_string()),
        _ => None,
    }
}

/// A daemon env as the screen reads it, by reference.
type Env<'a> = &'a dyn Fn(&str) -> Option<String>;

fn allowlist(entries: &[&str]) -> Net {
    Net::Allowlist(entries.iter().map(|e| e.to_string()).collect())
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|e| e.to_string()).collect()
}

#[test]
fn a_local_endpoint_on_the_anchors_address_is_refused_in_words() {
    let detail = extra_ca_refusal(
        "web-fetch",
        &allowlist(&["example.org:443", "127.0.0.1:18711"]),
        &strings(&["127.0.0.1:18711"]),
        &forced(CA_ON_V4),
    )
    .expect("the spawn's rule refuses a mixed allowlist");

    // The tool, both settings, the endpoint at fault and the way out.
    for needle in [
        "web-fetch",
        "KASTELLAN_EGRESS_UPSTREAM_EXTRA_CA",
        "KASTELLAN_WEB_LOCAL_ENDPOINTS",
        "127.0.0.1:18711",
        "[::1]",
        "example.org",
    ] {
        assert!(detail.contains(needle), "{needle:?} missing from: {detail}");
    }
}

#[test]
fn a_mix_without_a_local_endpoint_gets_the_general_remedy() {
    // The private origin is a row here, not a declared local endpoint, so
    // telling the operator to move a local endpoint would be wrong.
    let detail = extra_ca_refusal(
        "web-fetch",
        &allowlist(&["example.org:443", "127.0.0.1:443"]),
        &[],
        &forced(CA_ON_V4),
    )
    .expect("a mixed allowlist is refused");

    assert!(!detail.contains("KASTELLAN_WEB_LOCAL_ENDPOINTS"), "{detail}");
    assert!(detail.contains("take the other hosts out"), "{detail}");
}

#[test]
fn a_local_endpoint_on_another_address_is_not_named_as_the_cause() {
    // `[::1]:18712` is declared too, but only `127.0.0.1` holds an anchor.
    let detail = extra_ca_refusal(
        "web-fetch",
        &allowlist(&["example.org:443", "127.0.0.1:18711", "[::1]:18712"]),
        &strings(&["127.0.0.1:18711", "[::1]:18712"]),
        &forced(CA_ON_V4),
    )
    .expect("a mixed allowlist is refused");

    assert!(detail.contains(r#"["127.0.0.1:18711"]"#), "{detail}");
}

#[test]
fn a_tunnelling_worker_with_an_anchor_for_its_origin_is_refused() {
    // The other refusal of `sidecar_posture`: the browser's sidecar never
    // re-originates TLS, so an anchor for its only host is inert, and the
    // spawn refuses it. The registry says so first.
    let detail = extra_ca_refusal(
        "browser-driver",
        &allowlist(&["127.0.0.1:8443"]),
        &[],
        &forced(CA_ON_V4),
    )
    .expect("a tunnelling worker is refused an anchor");

    assert!(detail.contains("transparent-tunnel"), "{detail}");
}

#[test]
fn a_tunnelling_worker_is_told_to_drop_the_row_and_not_the_other_hosts() {
    // A tunnelling worker can never use an anchor, so "take the other
    // hosts out" would lead from one refusal to the next: what has to go
    // is its own entry on the anchor's address (or the anchor).
    for entries in [&["127.0.0.1:8443"][..], &["example.org:443", "127.0.0.1:8443"][..]] {
        let detail =
            extra_ca_refusal("browser-driver", &allowlist(entries), &[], &forced(CA_ON_V4))
                .expect("refused, alone or mixed");
        assert!(!detail.contains("take the other hosts out"), "{detail}");
        assert!(
            detail.contains(r#"take ["127.0.0.1:8443"] out of browser-driver's allowlist"#),
            "{detail}"
        );
    }
}

#[test]
fn the_address_the_remedy_proposes_holds_no_anchor_itself() {
    // The anchor is on `::1` here, so proposing `[::1]` would send the
    // operator back to the address at fault.
    let on_v6 = r#"{"::1":"/etc/kastellan/localmail-ca.pem"}"#;
    let refuse = |extra_ca: &'static str| {
        extra_ca_refusal(
            "web-fetch",
            &allowlist(&["example.org:443", "[::1]:18712"]),
            &strings(&["[::1]:18712"]),
            &forced(extra_ca),
        )
        .expect("a mixed allowlist is refused")
    };
    let detail = refuse(on_v6);
    assert!(detail.contains(r#"["[::1]:18712"]"#), "the endpoint at fault: {detail}");
    assert!(!detail.contains("[::1]:<port>"), "{detail}");
    assert!(detail.contains("127.0.0.2:<port>"), "{detail}");

    // Every address it could propose holds an anchor: it proposes none.
    let detail = refuse(r#"{"::1":"/a.pem","127.0.0.2":"/b.pem"}"#);
    assert!(!detail.contains(":<port>"), "{detail}");
    assert!(detail.contains("another loopback address"), "{detail}");
}

#[test]
fn the_remedy_names_what_else_is_on_the_anchors_address() {
    // web-research with its search endpoint on the same address: moving
    // the local endpoint alone would only be refused again.
    let detail = extra_ca_refusal(
        "web-research",
        &allowlist(&["example.org:443", "127.0.0.1:8888", "127.0.0.1:18711"]),
        &strings(&["127.0.0.1:18711"]),
        &forced(CA_ON_V4),
    )
    .expect("a mixed allowlist is refused");

    assert!(detail.contains(r#"declares ["127.0.0.1:18711"]"#), "{detail}");
    assert!(detail.contains(r#"["127.0.0.1:8888"]"#), "{detail}");
    assert!(detail.contains("search or embedding endpoint"), "{detail}");
}

#[test]
fn nothing_is_refused_that_a_spawn_would_run() {
    let mixed = allowlist(&["example.org:443", "127.0.0.1:18711"]);
    let unset = |_k: &str| None;
    let off = |k: &str| {
        (k == "KASTELLAN_EGRESS_UPSTREAM_EXTRA_CA").then(|| CA_ON_V4.to_string())
    };
    let cases: [(&str, &Net, Env); 6] = [
        ("no anchor configured, not forced", &mixed, &unset),
        ("an anchor, but force-routing is off", &mixed, &off),
        ("forced, an empty map", &mixed, &forced("{}")),
        ("forced, a blank value", &mixed, &forced("  ")),
        ("forced, the anchor's origin is the only host", &allowlist(&["127.0.0.1:8443"]), &forced(CA_ON_V4)),
        ("forced, the anchor's origin is not among the hosts", &allowlist(&["example.org:443", "[::1]:18711"]), &forced(CA_ON_V4)),
    ];
    for (what, net, env) in cases {
        assert_eq!(extra_ca_refusal("web-fetch", net, &[], env), None, "{what}");
    }
    // A tool with no network, or the proxy's own policy, is never force-routed.
    assert_eq!(extra_ca_refusal("shell-exec", &Net::Deny, &[], &forced(CA_ON_V4)), None);
}

#[test]
fn a_value_that_does_not_parse_refuses_a_force_routed_tool() {
    let detail = extra_ca_refusal(
        "web-fetch",
        &allowlist(&["example.org:443"]),
        &[],
        &forced(r#"{"example.org":"/etc/ca.pem"}"#), // not a private literal
    )
    .expect("an unreadable value is not read as no value");

    assert!(detail.contains("KASTELLAN_EGRESS_UPSTREAM_EXTRA_CA cannot be read"), "{detail}");
    // And with force-routing off the value is not read at all.
    let off = |k: &str| {
        (k == "KASTELLAN_EGRESS_UPSTREAM_EXTRA_CA")
            .then(|| r#"{"example.org":"/etc/ca.pem"}"#.to_string())
    };
    assert_eq!(extra_ca_refusal("web-fetch", &allowlist(&["example.org:443"]), &[], &off), None);
}

/// A tool whose policy dials nothing is never force-routed, so the
/// extra-CA value is not its business: even a value that cannot be read
/// must not cost the operator `shell-exec`. (The refusal text would also
/// be false for it: it says the tool is force-routed.)
#[test]
fn a_tool_that_dials_nothing_is_not_refused_over_a_value_that_does_not_parse() {
    let unreadable = forced(r#"{"example.org":"/etc/ca.pem"}"#);

    assert_eq!(extra_ca_refusal("shell-exec", &Net::Deny, &[], &unreadable), None);
    // The same value does refuse a tool that is force-routed, so the `None`
    // above is the policy's doing and not the value's.
    assert!(extra_ca_refusal("web-fetch", &allowlist(&["example.org:443"]), &[], &unreadable)
        .is_some());
}

/// Which tool in which posture the micro-VM screen refuses. (That a real
/// manifest reaches it is in `registry_build/tests/unusable_settings.rs`.)
#[test]
fn only_a_network_tool_in_a_micro_vm_without_force_routing_is_refused() {
    let on = |k: &str| (k == ENV_ENABLE).then(|| "1".to_string());
    let off = |k: &str| (k == ENV_ENABLE).then(|| "0".to_string());
    let unset = |_k: &str| None;
    let dials = allowlist(&["example.org:443"]);
    let cases: [(&str, bool, &Net, Env, bool); 7] = [
        ("in a VM, unset", true, &dials, &unset, true),
        ("in a VM, off", true, &dials, &off, true),
        ("in a VM, through a broker only", true, &allowlist(&[]), &unset, true),
        ("in a VM, on", true, &dials, &on, false),
        ("on the host, unset", false, &dials, &unset, false),
        ("in a VM, no network", true, &Net::Deny, &unset, false),
        ("the proxy's own policy", true, &Net::ProxyEgress, &unset, false),
    ];
    for (what, is_vm, net, env, refused) in cases {
        let detail = vm_without_proxy_refusal("web-fetch", is_vm, net, env);
        assert_eq!(detail.is_some(), refused, "{what}: {detail:?}");
    }
}
