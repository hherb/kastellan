//! Worker manifests + wire-shape types.
//!
//! Each submodule owns one worker's host-side manifest — a
//! [`crate::worker_manifest::WorkerManifest`] impl plus its
//! [`crate::scheduler::ToolEntry`] constructor and the request/response serde
//! types that pin its JSON-RPC wire contract. Manifests are Rust (compiled in,
//! not on-disk TOML) per the 2026-06-05 worker-manifest-plumbing design.

pub mod browser_driver;
pub mod endpoint_guard;
pub mod gliner_relex;
#[cfg(test)]
mod installed_env_tests;
pub mod interpreter_deps;
pub mod mail;
pub mod python_exec;
pub mod rootfs_freshness;
pub mod shell_exec;
pub mod venv_freshness;
mod web_endpoint;
pub mod web_fetch;
pub mod web_research;
pub mod web_search;
