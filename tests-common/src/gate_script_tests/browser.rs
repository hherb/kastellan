//! The `browser` profile (issue 718): `browser_driver_e2e`, the suite that
//! renders a page in a real Chromium under the platform sandbox, directly and
//! force-routed through an egress-proxy sidecar.
//!
//! No profile selected it. Its four tests are `#[ignore]`d, because they need
//! the Chromium that `scripts/workers/browser-driver/install.sh` stages, so a
//! plain sweep never ran them; and when an operator did run them, a missing
//! venv shim was a `[SKIP]` written by hand and a missing egress-proxy binary
//! was a `return` that printed nothing at all. Both passed, with every knob
//! set.
//!
//! The profile passes `--ignored`, like `microvm` and `mail-live`, and sets
//! the Postgres and sandbox knobs. Unlike the `#[ignore]`d tests the `egress`
//! profile leaves out, these need nothing off the host: the page is served on
//! loopback.

use super::egress::{assert_only_knob_routed_skips, sources_of, KNOB_ROUTED};
use super::{count_ignored_tests, profiles, Profile};

/// The one suite the profile selects.
const SUITE: &str = "browser_driver_e2e";

fn browser_profile() -> Profile {
    profiles().into_iter().find(|p| p.name == "browser").expect("a `browser` profile exists (issue 718)")
}

#[test]
fn the_browser_profile_demands_the_browser_driver_suite() {
    let p = browser_profile();
    assert!(
        p.cargo_args.split_whitespace().any(|t| t == SUITE),
        "the browser profile does not select `{SUITE}`: {}",
        p.cargo_args
    );
    for (_, _, env) in KNOB_ROUTED {
        assert!(
            p.knobs.contains(&format!("{env}=1")),
            "the suite asks preconditions that answer to {env}; without it they skip green"
        );
    }
    for tier in ["supervisor-backed=", "Postgres-backed=", "sandboxed="] {
        assert!(p.e2e_floors.contains(tier), "no [E2E] floor for {tier:?}: {}", p.e2e_floors);
    }
    assert_eq!(p.max_skip, "0", "under the knobs a [SKIP] here can only be a bypass of them");
    assert!(p.harness_args.contains("--nocapture"), "the profile must pass --nocapture");
    assert_eq!(p.os, "any", "the suite compiles on Linux (bwrap) and on macOS (Seatbelt)");
}

/// Every test of the suite is `#[ignore]`d, so the profile must pass
/// `--ignored` (or it runs nothing) and libtest must report none filtered out.
/// A test added here without `#[ignore]` would be filtered out of the demanded
/// run: it moves FILTERED_OUT in the same commit, and this says so in CI
/// instead of at the next run of the gate.
#[test]
fn every_test_of_the_browser_driver_suite_is_ignored_and_the_profile_runs_them() {
    let p = browser_profile();
    let sources = sources_of(&[SUITE]);
    let (tests, ignored) = sources
        .iter()
        .map(|(_, src)| count_ignored_tests(src))
        .fold((0, 0), |(t, i), (tests, ignored)| (t + tests, i + ignored));
    // Positive control: a counter that saw no test would pass the rest.
    assert!(tests >= 4, "only {tests} tests found in {SUITE}");
    assert!(
        p.harness_args.split_whitespace().any(|a| a == "--ignored"),
        "the suite's tests are #[ignore]d: without --ignored the profile runs none of them"
    );
    assert_eq!(
        p.filtered_out,
        (tests - ignored).to_string(),
        "{SUITE} holds {tests} tests, {ignored} of them #[ignore]d; under --ignored the others \
         are filtered out, and FILTERED_OUT must be exactly that number"
    );
    assert_eq!(p.ignored, "0", "under --ignored libtest reports no test as ignored");
}

/// The cap of 0 on `[SKIP]` rests on this, as it does for `egress`.
#[test]
fn the_browser_driver_suite_cannot_skip_past_the_knobs_the_profile_sets() {
    let sources = sources_of(&[SUITE]);
    assert!(
        sources.iter().any(|(file, _)| file.ends_with("browser_driver_e2e.rs")),
        "the walk did not reach the suite: {:?}",
        sources.iter().map(|(f, _)| f).collect::<Vec<_>>()
    );
    let local = assert_only_knob_routed_skips("browser", &sources);
    assert!(local.iter().any(|n| n == "ready_or_skip"), "no local helper found: {local:?}");
}
