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
//! # A network tool in a micro-VM without force-routing (issue 1129)
//!
//! A micro-VM has no network card. Its worker reaches the network through the
//! egress proxy or not at all, and the sandbox refuses to boot one without it
//! (`linux_firecracker/plan.rs`). The proxy exists only while force-routing is
//! on. See [`vm_without_proxy_refusal`].
//!
//! # An extra trust anchor no spawn could use (issue 1124, item 4)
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
//! # A micro-VM image that holds another worker (issue 1124, item 8)
//!
//! A micro-VM runs the worker that was copied into its rootfs image when the
//! image was built, not the one beside the daemon. After an upgrade that did
//! not rebuild the images, the VM would run the old worker. The registry reads
//! the worker out of the image and compares it with the host's copy; the rule
//! and its reasons are in [`crate::workers::rootfs_freshness`].
//!
//! # One rule, asked twice
//!
//! This module holds no copy of the extra-CA rule. It asks
//! [`force_route::sidecar_posture`], the function the spawn itself acts on, so
//! the registry cannot refuse what a spawn would run, nor register what a
//! spawn would refuse. The micro-VM rule is one line in the sandbox crate; what
//! it refuses is pinned there by `allowlist_without_proxy_uds_is_rejected` and
//! `an_empty_allowlist_without_proxy_uds_is_rejected_too`.

use std::net::SocketAddr;
use std::path::Path;

use kastellan_net_classify::local_endpoint::LOCAL_ENDPOINTS_ENV;
use kastellan_sandbox::Net;

use crate::egress::upstream_ca::UpstreamCaMap;
use crate::worker_manifest::ResolveCtx;
use crate::workers::rootfs_freshness;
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

/// Every screen a resolved tool passes before it is registered, in order: the
/// broker binary, the micro-VM without a proxy, the micro-VM image that holds
/// another worker, the dead-entry screen of the net allowlist, the extra-CA
/// rule. `None` means refused; each refusal logs its own error, in its own
/// words, before returning.
///
/// One function, so that everything the registration of a tool reads from the
/// daemon's environment after `resolve()` is read in one place.
///
/// `baked_worker` is the one read of the host a screen asks for: does this
/// micro-VM image hold the host's copy of the worker
/// ([`rootfs_freshness::compare`] in the daemon)? It is called for a tool that
/// runs in a micro-VM only.
pub(super) fn screen(
    name: &str,
    entry: &crate::scheduler::tool_dispatch::ToolEntry,
    ctx: &ResolveCtx<'_>,
    baked_worker: &dyn Fn(&Path, &str, &Path) -> rootfs_freshness::Compared,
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
    // Issue 1129. Before the dead-entry screen: that one judges single hosts,
    // and correcting a host does not help a VM that cannot boot at all.
    let is_vm = super::entry_is_vm(entry);
    if let Some(detail) = vm_without_proxy_refusal(name, is_vm, &entry.policy.net, ctx.get_env) {
        tracing::error!(tool = name, %detail, "worker misconfigured; skipping");
        return None;
    }
    // Issue 1124, item 8. After the screen above, which needs no read of the
    // host, and before the ones below: correcting a host on the allowlist does
    // not help a VM whose worker is of another build.
    match stale_rootfs_verdict(name, entry, ctx, baked_worker) {
        None | Some(rootfs_freshness::Verdict::Fresh) => {}
        Some(rootfs_freshness::Verdict::Unchecked { why }) => {
            tracing::warn!(tool = name, %why, "micro-VM image not compared; registering");
        }
        Some(rootfs_freshness::Verdict::Refused { detail }) => {
            tracing::error!(tool = name, %detail, "worker misconfigured; skipping");
            return None;
        }
        // Not "misconfigured": nothing is known to be wrong. The registry is
        // built once, so the next start of the daemon is the next time this
        // is asked.
        Some(rootfs_freshness::Verdict::Unanswered { detail }) => {
            tracing::error!(
                tool = name,
                %detail,
                "micro-VM image could not be looked at; skipping the worker until the daemon is restarted"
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
        is_vm,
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

/// `Some(detail)` iff `tool` is a network worker in a micro-VM and
/// force-routing is off, so that no spawn of it can boot (issue 1129). Pure.
///
/// Asked for every `Net::Allowlist`, an empty one included: that is a worker
/// that reaches the world through a broker only, and the sandbox refuses it a
/// boot without the proxy all the same. A worker with any other network policy
/// (python-exec: none) boots without the proxy, and for it the setting is not
/// even read.
fn vm_without_proxy_refusal(
    tool: &str,
    is_vm: bool,
    net: &Net,
    get_env: &dyn Fn(&str) -> Option<String>,
) -> Option<String> {
    let needs_the_proxy = is_vm && force_route::policy_net_is_force_routable(net);
    if !needs_the_proxy || force_route::env_flag_enabled(get_env(ENV_ENABLE)) {
        return None;
    }
    // Every tool's micro-VM switch is named after the tool; a test holds the
    // name built here against each manifest that has one.
    let vm_switch = rootfs_freshness::vm_switch(tool);
    Some(format!(
        "{vm_switch} puts {tool} in a micro-VM, which reaches the network only through the \
         egress proxy, and the proxy runs only with {ENV_ENABLE}=1. As it is, no call could \
         boot the VM, so the tool is not registered. Set {ENV_ENABLE}=1, or remove {vm_switch} \
         to run {tool} in the host sandbox."
    ))
}

/// What the image of a tool that runs in a micro-VM holds, judged
/// ([`rootfs_freshness::Verdict`]); `None` for a tool that does not run in one
/// (issue 1124, item 8).
///
/// The image is the one a spawn would boot (`super::vm_rootfs`). The worker
/// inside it is `entry.binary`: for a micro-VM tool that is the path **in the
/// image** that the VM is told to run. The host's copy is the file of that
/// name beside the daemon ([`rootfs_freshness::host_copy`]). Pure but for
/// `baked_worker`, which does the reading.
fn stale_rootfs_verdict(
    tool: &str,
    entry: &crate::scheduler::tool_dispatch::ToolEntry,
    ctx: &ResolveCtx<'_>,
    baked_worker: &dyn Fn(&Path, &str, &Path) -> rootfs_freshness::Compared,
) -> Option<rootfs_freshness::Verdict> {
    let baked = rootfs_freshness::BakedWorker {
        image: super::vm_rootfs(entry)?,
        in_image: entry.binary.display().to_string(),
        host_copy: rootfs_freshness::host_copy(ctx.exe_dir, &entry.binary, ctx.is_dir),
    };
    Some(rootfs_freshness::check(tool, &rootfs_freshness::vm_switch(tool), &baked, baked_worker))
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
/// off cannot spawn at all; [`vm_without_proxy_refusal`] has refused it by then.)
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
mod tests;
