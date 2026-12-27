//! Resolve-time endpoint guard for force-routed workers (#452 / #429).
//!
//! When a `Net::Allowlist` worker's egress is force-routed through the host
//! egress proxy, the proxy's SSRF/DNS-rebinding defense range-checks every
//! **resolved hostname** — but an operator-allowlisted **literal IP** is
//! dialed with the range check deliberately skipped (the allowlisted-literal
//! carve-out in `egress-proxy::proxy::decide`; operator intent is explicit and
//! a literal cannot be rebound). So a literal endpoint — loopback included —
//! is dialable by the proxy when force-routed. (Worker-side rules still apply
//! on top: web-common's `validate_endpoint` allows plain `http` only for
//! loopback hosts and requires the host on the worker's allowlist — web-search
//! derives that allowlist from the endpoint itself, web-research reads its
//! operator `tool_allowlists` row, so its remedies must say to update the row
//! too.)
//!
//! The one endpoint class that is statically knowable to be dead is an RFC
//! 6761 `localhost` / `*.localhost` **name**: it takes the proxy's hostname
//! path, always resolves to loopback, and is range-denied on every CONNECT.
//! The worker then registers and looks healthy while every request fails — a
//! silent footgun (#452). The helpers here let a manifest refuse that dead
//! configuration at `resolve()` time (`Resolution::Misconfigured`), or warn
//! where the same class only degrades behaviour (#429, web-research's
//! optional embed endpoint — its message lives in `web_research.rs` beside
//! the env names it cites).
//!
//! Deliberately **no DNS at resolve time**: any other hostname that happens to
//! resolve to a private address (including a rebinding attack) is caught by
//! the authoritative connect-time proxy check. These helpers classify only
//! what is knowable statically.

use url::{Host, Url};

use crate::worker_lifecycle::force_route;

/// True iff `endpoint`'s host is an RFC 6761 `localhost` / `*.localhost`
/// name — the one endpoint class a force-routed worker can never reach (the
/// proxy resolves the name, gets loopback, and range-denies the CONNECT).
///
/// Literal IPs — loopback/private included — return `false`: the proxy's
/// allowlisted-literal carve-out dials them, so the proxy serves them when
/// force-routed. A real remote hostname also returns `false` (resolve-time
/// cannot know its address without DNS; the connect-time proxy check owns that
/// case), and so does an unset, unparseable, or **host-less** endpoint — note
/// a scheme-less `localhost:8888/search` *parses* with `localhost` as the
/// scheme and no host, so it lands here too; all of these keep today's
/// fail-closed worker startup behaviour (the worker's own `validate_endpoint`
/// rejects them with a precise error) instead of a guard message about the
/// wrong problem.
pub(crate) fn endpoint_is_localhost_name(endpoint: &str) -> bool {
    let Ok(url) = Url::parse(endpoint) else { return false };
    match url.host() {
        Some(Host::Domain(d)) => is_local_domain(d),
        // Ipv4/Ipv6 literals: dialable via the proxy's carve-out; no host
        // (including the scheme-less `localhost:8888` trap): the worker's own
        // endpoint validation owns that failure — no guard business either way.
        _ => false,
    }
}

/// Host-level flavour of [`endpoint_is_localhost_name`] for bare allowlist
/// entries (no URL around them). Tolerates the wildcard leading-dot form
/// (`.localhost`) since it ends with the suffix, and the FQDN trailing dot.
pub(crate) fn host_is_localhost_name(host: &str) -> bool {
    is_local_domain(host)
}

/// RFC 6761: `localhost` and any `*.localhost` name always resolve to loopback.
fn is_local_domain(domain: &str) -> bool {
    let d = domain.trim_end_matches('.'); // tolerate a FQDN trailing dot
    d.eq_ignore_ascii_case("localhost") || d.to_ascii_lowercase().ends_with(".localhost")
}

/// True iff a `Net::Allowlist` worker spawned by this daemon will have its
/// egress force-routed through the host egress proxy: in host mode iff the
/// operator enabled `KASTELLAN_EGRESS_FORCE_ROUTING`; in micro-VM mode
/// treated as always-on. Strictly, `linux_firecracker/plan.rs` guarantees a
/// `Net::Allowlist` VM worker is never given a direct NIC — it fail-closed
/// REFUSES to boot without the egress proxy — so with the flag unset a VM
/// worker cannot spawn at all rather than being routed; either way no direct
/// route to a `localhost` name ever exists in VM mode, which is what the
/// guard needs to know. The flag name and truthiness parse are
/// `force_route`'s own (`ENV_ENABLE` / `env_flag_enabled`), so this mirror
/// cannot drift from the spawn path.
pub(crate) fn egress_will_force_route(
    is_microvm: bool,
    get_env: &dyn Fn(&str) -> Option<String>,
) -> bool {
    is_microvm || force_route::env_flag_enabled(get_env(force_route::ENV_ENABLE))
}

/// The shared #452 `Misconfigured` message builder: `Some(detail)` iff the
/// worker's egress will be force-routed AND `endpoint` uses a `localhost`
/// name. The predicate composition and the explanation live here — once —
/// while each manifest passes its own env-var name and remedy sentence
/// (`remedy`), which is the only genuinely per-worker part. Callers that have
/// a broker escape hatch (web-search) apply that exemption at the call site.
pub(crate) fn forced_localhost_misconfig(
    endpoint_env: &str,
    endpoint: &str,
    force_routed: bool,
    remedy: &str,
) -> Option<String> {
    if !force_routed || !endpoint_is_localhost_name(endpoint) {
        return None;
    }
    Some(format!(
        "{endpoint_env} ({endpoint}) uses a `localhost` name, but this worker's \
         egress is force-routed through the egress proxy, which range-denies \
         what a localhost name resolves to (SSRF/DNS-rebinding defense) — the \
         tool would register but every request to it would fail. {remedy}"
    ))
}

/// Outcome of the generic #459 screen over a registered worker's
/// `Net::Allowlist` entries. Severity is data-driven — no per-worker hooks
/// (per-manifest copies are how the #452 gap happened in the first place):
/// the whole list dead ⇒ the tool is statically unreachable ⇒ refuse; a
/// proper subset dead ⇒ the tool still works for the live hosts ⇒ warn.
#[derive(Debug)]
pub(crate) enum NetScreen {
    /// Nothing to flag: not force-routed, empty list (the broker/zero-egress
    /// posture), or no `localhost`-name entries.
    Ok,
    /// A proper subset of entries is statically dead: register the tool but
    /// warn, naming the dead entries.
    Warn { dead: Vec<String> },
    /// Every entry is statically dead: the caller must treat this exactly
    /// like [`crate::worker_manifest::Resolution::Misconfigured`].
    Refuse { detail: String },
}

/// Host part of a `Net::Allowlist` entry. Entries today are `host:port`
/// (the entry builders' `format!` / web-fetch's `allowlist_to_net_entries`),
/// bare domains (browser-driver passes DB rows verbatim), or bracketed IPv6
/// forms. Strips one trailing `:<digits>` port; anything else is returned
/// whole — an unrecognized shape then classifies `false`, which is the safe
/// no-flag direction (the connect-time proxy check still owns it).
fn host_of_entry(entry: &str) -> &str {
    if entry.starts_with('[') {
        // Bracketed IPv6 literal, with or without a port suffix.
        if let Some(end) = entry.find(']') {
            return &entry[..=end];
        }
    }
    match entry.rsplit_once(':') {
        Some((host, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => {
            host
        }
        _ => entry,
    }
}

/// A `Net::Allowlist` entry host is malformed when — after [`host_of_entry`]
/// has stripped one trailing `:<port>` — a **non-bracketed** host still holds a
/// colon, or the host holds a `/`. A well-formed host carries neither (IPv6
/// literals are bracketed, and `host_of_entry` returns them intact). Two shapes
/// are caught:
///
/// * The #459 residual-#3 double-port shape — an operator `tool_allowlists` row
///   like `localhost:8888` maps through `{host}:443` to `localhost:8888:443`,
///   whose host part is `localhost:8888`, not a `localhost` NAME, so the name
///   check alone misses it.
/// * A **legacy argv0-shaped row under a domain-kind tool** — before the
///   entry-kind split every tool validated as argv0-kind, so `web-fetch` could
///   hold `/example.org`; migration `0021` backfills it `kind = 'argv0'`, where
///   it satisfies the CHECK and still maps to the dead `/example.org:443`.
///
/// Both are statically dead in **every** routing mode: nothing can dial a host
/// with an embedded port or a slash. That is why the caller applies this check
/// unconditionally, unlike [`host_is_localhost_name`] — a `localhost` name is
/// dead only under force-routing, a malformed host is dead always.
///
/// Layers 1–2 (the domain validator + the `0021` CHECK) stop new rows of this
/// shape from being created; this is the defense-in-depth backstop for rows
/// that predate them or bypass them.
fn host_is_malformed(host: &str) -> bool {
    (!host.starts_with('[') && host.contains(':')) || host.contains('/')
}

/// The generic #459 screen: classify every allowlist entry (via
/// [`host_of_entry`]) as statically dead or not. Two predicates with different
/// scopes — [`host_is_malformed`] applies **always**, [`host_is_localhost_name`]
/// only when `force_routed`. See [`NetScreen`] for the severity policy. Like the
/// rest of this module: **no DNS** — only the statically-dead RFC 6761 name
/// class and structurally-undialable hosts are flagged, and literal IPs are
/// never flagged (the proxy's allowlisted-literal carve-out dials them).
pub(crate) fn screen_net_allowlist(
    tool: &str,
    entries: &[String],
    force_routed: bool,
) -> NetScreen {
    if entries.is_empty() {
        return NetScreen::Ok;
    }
    // Two independent death causes with different scopes: a malformed host is
    // undialable in EVERY routing mode, so it is screened unconditionally; a
    // `localhost` NAME is dead only when force-routed through the proxy (which
    // range-denies what it resolves to), so that half stays gated.
    let mut malformed = 0usize;
    let mut localhost = 0usize;
    let mut dead: Vec<String> = Vec::new();
    for e in entries {
        let host = host_of_entry(e);
        if host_is_malformed(host) {
            malformed += 1;
        } else if force_routed && host_is_localhost_name(host) {
            localhost += 1;
        } else {
            continue;
        }
        dead.push(e.clone());
    }
    if dead.is_empty() {
        return NetScreen::Ok;
    }
    if dead.len() == entries.len() {
        return NetScreen::Refuse {
            detail: dead_entry_detail(tool, &dead, malformed > 0, localhost > 0),
        };
    }
    NetScreen::Warn { dead }
}

/// Explain why every `Net::Allowlist` entry is dead, naming only the causes
/// that actually fired — a malformed-only list must not be explained as an
/// SSRF/force-routing problem, and vice versa.
fn dead_entry_detail(
    tool: &str,
    dead: &[String],
    any_malformed: bool,
    any_localhost: bool,
) -> String {
    let hosts = dead.join(", ");
    let cause = match (any_malformed, any_localhost) {
        (true, true) => {
            "uses a `localhost` name (whose resolved address the egress proxy \
             range-denies as an SSRF/DNS-rebinding defense) or carries an \
             embedded port or path separator (undialable in any routing mode)"
        }
        (true, false) => {
            "carries an embedded port or path separator, which is undialable in \
             any routing mode — most likely a stale `tool_allowlists` row that \
             predates entry-kind validation"
        }
        _ => {
            "uses a `localhost` name, but its egress is force-routed through the \
             egress proxy, which range-denies what a localhost name resolves to \
             (SSRF/DNS-rebinding defense)"
        }
    };
    format!(
        "every Net::Allowlist entry for {tool} {cause} ({hosts}) — the tool \
         would register but every request would fail. Use literal-IP entries \
         (the proxy dials an operator-allowlisted literal) or routable \
         hostnames, and update the matching tool_allowlists rows / endpoint env \
         vars to agree."
    )
}

/// Split an operator allowlist (`tool_allowlists` rows) against the dead
/// `Net::Allowlist` entries a [`NetScreen::Warn`] named, returning
/// `(live, withheld)`.
///
/// **Why this exists.** `assemble_registry` advertises the permitted set to the
/// planner (#533). Advertising a row this module has just computed to be
/// statically undialable tells the planner a host is reachable when it is not,
/// and the planner then burns a plan iteration proving otherwise — the
/// *inverted* form of the bug #533 fixes. Enforcement is unaffected either way;
/// only what the planner is told changes.
///
/// Matching is by host: a dead net entry is a row plus (usually) `:port` from
/// `allowlist_to_net_entries`, so [`host_of_entry`] maps it back to the row.
///
/// If every row would be withheld, what happens depends on whether the net list
/// holds a **live** entry at all, which this function works out for itself from
/// `net_entries` (issue 1124, item 5: it used to be passed in, and the caller
/// counted declared local endpoints only):
///
/// * **Some entry is live.** That entry cannot come from a row. Every row given
///   here is dead, and an entry is dead or live by its host alone. A row of
///   another kind, which the caller has already taken out but which is in the
///   net list all the same, is dead too: the table's CHECK (migration `0021`)
///   makes an `argv0` row start with `/`, and no host does. So it comes from
///   the daemon's environment: a search endpoint, an embed endpoint, a declared
///   local endpoint. The tool works through it, and every row is still dead, so
///   every row is withheld and `live` is empty. A [`NetScreen::Warn`] is always
///   this case: it names a PROPER subset of the entries.
/// * **No entry is live** (or the list is empty). Then the net list and the
///   rows do not describe the same thing, and this function was not called
///   with a `Warn`. Withholding every row would flip the advertisement to
///   "nothing is permitted", a stronger claim than a screen that named no live
///   entry supports, so the rows pass through unfiltered.
pub(crate) fn partition_dead_rows(
    rows: &[String],
    net_entries: &[String],
    dead_net_entries: &[String],
) -> (Vec<String>, Vec<String>) {
    let dead_hosts: Vec<&str> = dead_net_entries.iter().map(|e| host_of_entry(e)).collect();
    let (withheld, live): (Vec<String>, Vec<String>) =
        rows.iter().cloned().partition(|r| dead_hosts.contains(&r.as_str()));
    let some_entry_is_live = net_entries.iter().any(|e| !dead_net_entries.contains(e));
    if live.is_empty() && !rows.is_empty() && !some_entry_is_live {
        return (rows.to_vec(), Vec::new());
    }
    (live, withheld)
}

#[cfg(test)]
mod tests;
