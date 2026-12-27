//! kastellan-core: the agent core.
//!
//! Modules will be filled in across phases:
//!   - scheduler        — agent loop and task queue
//!   - context          — context-window manager and reset triggers
//!   - memory           — Postgres-backed hybrid recall (pgvector + BM25 + graph)
//!   - policy           — per-tool capability gate
//!   - llm_router       — sole egress for LLM calls
//!   - tool_host        — spawn/supervise sandboxed tool workers over JSON-RPC stdio
//!   - audit            — append-only audit log
//!   - channel_bus      — fan-in/out for messaging-channel adapters

pub mod audit_mirror;
pub mod audit_tail;
/// The audit-row thinning core, shared by the daemon binary's sinks and the
/// channel bus (#829). `pub` only so the binary can reach it — and
/// `#[doc(hidden)]` for the reason `untrusted_text` is, below: not committed
/// API of a published crate.
#[doc(hidden)]
pub mod audit_thinning;
pub mod cassandra;
pub mod channel;
pub mod classification_inference;
pub mod cli_audit;
pub mod egress;
pub mod broker;
pub mod entity_extraction;
pub mod guard_calibration;
pub mod handoff;
pub mod install;
pub mod memory;
pub mod observation;
pub mod prompt_assembly;
pub mod recall_assembly;
pub mod registry_build;
pub mod sandbox_health;
pub mod scheduler;
// NEW — Item 31 (HANDOVER) opaque secret refs slice 1
pub mod secrets;
/// Every `KASTELLAN_*` setting must be text: the check both programs make
/// before they read one (issue 1126).
pub mod settings_text;
pub(crate) mod sidecar_ready;
pub mod tool_host;
/// One definition of the dangerous-character class in untrusted text, shared
/// by the prompt escaper and the daemon-log neutraliser.
/// Pure text neutralisation for anything a log line, a report or a gate log
/// interpolates from an untrusted source.
///
/// `pub` since #742: `kastellan-tests-common`'s panic hook has to neutralise a
/// panic payload the same way the worker reports neutralise theirs, and a
/// second copy of the character class is the drift shape CLAUDE.md's bwrap-argv
/// note names.
///
/// ⚠️ **`#[doc(hidden)]`, deliberately.** `kastellan-core` is published, so a
/// bare `pub` here would be a permanent semver commitment taken on for one
/// dev-dependency's benefit. Hiding it gives `kastellan-tests-common` the
/// access it needs while saying plainly that this is not committed API — the
/// cheapest available option, and it costs the in-tree callers nothing.
#[doc(hidden)]
pub mod untrusted_text;
pub mod worker_manifest;
pub mod worker_lifecycle;
pub mod worker_stderr;
pub mod workers;
pub mod workspace;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Log line emitted by the `kastellan` daemon's `main` after the database
/// bring-up probe completes. Tests and supervisors poll the daemon's
/// redirected stdout for this string to decide that the daemon is ready.
///
/// Exposing it as a `const` (rather than a free-form `info!` literal)
/// turns a future rename into a compile-time break for every external
/// consumer, instead of a silent timeout in the `supervisor_e2e`
/// integration test.
///
/// Replace with a real readiness protocol (e.g. a JSON-RPC notification
/// over a side channel) when the daemon grows other heartbeat signals;
/// see issue #14.
pub const STARTUP_READY_MSG: &str = "database probe succeeded";
