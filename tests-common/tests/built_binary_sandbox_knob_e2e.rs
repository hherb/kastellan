//! `built_binary_or_skip` and `egress_proxy_bin_or_skip` read the sandbox knob
//! from the real environment (issue 1124, item 3).
//!
//! The unit tests in `binaries.rs` hand the decision in, so they hold what
//! each decision does and say nothing about where it comes from: a helper that
//! never read `KASTELLAN_SANDBOX_REQUIRE_E2E` would pass all of them, and the
//! `egress` gate profile would be back to a missing proxy binary that reads as
//! a green skip. This file sets the variable and calls the helpers as a suite
//! does.
//!
//! ## Why a binary of its own, with one test
//!
//! It sets two process-wide variables. In a binary with other tests, one of
//! them could read the knob while it is set and fail on a host that has no
//! sandbox. Here nothing else runs.
//!
//! Only the demanded arm is driven: the other one prints a real `[SKIP]` line,
//! which would move the count every sweep is compared against.

use std::path::PathBuf;

use kastellan_tests_common::sandbox::SANDBOX_REQUIRE_ENV;
use kastellan_tests_common::{
    built_binary_or_skip, egress_proxy_bin_or_skip, env_lock, unique_suffix, EnvVarGuard,
};

/// The message of the panic `lookup` ends in.
fn refusal_of(lookup: fn() -> Option<PathBuf>) -> String {
    let err = std::panic::catch_unwind(lookup).expect_err("a demanded run must not skip");
    err.downcast_ref::<String>().cloned().expect("the panic carries a String")
}

#[test]
fn a_demanded_sandboxed_run_fails_on_a_binary_that_was_not_built() {
    let _lock = env_lock();
    // A target directory with nothing in it, so both lookups miss on a host
    // that has built everything.
    let empty = std::env::temp_dir().join(format!("kastellan-nobin-{}", unique_suffix()));
    std::fs::create_dir_all(empty.join("debug")).expect("create the empty target dir");
    let _target = EnvVarGuard::set("CARGO_TARGET_DIR", empty.to_str().expect("a UTF-8 temp dir"));
    let _knob = EnvVarGuard::set(SANDBOX_REQUIRE_ENV, "1");

    let worker = refusal_of(|| built_binary_or_skip("kastellan-worker-web-fetch"));
    let proxy = refusal_of(egress_proxy_bin_or_skip);
    std::fs::remove_dir_all(&empty).ok();

    assert!(worker.contains(SANDBOX_REQUIRE_ENV), "names the knob: {worker}");
    assert!(worker.contains("kastellan-worker-web-fetch not built"), "names the binary: {worker}");
    assert!(proxy.contains(SANDBOX_REQUIRE_ENV), "names the knob: {proxy}");
    assert!(
        proxy.contains("cargo build -p kastellan-worker-egress-proxy"),
        "names what builds the proxy: {proxy}"
    );
}
