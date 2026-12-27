//! The screens the registry runs on a resolved tool before it registers it
//! ([`screen`]), and the newest of them: would every spawn of this tool be
//! refused?
//!
//! # Why the registry asks that
//!
//! Some refusals are decided when a worker is spawned, from settings that do
//! not change while the daemon runs. Such a tool would register, be shown to
//! the planner, and then fail at its first call and at every call after it,
//! each failure costing the task a plan. The operator would read the reason in
//! a task's failure, long after the daemon started. The registry can work the
//! same answer out when it is built, so it does, and says it once at boot.
//!
//! # The one refusal screened here (issue 1124, item 4)
//!
//! `KASTELLAN_EGRESS_UPSTREAM_EXTRA_CA` names, by private address, an extra
//! trust anchor for a self-signed origin (a personal localmail). The anchor is
//! handed to the sidecar of the force-routed worker that reaches that address,
//! and only if that address is the worker's ONLY host, because the sidecar
//! trusts the anchor for every host it can reach
//! ([`crate::egress::upstream_ca`]). A worker that mixes the address with
//! other hosts is refused at every spawn.
//!
//! The mix that happens in practice: `KASTELLAN_WEB_LOCAL_ENDPOINTS` declares
//! a local service on `127.0.0.1`, the address the localmail's anchor is keyed
//! on. The anchor is keyed by address whatever the port, so `web.fetch` and
//! `web.research`, which reach public hosts too, now "mix" and can never
//! spawn.
//!
//! # One rule, asked twice
//!
//! This module holds no copy of the rule. It asks
//! [`force_route::sidecar_posture`], the function the spawn itself acts on, so
//! the registry cannot refuse what a spawn would run, nor register what a
//! spawn would refuse.

use std::net::SocketAddr;

use kastellan_net_classify::local_endpoint::LOCAL_ENDPOINTS_ENV;
use kastellan_sandbox::Net;

use crate::egress::upstream_ca::UpstreamCaMap;
use crate::worker_manifest::ResolveCtx;
use crate::worker_lifecycle::force_route::{
    self, ENV_ENABLE, ENV_UPSTREAM_EXTRA_CA,
};

/// What the screens of [`screen`] learned about a tool they let through.
pub(super) struct Screened {
    /// Every `host:port` of the tool's net allowlist; empty for a tool whose
    /// network policy is not an allowlist.
    pub(super) net_entries: Vec<String>,
    /// The entries of `net_entries` proved undialable (a `localhost` name
    /// under force-routing, a malformed host). The advertisement must not tell
    /// the planner that such a host is reachable.
    pub(super) dead_net_entries: Vec<String>,
    /// The tool's declared local endpoints (`ip:port`), from its own policy
    /// env.
    pub(super) local_endpoints: Vec<String>,
}

/// Every screen a resolved tool passes before it is registered, in the order
/// they ran when they were written into `assemble_registry` (they were moved
/// here unchanged): the broker binary, the dead-entry screen of the net
/// allowlist, the extra-CA rule. `None` means refused; each refusal logs its
/// own error, in its own words, before returning.
///
/// One function, so that everything the registration of a tool reads from the
/// daemon's environment after `resolve()` is read in one place.
pub(super) fn screen(
    name: &str,
    entry: &crate::scheduler::tool_dispatch::ToolEntry,
    ctx: &ResolveCtx<'_>,
) -> Option<Screened> {
    // #459 residual: a broker-declaring worker whose broker binary
    // is not discoverable would register, be advertised to the
    // planner, and then fail fail-closed on its first dispatch at
    // the spawn chokepoint ("no matching broker config"). Refuse it
    // here instead — the same drift-proof discovery the daemon runs
    // at startup (`BrokerConfigs::from_env`), keyed off this ctx
    // (main.rs feeds both the identical `exe_dir`). Unconditional: a
    // missing broker binary is dead in every mode, force-routed or not.
    if let Some(spec) = &entry.broker {
        if !crate::broker::config::broker_bin_present(spec.kind, ctx) {
            tracing::error!(
                tool = name,
                kind = ?spec.kind,
                "worker declares a broker but its binary is not \
                 discoverable; skipping — it would register but every \
                 dispatch fails fail-closed at the spawn chokepoint"
            );
            return None;
        }
    }
    // #459 generic guard: a force-routed worker whose
    // Net::Allowlist carries `localhost` NAMES is statically dead
    // for those hosts (proxy resolves the name → loopback →
    // range-denied). All entries dead ⇒ refuse exactly like
    // Misconfigured; a subset ⇒ warn and register. Per-manifest
    // guards (#452/#457) still fire first inside resolve() with
    // their more precise remedies; this screen is the generic
    // backstop covering every current and future manifest.
    let force_routed = crate::workers::endpoint_guard::egress_will_force_route(
        super::entry_is_vm(entry),
        ctx.get_env,
    );
    // Net entries this screen proved statically undialable. Captured
    // rather than only logged because the advertisement (written by the
    // caller, in `registry_build.rs`) must not tell the planner such a
    // host is reachable.
    let mut dead_net_entries: Vec<String> = Vec::new();
    // Every host:port of the tool's net allowlist, handed back so that
    // the advertisement can tell "every row is dead, but an entry from
    // the environment is live" from "nothing here is live".
    let net_entries: Vec<String> = match &entry.policy.net {
        kastellan_sandbox::Net::Allowlist(entries) => entries.clone(),
        _ => Vec::new(),
    };
    if let kastellan_sandbox::Net::Allowlist(net_entries) = &entry.policy.net {
        use crate::workers::endpoint_guard::{screen_net_allowlist, NetScreen};
        match screen_net_allowlist(name, net_entries, force_routed) {
            NetScreen::Refuse { detail } => {
                tracing::error!(tool = name, %detail, "worker misconfigured; skipping");
                return None;
            }
            NetScreen::Warn { dead } => {
                tracing::warn!(
                    tool = name,
                    dead = ?dead,
                    "Net::Allowlist entries are statically dead — either a \
                     `localhost` name under force-routing, or a host \
                     carrying an embedded port or path separator (dead in \
                     any routing mode) — requests to them will fail (use \
                     literal IPs or routable hostnames, and update the \
                     matching tool_allowlists rows / endpoint env vars to \
                     agree)"
                );
                dead_net_entries = dead;
            }
            NetScreen::Ok => {}
        }
    }
    // The local endpoints this tool was given (from its own policy
    // env), for the screen below and for the advertisement.
    let local_endpoints = super::advertise::entry_local_endpoints(name, entry);
    // Issue 1124, item 4: a tool whose every spawn the extra-CA rule
    // would refuse is refused here, once and in words, and not at
    // the first call of a task. The question is the spawn's own
    // (`force_route::sidecar_posture`), asked early.
    if let Some(detail) = extra_ca_refusal(
        name,
        &entry.policy.net,
        &local_endpoints,
        ctx.get_env,
    ) {
        tracing::error!(tool = name, %detail, "worker misconfigured; skipping");
        return None;
    }
    Some(Screened { net_entries, dead_net_entries, local_endpoints })
}

/// `Some(detail)` iff every spawn of `tool` would be refused because of the
/// operator's extra trust anchors; the caller then skips the tool exactly as
/// it skips a `Misconfigured` one. Pure: the daemon's environment comes in
/// through `get_env`.
///
/// * `net` is the tool's sandbox network policy. Only a `Net::Allowlist` tool
///   is ever force-routed, so any other policy is `None` at once.
/// * `local_endpoints` are the tool's declared local endpoints (`ip:port`,
///   from its own policy env). They do not change the answer, only the remedy
///   the detail gives.
///
/// `None` when force-routing is off: no sidecar exists then, no anchor is
/// selected, and no spawn is refused for one. (A micro-VM worker with the flag
/// off cannot spawn at all, for a reason that has nothing to do with anchors;
/// it is not this screen's to report.)
///
/// A value of `KASTELLAN_EGRESS_UPSTREAM_EXTRA_CA` that does not parse also
/// refuses. The daemon never gets here with one: [`force_route::from_env`]
/// runs first and stops it at boot. The arm is here so that this function has
/// no branch that reads an unreadable value as "no value", for whoever builds
/// a registry without that check in front of it.
fn extra_ca_refusal(
    tool: &str,
    net: &Net,
    local_endpoints: &[String],
    get_env: &dyn Fn(&str) -> Option<String>,
) -> Option<String> {
    let Net::Allowlist(net_entries) = net else { return None };
    if !force_route::env_flag_enabled(get_env(ENV_ENABLE)) {
        return None;
    }
    let raw = get_env(ENV_UPSTREAM_EXTRA_CA);
    let map = match force_route::parse_upstream_cas_env(raw.as_deref()) {
        Ok(None) => return None,
        Ok(Some(map)) => map,
        Err(error) => {
            return Some(format!(
                "{ENV_UPSTREAM_EXTRA_CA} cannot be read ({error}), and {tool} is force-routed: \
                 a daemon does not start with this value, so no force-routed tool is \
                 registered with it. Correct the value."
            ))
        }
    };
    let refusal = force_route::sidecar_posture(Some(&map), tool, net_entries).err()?;
    Some(format!(
        "every spawn of {tool} would be refused ({refusal}), so the tool is not registered: \
         the planner would be shown a tool whose every call fails. {remedy}",
        remedy = remedy(tool, &map, net_entries, local_endpoints),
    ))
}

/// What the operator can change, so that the tool registers at the next start
/// and is not refused a second time for the next reason. Three cases:
///
/// * a tool whose sidecar tunnels can use no anchor at all, so its own entry on
///   the anchor's address has to go, whatever its other hosts are;
/// * a declared local endpoint sits on an anchor's address: that is the cause
///   worth naming, and it moves, together with everything else of this tool on
///   that address (a search endpoint is often the same service);
/// * otherwise the general way out.
fn remedy(
    tool: &str,
    map: &UpstreamCaMap,
    net_entries: &[String],
    local_endpoints: &[String],
) -> String {
    let on_an_anchor = |entries: &[String]| -> Vec<String> {
        entries.iter().filter(|e| is_on_an_anchors_address(map, e)).cloned().collect()
    };
    let at_fault = on_an_anchor(net_entries);
    if force_route::disable_mitm_for(tool) {
        return format!(
            "The sidecar of {tool} never uses an anchor, so take {at_fault:?} out of {tool}'s \
             allowlist, or remove the {ENV_UPSTREAM_EXTRA_CA} entry for that address."
        );
    }
    let shared = on_an_anchor(local_endpoints);
    if shared.is_empty() {
        return format!(
            "{at_fault:?} is on an address {ENV_UPSTREAM_EXTRA_CA} holds an anchor for (an \
             allowlist row, or an endpoint setting of this tool). Remove the \
             {ENV_UPSTREAM_EXTRA_CA} entry for that origin, or take the other hosts out of this \
             tool's allowlist."
        );
    }
    let example = match free_loopback_address(map) {
        Some(host) => format!(" (for example `{host}:<port>`)"),
        None => String::new(),
    };
    let others: Vec<&String> = at_fault.iter().filter(|e| !shared.contains(e)).collect();
    let others = if others.is_empty() { String::new() } else { format!(", here {others:?}") };
    format!(
        "{LOCAL_ENDPOINTS_ENV} declares {shared:?} on an address that {ENV_UPSTREAM_EXTRA_CA} \
         holds an anchor for, and an anchor is keyed by address whatever the port. Serve and \
         declare the local endpoint on another loopback address{example}, and with it whatever \
         else this tool reaches on that address (a search or embedding endpoint{others}); or \
         remove the {ENV_UPSTREAM_EXTRA_CA} entry for that address."
    )
}

/// A loopback address that holds no anchor, as it is written before a port, to
/// propose to the operator. `[::1]` first: it needs no alias on macOS.
fn free_loopback_address(map: &UpstreamCaMap) -> Option<&'static str> {
    [("::1", "[::1]"), ("127.0.0.2", "127.0.0.2")]
        .into_iter()
        .find(|(ip, _)| !map.entries().any(|(host, _path)| host == *ip))
        .map(|(_, written)| written)
}

/// True iff `endpoint` (`ip:port`, the form `LocalEndpoints::net_entries` and
/// a literal address in a net allowlist have) is on an address `map` holds an
/// anchor for. The map's keys are addresses in their canonical form, which is
/// what `IpAddr`'s `Display` gives too. Anything that is not `ip:port` is on no
/// address.
fn is_on_an_anchors_address(map: &UpstreamCaMap, endpoint: &str) -> bool {
    let Ok(addr) = endpoint.parse::<SocketAddr>() else { return false };
    let ip = addr.ip().to_string();
    map.entries().any(|(host, _path)| host == ip)
}

#[cfg(test)]
mod tests {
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
}
