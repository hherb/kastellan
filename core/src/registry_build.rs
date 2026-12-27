//! Shared construction of the scheduler's [`ToolRegistry`] — the host-side
//! allowlist of *which* tools the daemon may dispatch.
//!
//! Factored out of the daemon binary (`main.rs`) when the operator CLI rebuilt
//! an identical registry in-process for `memory l3 run`. It no longer does:
//! since #179 that command submits a task to the daemon, and **the daemon is
//! the only caller of [`build_tool_registry`]**. The split it left is kept.
//! The builder has **no audit side effect**: it returns the per-tool records
//! and the caller decides whether to write the `registry.loaded` row. The
//! daemon writes it, once, at every start.

use crate::prompt_assembly::AdvertisedTool;
use crate::scheduler::tool_dispatch::HANDOFF_TOOL;
use crate::scheduler::ToolRegistry;
use crate::worker_manifest::{ResolveCtx, Resolution, WorkerManifest};

mod advertise;
mod env_text;
mod loaded;
mod spawn_screen;

use advertise::{advertisement_warnings, withhold_kind_mismatches, Advertisement};
pub use loaded::{
    build_registry_loaded_payload, sha256_argv0_list, LoadedToolRecord, NetGrant,
    NET_LISTS_DROPPED_KEY,
};

/// Every worker the daemon may register. Adding a worker = add its
/// `WorkerManifest` impl + one line here. Order is irrelevant (the registry
/// is a keyed map).
pub static WORKER_MANIFESTS: &[&dyn WorkerManifest] = &[
    &crate::workers::shell_exec::ShellExecManifest,
    &crate::workers::gliner_relex::GlinerRelexManifest,
    &crate::workers::python_exec::PythonExecManifest,
    &crate::workers::web_fetch::WebFetchManifest,
    &crate::workers::web_search::WebSearchManifest,
    &crate::workers::web_research::WebResearchManifest,
    &crate::workers::browser_driver::BrowserDriverManifest,
    &crate::workers::mail::MailManifest,
];

/// The kind of `tool_allowlists` entry a tool uses, discovered by scanning the
/// static manifest list. `None` for a tool that declares no allowlist or an
/// unrecognized name — the CLI treats `None` as the argv0 default, preserving
/// today's behaviour for any tool name that is not a known allowlist consumer.
/// Pure.
///
/// A declaring worker can no longer be missed here: since #545 the tool name
/// and the kind are one value, so matching the name IS having the kind.
pub fn allowlist_kind_for_tool(
    name: &str,
) -> Option<kastellan_db::tool_allowlists::EntryKind> {
    WORKER_MANIFESTS
        .iter()
        .filter_map(|m| m.allowlist())
        .find(|decl| decl.tool == name)
        .map(|decl| decl.kind)
}

/// True iff this entry runs as a Firecracker micro-VM worker — the
/// always-force-routed case for the #459 screen (`linux_firecracker/plan.rs`
/// fail-closed refuses to boot a `Net::Allowlist` VM without the egress
/// proxy, so a direct route never exists in VM mode). Non-Linux builds have
/// no VM backend variant, so the answer is statically `false` there.
#[cfg(target_os = "linux")]
fn entry_is_vm(entry: &crate::scheduler::tool_dispatch::ToolEntry) -> bool {
    matches!(
        entry.sandbox_backend,
        Some(kastellan_sandbox::SandboxBackendKind::FirecrackerVm)
    )
}
#[cfg(not(target_os = "linux"))]
fn entry_is_vm(_entry: &crate::scheduler::tool_dispatch::ToolEntry) -> bool {
    false
}

/// The rootfs image a spawn of this entry would boot; `None` for an entry that
/// does not run in a micro-VM. Asked of the sandbox's own
/// `linux_firecracker::resolve_image`, the function the spawn uses, so the
/// image the registry reads at boot is the image that runs (issue 1124,
/// item 8). Non-Linux builds have no micro-VM image of this kind.
#[cfg(target_os = "linux")]
fn vm_rootfs(entry: &crate::scheduler::tool_dispatch::ToolEntry) -> Option<std::path::PathBuf> {
    entry_is_vm(entry).then(|| {
        kastellan_sandbox::linux_firecracker::resolve_image(&entry.policy.env).rootfs_path
    })
}
#[cfg(not(target_os = "linux"))]
fn vm_rootfs(_entry: &crate::scheduler::tool_dispatch::ToolEntry) -> Option<std::path::PathBuf> {
    None
}

/// What the assembly asks of the host that [`ResolveCtx`] does not carry. Both
/// come in from the caller, so the assembly itself stays pure: the daemon
/// passes the real ones ([`build_tool_registry`]), a test passes fakes.
pub struct HostProbes<'a> {
    /// "Is `key` set to a value that is not valid UTF-8?" `ctx.get_env` cannot
    /// say so itself: it returns `None` for such a value, exactly as for a key
    /// that is not set (issue 1124, item 6; `registry_build/env_text.rs`).
    pub env_is_not_text: &'a dyn Fn(&str) -> bool,
    /// "Does this micro-VM image hold the host's copy of this worker?" The
    /// arguments are the image, the worker's path inside it, and the host's
    /// copy; in the daemon it is
    /// [`crate::workers::rootfs_freshness::compare`] (issue 1124, item 8).
    pub baked_worker:
        &'a dyn Fn(&std::path::Path, &str, &std::path::Path) -> crate::workers::rootfs_freshness::Compared,
}

/// Build the registry of tools the scheduler may dispatch by resolving every
/// [`WORKER_MANIFESTS`] entry against the host environment. Pre-fetches each
/// manifest's argv allowlist from the `tool_allowlists` DB table (the only
/// async step), then delegates to the pure [`assemble_registry_checking_env`].
///
/// `exe_dir` (the directory of the running `kastellan` binary, from
/// `current_exe()`) seeds the exe-relative sibling discovery default; pass
/// `None` to disable that fallback (override-env-only).
///
/// **Writes no audit row** — returns the per-tool records so the daemon can
/// write `registry.loaded` itself.
pub async fn build_tool_registry(
    pool: &sqlx::PgPool,
    exe_dir: Option<std::path::PathBuf>,
) -> Result<(ToolRegistry, Vec<LoadedToolRecord>, Vec<AdvertisedTool>), kastellan_db::DbError> {
    use std::collections::HashMap;
    use std::path::Path;

    // 1. Pre-fetch allowlists for every manifest that declares one.
    let mut allowlists: HashMap<String, Vec<kastellan_db::tool_allowlists::AllowlistRow>> =
        HashMap::new();
    for m in WORKER_MANIFESTS {
        if let Some(decl) = m.allowlist() {
            let tool = decl.tool;
            let al = kastellan_db::tool_allowlists::list_for_tool(pool, tool)
                .await
                .map_err(|e| {
                    kastellan_db::DbError::Query(format!("loading {tool} allowlist: {e}"))
                })?;
            allowlists.insert(tool.to_string(), al);
        }
    }

    // Preserve the deprecation breadcrumb for the retired env-var allowlist.
    if std::env::var_os("KASTELLAN_SHELL_EXEC_ALLOWLIST").is_some() {
        tracing::warn!(
            "KASTELLAN_SHELL_EXEC_ALLOWLIST is no longer honored; \
             use 'kastellan-cli tools allowlist add <tool> <argv0|domain>' \
             to populate the DB"
        );
    }

    // 2. Build the real ResolveCtx over std::env + the live filesystem.
    let get_env = |k: &str| std::env::var(k).ok();
    let exists = |p: &Path| p.exists();
    let is_dir = |p: &Path| p.is_dir();
    let allowlist = |tool: &str| allowlists.get(tool).cloned().unwrap_or_default();
    let canonicalize = |p: &Path| std::fs::canonicalize(p).ok();
    let ctx = ResolveCtx {
        get_env: &get_env,
        exists: &exists,
        is_dir: &is_dir,
        exe_dir: exe_dir.as_deref(),
        canonicalize: &canonicalize,
        allowlist: &allowlist,
    };

    // 3. Pure assembly. `get_env` above gives `None` for a value that is not
    //    valid UTF-8, as for a key that is not set; the third argument is how
    //    the assembly tells the two apart and refuses the tool that read it.
    let env_is_not_text = |k: &str| env_text::is_not_text(std::env::var_os(k).as_deref());
    //    The fourth is the one read of the host the assembly asks for: the
    //    worker inside a micro-VM image, held against the host's copy.
    let probes = HostProbes {
        env_is_not_text: &env_is_not_text,
        // Blocks (a file read and a bounded `debugfs` per micro-VM tool), on
        // this async task. Deliberate: this runs once, at boot, before
        // anything is served, as the container-image probe after it does.
        baked_worker: &crate::workers::rootfs_freshness::compare,
    };
    Ok(assemble_registry_probing(WORKER_MANIFESTS, &ctx, &probes))
}

/// Pure assembly: iterate a worker-manifest list against a fully-built
/// [`ResolveCtx`] and produce the registry + the per-tool records for the
/// `registry.loaded` audit row. No async, no DB — unit-testable with fakes.
///
/// `Register` ⇒ insert + record + INFO log, unless a screen refuses the tool
/// (`registry_build/spawn_screen.rs`: ERROR log only); `Disabled` ⇒ INFO log
/// only; `Misconfigured` ⇒ ERROR log only. No refusal here stops the daemon
/// (fail-soft), but a refused tool's methods are not advertised, and the daemon
/// does stop when `KASTELLAN_SIFT_READ_METHODS` lists one of those.
///
/// This is [`assemble_registry_checking_env`] with an environment in which
/// every value is text: what a test with a fake environment wants.
pub fn assemble_registry(
    manifests: &[&dyn WorkerManifest],
    ctx: &ResolveCtx<'_>,
) -> (ToolRegistry, Vec<LoadedToolRecord>, Vec<AdvertisedTool>) {
    assemble_registry_checking_env(manifests, ctx, &|_key| false)
}

/// [`assemble_registry`], and a tool whose registration read a setting the
/// environment holds as something other than text is not registered (issue
/// 1124, item 6; the reasons are in `registry_build/env_text.rs`).
///
/// `env_is_not_text(key)` answers "is `key` set to a value that is not valid
/// UTF-8?". `ctx.get_env` cannot say so itself: it returns `None` for such a
/// value, exactly as for a key that is not set. Still pure: both come in from
/// the caller.
///
/// This is [`assemble_registry_probing`] with a host on which every micro-VM
/// image holds the host's worker: what a test that is not about images wants.
pub fn assemble_registry_checking_env(
    manifests: &[&dyn WorkerManifest],
    ctx: &ResolveCtx<'_>,
    env_is_not_text: &dyn Fn(&str) -> bool,
) -> (ToolRegistry, Vec<LoadedToolRecord>, Vec<AdvertisedTool>) {
    use crate::workers::rootfs_freshness::Compared;
    let probes = HostProbes { env_is_not_text, baked_worker: &|_image, _in_image, _host| Compared::Same };
    assemble_registry_probing(manifests, ctx, &probes)
}

/// [`assemble_registry_checking_env`], and a tool that runs in a micro-VM is
/// registered only if its image holds the worker this host would run (issue
/// 1124, item 8; the reasons are in `workers/rootfs_freshness.rs`).
///
/// Everything the assembly needs to know of the host beyond `ctx` comes in
/// through `probes`, so it is still pure.
pub fn assemble_registry_probing(
    manifests: &[&dyn WorkerManifest],
    ctx: &ResolveCtx<'_>,
    probes: &HostProbes<'_>,
) -> (ToolRegistry, Vec<LoadedToolRecord>, Vec<AdvertisedTool>) {
    let env_is_not_text = probes.env_is_not_text;
    let mut reg = ToolRegistry::new();
    let mut loaded: Vec<LoadedToolRecord> = Vec::new();
    // Planner-facing tool descriptions, collected ONLY for tools that register
    // (the `Register` arm below) — a disabled/misconfigured worker is never
    // advertised, so the planner is never told of a tool it can't dispatch.
    let mut docs: Vec<AdvertisedTool> = Vec::new();
    for m in manifests {
        if m.name() == HANDOFF_TOOL || m.name() == crate::scheduler::notebook::sift::SIFT_TOOL {
            tracing::warn!(
                tool = m.name(),
                "worker manifest claims the reserved built-in name; skipping"
            );
            continue;
        }
        let name = m.name();
        let stored_rows = ctx.allowlist;
        // This tool's own view of the environment: the same values, with every
        // key it reads written down, so that a value that is not text (which
        // it is given as "unset") can be held against it below. It takes the
        // name `ctx`, so that no read in this loop can go round the recorder.
        let recorder = env_text::Recorder::new(ctx.get_env);
        let recording_get_env = |key: &str| recorder.get(key);
        let ctx = &ResolveCtx { get_env: &recording_get_env, ..*ctx };
        let resolution = m.resolve(ctx);
        // Everything that can refuse a resolved tool before it is registered,
        // and what those screens learned about its network entries
        // (`spawn_screen::screen`, which logs its own refusals). Run here, and
        // not in the `Register` arm, because the screens read the environment
        // too and the check below must come after the last read: it consumes
        // the recorder, so a later use of `ctx` does not compile.
        let screened = match &resolution {
            Resolution::Register(entry) => {
                spawn_screen::screen(name, entry, ctx, probes.baked_worker)
            }
            _ => None,
        };
        if let Some(detail) = env_text::refusal(name, &recorder.into_not_text(env_is_not_text)) {
            tracing::error!(tool = name, %detail, "worker misconfigured; skipping");
            continue;
        }
        match resolution {
            Resolution::Register(entry) => {
                let Some(spawn_screen::Screened { net_entries, dead_net_entries, local_endpoints }) =
                    screened
                else {
                    continue;
                };
                // ONE key for the fetch, the boot log, the audit record and the
                // advertisement. `AllowlistDecl::tool` is the key
                // `build_tool_registry` prefetches under, so for a worker where it
                // differs from `name()` keying the audit record on `name()` would
                // report `allowlist_len: 0` and the SHA-256 of the empty list while
                // the prompt advertised the real set — two disagreeing accounts of
                // one allowlist, with no diagnostic. Every current manifest declares
                // the same constant for both, so this is drift-proofing, not a live
                // fix.
                let declaration = m.allowlist();
                let al_key = declaration.map(|d| d.tool).unwrap_or(name);
                let rows = stored_rows(al_key);
                // The ENFORCEMENT view: every stored row, kind-blind, exactly as
                // the worker itself receives it. The audit record describes this
                // set, not the advertised one, so `allowlist_len` keeps meaning
                // "what is enforced" even when #541's kind filter withholds a row
                // from the prompt.
                let allowlist = kastellan_db::tool_allowlists::allowlist_values(&rows);
                tracing::info!(
                    tool = name,
                    binary = %entry.binary.display(),
                    allowlist_len = allowlist.len(),
                    "registering tool"
                );
                if !local_endpoints.is_empty() {
                    tracing::info!(
                        tool = name,
                        endpoints = ?local_endpoints,
                        "tool may reach declared local endpoints over plain http"
                    );
                }
                loaded.push(LoadedToolRecord {
                    name: name.to_string(),
                    binary: entry.binary.display().to_string(),
                    allowlist_len: allowlist.len(),
                    allowlist_sha256: sha256_argv0_list(&allowlist),
                    net: NetGrant::of(&entry.policy.net, &local_endpoints),
                });
                reg.insert(name, entry);
                // Advertise the operator allowlist when the worker declares one.
                // Since #545 a declaration carries both halves or neither, so
                // there is no half-declared state to warn about here: a worker
                // either has a kind to word its line with or has no allowlist.
                //
                // A `Described` advertisement carries the LIVE rows only: entries
                // the screen above proved dead, and entries stored under a
                // different `kind` than this worker declares, are both withheld —
                // so the planner is never told a host is reachable that the daemon
                // has already computed is not, nor handed a value described in the
                // wrong shape. When the kind filter empties a NON-empty row set
                // there is nothing left to describe and the decision is `Opaque`
                // instead; see the guard below for why that is not the same as an
                // empty allowlist. Decided once per manifest, then rendered per
                // doc by `with_allowlist` (which is where the escaping lives —
                // this site never touches the raw DB text).
                let declared = declaration.map(|decl| {
                    let of_declared_kind = withhold_kind_mismatches(name, decl, &rows);
                    // Every row is of another kind. Falling through with an empty
                    // list would reach the renderer's zero-rows wording — "every
                    // call to this tool will be refused" / "this tool can
                    // currently reach nothing" — which is FALSE here: the rows
                    // are kind-blindly enforced, so those calls succeed. The
                    // planner would abandon a working tool, re-inventing #533's
                    // failure from the opposite side. `partition_dead_rows` guards
                    // the same inversion for its own filter (every row dead and no
                    // net entry live) and cannot guard this one, because by
                    // the time it runs the mismatched rows are already gone and
                    // an all-mismatch is indistinguishable from an empty table.
                    if of_declared_kind.is_empty() && !rows.is_empty() {
                        return Advertisement::Opaque(rows.len());
                    }
                    let (live, withheld) = crate::workers::endpoint_guard::partition_dead_rows(
                        &of_declared_kind,
                        &net_entries,
                        &dead_net_entries,
                    );
                    if !withheld.is_empty() {
                        tracing::warn!(
                            tool = name,
                            withheld = ?withheld,
                            "tool_allowlists rows are statically dead and will NOT be \
                             advertised to the planner (they are still enforced, so a \
                             request naming one is refused rather than silently allowed) \
                             — fix or remove the rows"
                        );
                    }
                    advertisement_warnings(name, &live);
                    Advertisement::Described(decl.kind, live)
                });
                // Record what this tool advertises, so the dispatcher can
                // complete a method whose namespace the planner omitted. Taken
                // from the same `tool_docs()` the prompt is built from, so the
                // set the planner is shown and the set it may name are the same
                // set by construction.
                reg.set_methods(name, m.tool_docs().iter().map(|d| d.method).collect());
                for doc in m.tool_docs() {
                    docs.push(match &declared {
                        Some(Advertisement::Described(kind, entries)) => {
                            AdvertisedTool::with_allowlist_and_local_endpoints(
                                doc,
                                *kind,
                                entries,
                                &local_endpoints,
                            )
                        }
                        Some(Advertisement::Opaque(configured)) => {
                            AdvertisedTool::with_opaque_allowlist_and_local_endpoints(
                                doc,
                                *configured,
                                &local_endpoints,
                            )
                        }
                        None => AdvertisedTool::without_allowlist(doc),
                    });
                }
            }
            Resolution::Disabled { detail } => {
                tracing::info!(tool = m.name(), %detail, "worker disabled; skipping");
            }
            Resolution::Misconfigured { detail } => {
                tracing::error!(tool = m.name(), %detail, "worker misconfigured; skipping");
            }
        }
    }
    (reg, loaded, docs)
}

#[cfg(test)]
mod tests;
