//! What the planner is told about a registered tool's allowlist: which rows
//! are advertised, which are withheld, and the operator-facing warnings about
//! both.
//!
//! Moved out of `registry_build.rs` unchanged but for visibility (a
//! movement-only commit): the four items below were private to that file and
//! are `pub(super)` now, for the assembly in `registry_build.rs` and for
//! `spawn_screen::screen`.

use kastellan_net_classify::local_endpoint::{LocalEndpoints, LOCAL_ENDPOINTS_ENV};

/// What `assemble_registry` decided to tell the planner about one declaring
/// worker's allowlist. Built once per manifest and rendered per `ToolDoc`.
///
/// A third case exists because "the advertisable list came back empty" is
/// ambiguous, and the two readings have opposite consequences: zero stored rows
/// really does mean nothing is permitted, while rows that all failed the kind
/// filter mean the tool is as capable as ever and merely undescribable. Only
/// this site can tell them apart — it is what holds the fetched rows — so the
/// distinction is decided here and carried, never re-derived downstream.
pub(super) enum Advertisement {
    /// The live permitted set, worded with the kind the manifest declares.
    Described(kastellan_db::tool_allowlists::EntryKind, Vec<String>),
    /// Rows exist and are ENFORCED, but not one is stored under the declared
    /// kind, so none can be named in this tool's wording. Carries the enforced
    /// row count — the planner is told the restriction is real without being
    /// told values it would then use in the wrong shape.
    Opaque(usize),
}

/// Keep only the rows stored under the kind this worker declares, warning about
/// any that are dropped (#541).
///
/// **Why a row's kind can disagree with its tool's.** Nothing constrains the two
/// to match: migration `0021` backfilled every pre-existing row as `argv0`
/// regardless of tool, `kastellan-cli tools allowlist add` falls back to `Argv0`
/// for a tool it does not recognise, and the runtime role holds direct `INSERT`
/// on the table. The kind is what picks the *wording* of the advertised line, so
/// an `argv0` row under `web-fetch` would otherwise be announced as
/// "only these hosts are reachable: `/usr/bin/ls`" — a permitted value the
/// planner would then try to use as a host. A wrong description of a real
/// restriction is worse than no description, which is the whole premise of
/// #533.
///
/// **Advertisement only — enforcement keeps every row.** Filtering the enforced
/// set would silently narrow what a deployed worker may do, on a host whose
/// operator did nothing wrong; withholding from the prompt only costs the
/// planner a value it must then ask about, and the warning names the row so the
/// operator can fix it. (Making enforcement kind-aware is a separate decision
/// with an upgrade hazard and a live gate — [#554], not smuggled in here.)
///
/// [#554]: https://github.com/hherb/kastellan/issues/554
///
/// An unrecognised `kind` (schema drift) matches no declared kind, so it is
/// withheld and named too — [`kastellan_db::tool_allowlists::AllowlistRow`]
/// keeps the column's raw text precisely so this warning can print it.
pub(super) fn withhold_kind_mismatches(
    tool: &str,
    decl: crate::worker_manifest::AllowlistDecl,
    rows: &[kastellan_db::tool_allowlists::AllowlistRow],
) -> Vec<String> {
    let (matching, mismatched): (Vec<_>, Vec<_>) =
        rows.iter().partition(|r| r.is_kind(decl.kind));
    if !mismatched.is_empty() {
        tracing::warn!(
            tool,
            declared_kind = decl.kind.as_str(),
            mismatched = ?mismatched
                .iter()
                .map(|r| format!("{} (kind={})", r.value, r.kind))
                .collect::<Vec<_>>(),
            "tool_allowlists rows are stored under a different kind than this worker \
             declares, so they are NOT advertised to the planner — describing them with \
             this tool's wording would name a permitted value in the wrong shape. They \
             are still ENFORCED; fix each row's kind (remove and re-add it) or delete it"
        );
    }
    matching.into_iter().map(|r| r.value.clone()).collect()
}

/// The local endpoints this worker was actually given, read from its own
/// policy env rather than the daemon's, so a manifest that does not pass the
/// key on is never advertised as having them.
pub(super) fn entry_local_endpoints(
    tool: &str,
    entry: &crate::scheduler::tool_dispatch::ToolEntry,
) -> Vec<String> {
    let raw = entry
        .policy
        .env
        .iter()
        .find(|(k, _)| k == LOCAL_ENDPOINTS_ENV)
        .map(|(_, v)| v.as_str());
    match LocalEndpoints::parse(raw) {
        Ok(local) => local.net_entries(),
        Err(error) => {
            tracing::error!(tool, %error, "worker env carries unreadable local endpoints");
            Vec::new()
        }
    }
}

/// Operator-facing warnings about the permitted set that is about to be
/// advertised to the planner.
///
/// Lives here rather than in the renderer because `prompt_assembly` deliberately
/// holds no `tracing` (the renderer is a pure function), while both conditions
/// below are silent from the operator's side and have a prompt consequence:
/// the rendered `allowed:` line is never persisted — `inner_loop_audit` stores
/// only `system_prompt_sha256` — so an operator cannot read back what the
/// planner was told.
pub(super) fn advertisement_warnings(tool: &str, entries: &[String]) {
    use crate::prompt_assembly::allowed_values::{
        select_advertised, ADVERTISED_ALLOWLIST_MAX, ADVERTISED_ALLOWLIST_MAX_BYTES,
    };

    // The caps are announced to the MODEL ("showing 30 of 31") but were silent
    // to the operator, who would otherwise have no way to learn that adding a
    // 31st entry — or one very long one — left it permanently invisible to the
    // planner. Asks the renderer's own selection rather than re-deriving the
    // withheld set here: two computations of one number is how the operator
    // ends up with two accounts and no way to tell which is wrong.
    let selection = select_advertised(entries);
    if !selection.withheld.is_empty() {
        tracing::warn!(
            tool,
            total = selection.total(),
            advertised = selection.shown.len(),
            count_cap = ADVERTISED_ALLOWLIST_MAX,
            byte_cap = ADVERTISED_ALLOWLIST_MAX_BYTES,
            withheld = ?selection.withheld,
            "allowlist exceeds an advertised cap: these entries are ENFORCED but \
             invisible to the planner, which will never propose them"
        );
    }

    // A row carrying a comma, whitespace or a backtick cannot be a plausible
    // argv0 and does not render unambiguously in a quoted, comma-joined list.
    // Advertised anyway — withholding it would make the advertisement disagree
    // with what the worker enforces — but the operator is told, because the
    // near-certain cause is one `tools allowlist add` that meant to add several.
    let ambiguous: Vec<&str> = entries
        .iter()
        .filter(|e| e.contains(',') || e.contains('`') || e.chars().any(char::is_whitespace))
        .map(String::as_str)
        .collect();
    if !ambiguous.is_empty() {
        tracing::warn!(
            tool,
            entries = ?ambiguous,
            "tool_allowlists rows carry a comma, whitespace or a backtick, so each is ONE \
             permitted value that no plausible command matches — did a single \
             `tools allowlist add` mean to add several entries? They are advertised \
             quoted, so the planner at least sees the real value boundaries"
        );
    }
}
