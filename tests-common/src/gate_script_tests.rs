//! `scripts/run-e2e-gate.sh`, pinned against the knob vocabulary it sets.
//!
//! # Why a Rust test reads a shell script
//!
//! The gate script is the *positive control* for every gated tier, and until
//! now nothing tested it. That is the PR's own thesis turned on itself: a
//! control nobody checks is a control that can silently stop controlling.
//!
//! Two failures motivated this file specifically, and both had shipped:
//!
//! * a profile named `--test microvm_roundtrip_e2e`, **a suite that does not
//!   exist**. `cargo test --test <missing>` hard-errors, so that one was
//!   loud — but the same class quietly includes a knob variable spelled one
//!   character off, which merely does nothing.
//! * two profiles demanded `[E2E]` evidence from tiers that emitted **none**,
//!   so they failed on a perfectly healthy host. The script's own comment
//!   argues at length that a gate red on every host is a gate somebody stops
//!   running; it shipped two anyway, unnoticed because the Linux-only one is
//!   refused on the authoring Mac before it runs.
//!
//! Neither is reachable from a unit test of the Rust alone, and running the
//! real gate needs the fixtures the gate exists to demand. Reading the table is
//! enough for the drift.
//!
//! It is NOT enough for the verdict logic, which a table scan never executes:
//! the script once crashed straight after every test run, so no profile could
//! pass at all (#719). The child module [`run`] therefore runs the real script
//! against a fake `cargo` and checks the verdict it prints.
//!
//! ⚠️ **Every scan here carries a positive control**, because a scanner that
//! matches nothing reports a clean tree — the same unsound inference
//! (`absence of evidence` = `evidence of absence`) that [#664] is about, and
//! this file is the last place to reproduce it. If the script moves or the
//! table is reformatted, these tests fail rather than pass vacuously.
//!
//! [#664]: https://github.com/hherb/kastellan/issues/664

use std::path::{Path, PathBuf};

use crate::panic_hook::{HOOK_INSTALLED_MARKER, PANIC_MARKER};
use crate::require::{RequireKnob, KNOBS};

mod browser;
mod callers;
pub(crate) use callers::files_with_extension;
mod discovery;
mod egress;
mod filtered;
mod ignored;
mod log_name;
mod mid_line;
mod run;

/// The gate script's source.
fn gate_script() -> String {
    let path = script_path();
    std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
}

fn script_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("tests-common has a parent")
        .join("scripts/run-e2e-gate.sh")
}

/// Every `PROFILES=( … )` entry, as its raw `|`-separated spec.
///
/// Parsed rather than hand-listed for the reason the script resolves its own
/// micro-VM suites by grep: a roster copied into a test goes stale the day a
/// profile is added, and the test then reports clean over a profile it never
/// looked at.
fn profile_specs(src: &str) -> Vec<String> {
    let mut specs = Vec::new();
    let mut inside = false;
    for line in src.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("PROFILES=(") {
            inside = true;
            continue;
        }
        if inside {
            if trimmed == ")" {
                break;
            }
            if let Some(body) = trimmed.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
                specs.push(body.to_string());
            }
        }
    }
    specs
}

/// A parsed profile: only the fields these tests assert over.
struct Profile {
    name: String,
    knobs: String,
    e2e_floors: String,
    min_passed: String,
    max_skip: String,
    cargo_args: String,
    harness_args: String,
    os: String,
    max_panic: String,
    ignored: String,
    filtered_out: String,
    fields: usize,
}

fn parse(spec: &str) -> Profile {
    let f: Vec<&str> = spec.split('|').collect();
    let at = |i: usize| f.get(i).copied().unwrap_or_default().to_string();
    Profile {
        name: at(0),
        knobs: at(1),
        e2e_floors: at(2),
        min_passed: at(3),
        max_skip: at(4),
        cargo_args: at(5),
        harness_args: at(6),
        os: at(7),
        max_panic: at(8),
        ignored: at(9),
        filtered_out: at(10),
        fields: f.len(),
    }
}

fn profiles() -> Vec<Profile> {
    let src = gate_script();
    let specs = profile_specs(&src);
    assert!(
        specs.len() >= 4,
        "parsed {} profiles from {} — the PROFILES table moved or changed shape, and a \
         scan that finds nothing would report every check below as clean",
        specs.len(),
        script_path().display()
    );
    specs.iter().map(|s| parse(s)).collect()
}

/// The shape the script's own `validate_profiles` enforces at run time,
/// asserted here too so a malformed row fails in CI rather than only when an
/// operator next runs the gate on a staged host.
#[test]
fn every_profile_row_is_well_formed() {
    for p in profiles() {
        assert_eq!(p.fields, 11, "profile '{}' has {} fields, want 11", p.name, p.fields);
        assert!(!p.name.is_empty(), "a profile has no name");
        assert!(!p.knobs.is_empty(), "profile '{}' sets no knob", p.name);

        let min_passed: u32 = p
            .min_passed
            .parse()
            .unwrap_or_else(|_| panic!("profile '{}' MIN_PASSED is not a number", p.name));
        // The script says "A floor of 0 is not a gate" in a comment; this is
        // the part that makes it true.
        assert!(min_passed >= 1, "profile '{}' MIN_PASSED must be >= 1", p.name);

        assert!(
            p.max_skip == "any" || p.max_skip.parse::<u32>().is_ok(),
            "profile '{}' MAX_SKIP must be a number or 'any', got {:?}",
            p.name,
            p.max_skip
        );
        assert!(
            p.max_panic == "any" || p.max_panic.parse::<u32>().is_ok(),
            "profile '{}' MAX_PANIC must be a number or 'any', got {:?}",
            p.name,
            p.max_panic
        );
        // A number, never `any`: an unchecked ignored count is #876's hole.
        assert!(
            p.ignored.parse::<u32>().is_ok(),
            "profile '{}' IGNORED must be a number, got {:?}",
            p.name,
            p.ignored
        );
        // The same for FILTERED_OUT: an unchecked filtered count is #880's hole.
        assert!(
            p.filtered_out.parse::<u32>().is_ok(),
            "profile '{}' FILTERED_OUT must be a number, got {:?}",
            p.name,
            p.filtered_out
        );
        assert!(
            matches!(p.os.as_str(), "any" | "Linux" | "Darwin"),
            "profile '{}' has an unknown os {:?}",
            p.name,
            p.os
        );
    }
}

/// **The drift check.** Every `KASTELLAN_*_REQUIRE_E2E` the script sets must be
/// a knob something actually reads.
///
/// Renaming either half used to leave a profile setting a variable nothing
/// reads: the precondition reverts to skip-as-pass and its `[E2E]` lines simply
/// stop appearing. With per-tier floors that is now caught at run time on a
/// staged host — but only there, and only by whoever next runs the gate.
#[test]
fn every_knob_the_script_sets_is_one_the_tree_reads() {
    let src = gate_script();
    let known: Vec<&str> = KNOBS.iter().map(RequireKnob::env).collect();

    let mut seen = 0usize;
    for token in src.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_')) {
        if !token.starts_with("KASTELLAN_") || !token.ends_with("_REQUIRE_E2E") {
            continue;
        }
        seen += 1;
        assert!(
            known.contains(&token),
            "{} names {token}, which no RequireKnob reads. Either the const was renamed \
             and the script not updated, or a new tier's knob is missing from \
             require::KNOBS. Known: {known:?}",
            script_path().display()
        );
    }
    assert!(
        seen >= known.len(),
        "found only {seen} knob mentions in the gate script — a scan that matches nothing \
         cannot fail, so this floor is what stops the check above being vacuous"
    );
}

/// ...and the other direction: a knob nothing gates is a knob nobody sets.
///
/// This is what stops the next tier landing with a `RequireKnob` and no profile
/// — which is how a tier ends up "gated" by a variable that exists but is never
/// demanded by anything an operator runs.
#[test]
fn every_knob_the_tree_defines_is_set_by_some_profile() {
    let all_knobs: String =
        profiles().iter().map(|p| p.knobs.clone()).collect::<Vec<_>>().join(" ");
    for knob in KNOBS {
        assert!(
            all_knobs.contains(knob.env()),
            "no gate profile sets {} ({}), so nothing demands that tier. Add it to a \
             profile in scripts/run-e2e-gate.sh, or say in the script why it cannot be \
             gated yet — as the sandbox tier does.",
            knob.env(),
            knob.tier()
        );
    }
}

/// Every `[E2E]` floor names a real tier phrase, and demands at least one line.
///
/// A floor keyed on a misspelled tier counts `[E2E] <nothing>:` forever — zero,
/// always, on every host. That is the `microvm_roundtrip_e2e` shape (a name
/// that matches nothing) moved from the suite selector into the assertion, and
/// it fails closed rather than open, which makes it a gate that cries wolf
/// instead of one that sleeps. Both are worth catching here.
#[test]
fn every_e2e_floor_names_a_real_tier_and_demands_at_least_one_line() {
    let tiers: Vec<&str> = KNOBS.iter().map(RequireKnob::tier).collect();
    let mut floors_seen = 0usize;

    for p in profiles() {
        assert!(!p.e2e_floors.is_empty(), "profile '{}' names no E2E floor", p.name);
        for pair in p.e2e_floors.split(',') {
            let (tier, floor) = pair
                .split_once('=')
                .unwrap_or_else(|| panic!("profile '{}' floor {pair:?} is not tier=N", p.name));
            assert!(
                tiers.contains(&tier),
                "profile '{}' demands evidence from tier {tier:?}, which no RequireKnob \
                 announces — it would count 0 on every host. Known tiers: {tiers:?}",
                p.name
            );
            let n: u32 = floor
                .parse()
                .unwrap_or_else(|_| panic!("profile '{}' floor for {tier} is not a number", p.name));
            assert!(n >= 1, "profile '{}' floor for {tier} must be >= 1", p.name);
            floors_seen += 1;
        }
    }
    assert!(floors_seen >= 4, "only {floors_seen} floors parsed — the table shape changed");
}

/// ...and every tier has a floor somewhere. Two knobs may share one variable
/// (the gliner pair), so the variable being set does not show that both tiers
/// are demanded.
#[test]
fn every_tier_the_tree_defines_has_a_floor_in_some_profile() {
    let floors: Vec<String> = profiles().into_iter().map(|p| p.e2e_floors).collect();
    for knob in KNOBS {
        let floor = format!("{}=", knob.tier());
        assert!(
            floors.iter().any(|f| f.split(',').any(|pair| pair.starts_with(&floor))),
            "no gate profile has an [E2E] floor for {}: {floors:?}",
            knob.tier()
        );
    }
}

/// The `guard-tier` profile sets every knob its `bootstrap` consults.
///
/// `bootstrap()` reads its `action` from the guard knob but its first three
/// preconditions answer to `KASTELLAN_PG_REQUIRE_E2E` and
/// `KASTELLAN_SANDBOX_REQUIRE_E2E`. Setting only the guard knob therefore still
/// lets an unreachable supervisor return `None` and report every guard-tier
/// test green — #622's own shape, under a demanded knob. The profile setting
/// all three is what makes the documented command sound, so it is worth
/// pinning rather than leaving to whoever next edits the row.
#[test]
fn the_guard_tier_profile_sets_every_knob_its_bootstrap_consults() {
    let guard = profiles()
        .into_iter()
        .find(|p| p.name == "guard-tier")
        .expect("the guard-tier profile exists");
    for required in
        ["KASTELLAN_GUARD_REQUIRE_E2E", "KASTELLAN_PG_REQUIRE_E2E", "KASTELLAN_SANDBOX_REQUIRE_E2E"]
    {
        assert!(
            guard.knobs.contains(required),
            "the guard-tier profile must set {required}: bootstrap()'s preconditions span \
             three knobs, and a partial demand reports green (#622)"
        );
    }
}

/// The script greps the markers the hook ACTUALLY prints (#748).
///
/// Both counts are anchored literals in shell, while the markers are Rust
/// constants. Rename either constant and the script silently counts zero
/// forever: a `[panic]` cap that can never trip, or — the loud direction — a
/// hook check that refuses every binary. Pinned here as the knob names are.
#[test]
fn the_script_greps_the_markers_the_panic_hook_prints() {
    let src = gate_script();
    for marker in [PANIC_MARKER, HOOK_INSTALLED_MARKER] {
        // Unquoted: `[panic]` is a quoted grep argument, `[panic-hook]` an awk
        // regex between slashes. The anchored, escaped form is common to both.
        let pattern = format!("^{}", marker.replace('[', "\\[").replace(']', "\\]"));
        assert!(
            src.contains(&pattern),
            "{} does not grep {pattern}, the anchored form of the marker \
             `tests_common::panic_hook` prints. Either the constant was renamed and the \
             script not updated, or the count was deleted.",
            script_path().display()
        );
    }
}

/// At least one profile CAPS `[panic]` with a measured number.
///
/// A column every row fills with `any` is decoration: the count is printed and
/// nothing is ever refused on it, which is #748's third finding restated.
#[test]
fn at_least_one_profile_caps_panic_lines() {
    let capped: Vec<String> = profiles()
        .into_iter()
        .filter(|p| p.max_panic.parse::<u32>().is_ok())
        .map(|p| p.name)
        .collect();
    assert!(
        !capped.is_empty(),
        "no profile caps MAX_PANIC, so the `[panic]` count gates nothing"
    );
}

/// The suites that prove the worker-report guarantee are demanded by a
/// profile (#748's first finding).
///
/// They were in NONE: `worker_early_exit_stderr_fallback_e2e` is skip-as-pass
/// without a sandbox, and nothing ever set the knob that turns that skip into
/// a failure. The list is hand-written on purpose — it is the issue's
/// deliverable, and a suite dropped from the profile must fail here by name.
#[test]
fn the_worker_report_profile_demands_every_worker_report_suite() {
    let p = profiles()
        .into_iter()
        .find(|p| p.name == "worker-report")
        .expect("a `worker-report` profile exists (#748)");
    for suite in [
        "worker_early_exit_stderr_fallback_e2e",
        "persistent_worker_death_stderr_fallback_e2e",
        "panic_hook_gate_safety_e2e",
        "worker_report_broken_stderr_e2e",
        "panic_hook_broken_stderr_e2e",
    ] {
        assert!(
            p.cargo_args.split_whitespace().any(|t| t == suite),
            "the worker-report profile does not select `{suite}`"
        );
    }
    assert!(
        p.knobs.contains("KASTELLAN_SANDBOX_REQUIRE_E2E=1"),
        "worker_early_exit_stderr_fallback_e2e skips without a sandbox; only the sandbox \
         knob turns that skip into a failure"
    );
    // Every one of these suites puts its evidence on stderr, which libtest
    // swallows for a passing test.
    assert!(p.harness_args.contains("--nocapture"), "the profile must pass --nocapture");
}

/// The launchd smoke suites — #870's regression tests among them — are
/// demanded by the `launchd` profile (#872).
///
/// CI is Linux-only, so this is the only check CI ever runs on that row. Drop
/// `launchd_agents_smoke` from it and the run stays green on `target_smoke`'s
/// one `[E2E]` line alone; hand-written for the same reason as worker-report's.
#[test]
fn the_launchd_profile_demands_both_launchd_smoke_suites() {
    let p = profiles()
        .into_iter()
        .find(|p| p.name == "launchd")
        .expect("a `launchd` profile exists (#872)");
    for suite in ["launchd_agents_smoke", "target_smoke"] {
        assert!(
            p.cargo_args.split_whitespace().any(|t| t == suite),
            "the launchd profile does not select `{suite}`"
        );
    }
    assert!(
        p.knobs.contains("KASTELLAN_PG_REQUIRE_E2E=1"),
        "skip_if_no_supervisor answers to the PG knob; without it a dead launchd domain is a green skip"
    );
    assert_eq!(p.os, "Darwin", "launchd_agents_smoke is #![cfg(target_os = \"macos\")]");
    assert_eq!(p.max_skip, "0", "under the knob a [SKIP] here can only be a bypass of it");
    assert!(p.harness_args.contains("--nocapture"), "the profile must pass --nocapture");
}

/// The macOS Apple-`container` tier is demanded by the `container` profile
/// (#722) — #684's tier, one of the four false greens the REQUIRE contract
/// cites, and until then the only one of the four with no profile.
///
/// CI is Linux-only and never runs this profile, so these assertions, with the
/// discovery tests in `discovery.rs`, are all CI holds the row to.
#[test]
fn the_container_profile_demands_the_container_suites() {
    let p = profiles()
        .into_iter()
        .find(|p| p.name == "container")
        .expect("a `container` profile exists (#722)");
    assert!(
        p.cargo_args.split_whitespace().any(|t| t == "@CONTAINER_SUITES"),
        "the container profile must resolve its suites by grep, not by a roster"
    );
    // The sandbox crate's own container containment tests (#875). Named, not
    // discovered: `container_suites` greps `core/tests` only.
    assert!(
        p.cargo_args.split_whitespace().any(|t| t == "macos_container_smoke"),
        "the container profile does not select `macos_container_smoke`"
    );
    assert!(
        p.knobs.contains("KASTELLAN_MICROVM_REQUIRE_E2E=1"),
        "skip_if_no_container answers to the micro-VM knob; without it a stale image is a green skip"
    );
    assert!(p.e2e_floors.contains("micro-VM="), "the container announce is a micro-VM tier line");
    assert_eq!(p.os, "Darwin", "the container suites are #![cfg(target_os = \"macos\")]");
    assert_eq!(p.max_skip, "0", "under the knob a [SKIP] here can only be a bypass of it");
    assert!(p.harness_args.contains("--nocapture"), "the profile must pass --nocapture");
}

/// `pg-lib` (#926) demands core's unit-test binary. Two of its tests read the
/// PG knob (the notebook and sift loops) and it has no other `[SKIP]` site, so
/// a `[SKIP]` under the knob is one added past the knob checks.
#[test]
fn the_pg_lib_profile_demands_cores_unit_tests() {
    let p = profiles().into_iter().find(|p| p.name == "pg-lib").expect("a `pg-lib` profile exists (#926)");
    assert_eq!(p.cargo_args, "-p kastellan-core --lib", "the whole lib binary, no name filter");
    assert!(p.knobs.contains("KASTELLAN_PG_REQUIRE_E2E=1"), "both loops answer to the PG knob");
    assert_eq!(p.max_skip, "0", "under the knob a [SKIP] here can only be a bypass of it");
    assert!(p.harness_args.contains("--nocapture"), "the profile must pass --nocapture");
}

/// Every `--test` a profile names is a real integration-test file.
///
/// Cargo errors loudly on a missing target, so this is not about a false
/// green; it is about finding the typo in CI rather than on the one host that
/// can run the profile. `@FIRECRACKER_SUITES` and `@CONTAINER_SUITES` are
/// resolved by the script at run time and skipped here.
#[test]
fn every_test_target_a_profile_names_exists() {
    let root = script_path().parent().and_then(|p| p.parent()).map(PathBuf::from).unwrap();
    let mut checked = 0usize;
    for p in profiles() {
        let tokens: Vec<&str> = p.cargo_args.split_whitespace().collect();
        let packages: Vec<&str> = tokens
            .windows(2)
            .filter(|w| w[0] == "-p")
            .map(|w| w[1])
            .collect();
        for target in tokens.windows(2).filter(|w| w[0] == "--test").map(|w| w[1]) {
            let found = packages.iter().any(|pkg| {
                let dir = pkg.strip_prefix("kastellan-").unwrap_or(pkg);
                root.join(dir).join("tests").join(format!("{target}.rs")).is_file()
            });
            assert!(
                found,
                "profile '{}' selects `--test {target}`, which is not a tests/*.rs file in any \
                 of its packages {packages:?}",
                p.name
            );
            checked += 1;
        }
    }
    // Positive control: a tokeniser that found no `--test` would pass above.
    assert!(checked >= 9, "only {checked} --test targets parsed — the table shape changed");
}

/// `(tests, ignored)`: how many `#[test]`/`#[tokio::test…]` fns a source file
/// holds, and how many of those also carry an `#[ignore…]` in the same
/// attribute block.
fn count_ignored_tests(src: &str) -> (usize, usize) {
    let (mut tests, mut ignored) = (0, 0);
    let (mut is_test, mut is_ignored) = (false, false);
    for line in src.lines().map(str::trim) {
        if line.starts_with("#[") {
            is_test |= line == "#[test]" || line.starts_with("#[tokio::test");
            is_ignored |= line.starts_with("#[ignore");
        } else if !line.starts_with("//") {
            // The attribute block ended at an item (or at anything else).
            tests += usize::from(is_test);
            ignored += usize::from(is_test && is_ignored);
            (is_test, is_ignored) = (false, false);
        }
    }
    (tests, ignored)
}

/// The source of `--test target` in each of `packages` that has one.
fn suite_sources(root: &Path, packages: &[&str], target: &str) -> Vec<String> {
    packages
        .iter()
        .filter_map(|pkg| {
            let dir = pkg.strip_prefix("kastellan-").unwrap_or(pkg);
            std::fs::read_to_string(root.join(dir).join("tests").join(format!("{target}.rs"))).ok()
        })
        .collect()
}

/// A profile whose suites hold only `#[ignore]`d tests must pass `--ignored`.
/// Without it the profile selects nothing — and that is caught only when
/// someone runs it on a host with the fixture (the floors), never in CI. The
/// Firecracker tier hid exactly that way; `mail-live` (#763) is the other
/// all-ignored profile. `@FIRECRACKER_SUITES` is resolved at run time, and
/// that profile's `--ignored` is pinned by its own floors; `@CONTAINER_SUITES`
/// too, and its suites are not `#[ignore]`d, so it needs no `--ignored`.
#[test]
fn a_profile_of_only_ignored_tests_passes_ignored() {
    let root = script_path().parent().and_then(|p| p.parent()).map(PathBuf::from).unwrap();
    let mut all_ignored_targets = 0usize;
    for p in profiles() {
        let tokens: Vec<&str> = p.cargo_args.split_whitespace().collect();
        let packages: Vec<&str> = tokens.windows(2).filter(|w| w[0] == "-p").map(|w| w[1]).collect();
        let (mut tests, mut ignored) = (0, 0);
        for target in tokens.windows(2).filter(|w| w[0] == "--test").map(|w| w[1]) {
            for src in suite_sources(&root, &packages, target) {
                let (t, i) = count_ignored_tests(&src);
                tests += t;
                ignored += i;
                all_ignored_targets += usize::from(t > 0 && t == i);
            }
        }
        if tests > 0 && tests == ignored {
            assert!(
                p.harness_args.split_whitespace().any(|a| a == "--ignored"),
                "profile '{}' selects only #[ignore]d tests ({tests}) but does not pass \
                 `--ignored`, so it would run none of them",
                p.name
            );
        }
    }
    // Positive control: a counter that never recognised an ignored test would
    // make the assert above unreachable. `mail_live_shape_e2e` is one.
    assert!(all_ignored_targets >= 1, "no all-#[ignore] --test target found — the counter is blind");
}

/// IGNORED is exact (#882), so it must equal the `#[ignore]`d tests in the
/// profile's suites: an inner fixture added or deleted without the table edit
/// is red here, in CI, instead of on the next manual run of the gate. Not
/// checked: `--ignored` profiles (0 by construction) and `@…` discovery, whose
/// suites are known only at run time. A `--lib` profile (`pg-lib`, #926) is
/// counted over its packages' library sources: `src/` without `main.rs` and
/// `bin/`, whose tests `--lib` does not run. ⚠️ The counter cannot see a
/// `cfg`: an `#[ignore]` in a file one host compiles out is counted here and
/// not by libtest there, and the gate's exact count then refuses that run.
#[test]
fn ignored_matches_the_ignored_tests_in_the_selected_suites() {
    let root = script_path().parent().and_then(|p| p.parent()).map(PathBuf::from).unwrap();
    let mut checked = 0usize;
    for p in profiles() {
        let tokens: Vec<&str> = p.cargo_args.split_whitespace().collect();
        if p.harness_args.split_whitespace().any(|a| a == "--ignored") || tokens.iter().any(|t| t.starts_with('@')) {
            continue;
        }
        let packages: Vec<&str> = tokens.windows(2).filter(|w| w[0] == "-p").map(|w| w[1]).collect();
        let mut ignored = 0usize;
        for target in tokens.windows(2).filter(|w| w[0] == "--test").map(|w| w[1]) {
            let sources = suite_sources(&root, &packages, target);
            assert_eq!(
                sources.len(),
                1,
                "profile '{}': --test {target} must be one source file across {packages:?}",
                p.name
            );
            ignored += count_ignored_tests(&sources[0]).1;
        }
        if tokens.contains(&"--lib") {
            for pkg in &packages {
                let src = root.join(pkg.strip_prefix("kastellan-").unwrap_or(pkg)).join("src");
                let bins = [src.join("main.rs"), src.join("bin")];
                for file in callers::files_with_extension(&src, "rs") {
                    if bins.iter().any(|b| file.starts_with(b)) {
                        continue;
                    }
                    ignored += count_ignored_tests(&std::fs::read_to_string(&file).expect("a readable source file")).1;
                }
            }
        }
        assert_eq!(
            p.ignored,
            ignored.to_string(),
            "profile '{}' IGNORED is {}, but its suites hold {ignored} #[ignore]d tests — \
             change the count in the commit that adds or deletes the fixture",
            p.name,
            p.ignored
        );
        checked += 1;
    }
    // Positive control: guard-tier, pg, pg-lib, gliner, worker-report and launchd.
    assert!(checked >= 6, "only {checked} profiles checked — the skip rule swallowed the table");
}

#[test]
fn count_ignored_tests_reads_the_attribute_block() {
    let src = "#[test]\nfn a() {}\n\n/// doc\n#[test]\n#[ignore = \"live\"]\nfn b() {}\n#[ignore]\n#[test]\nfn c() {}\n#[cfg(test)]\nmod m {}\n\
               #[tokio::test(flavor = \"multi_thread\")]\n#[ignore]\nasync fn d() {}\n";
    assert_eq!(count_ignored_tests(src), (4, 3));
}
