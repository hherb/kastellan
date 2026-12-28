//! The `egress` profile (issue 1124, item 3): the suites that prove a worker's
//! traffic goes through the egress proxy, and nowhere else.
//!
//! Until it existed no profile selected `web_fetch_e2e`, so a run of it on a
//! host without a sandbox, a Postgres or a built proxy printed `[SKIP]` and
//! reported green. The profile caps `[SKIP]` at 0, and that cap is only sound
//! while **every** way these suites can skip answers to one of the knobs the
//! profile sets. Three of the five wrote `eprintln!("[SKIP] egress-proxy
//! binary not built")` by hand, which no knob can turn into a failure.
//!
//! A run cannot show that property: the skip appears only on a host where the
//! precondition is unmet, which is never the host a gate is run on. So, as for
//! the micro-VM suites (`microvm::guard`), the instrument is the source text.
//!
//! Issue 718 widened it: two more suites are selected, two that cannot be are
//! scanned all the same ([`SCANNED_ONLY`]), and the scan itself is shared with
//! the `browser` profile (`browser.rs`).

use std::path::{Path, PathBuf};

use super::{profiles, script_path, Profile};
use crate::microvm::guard::{ends_inside_string_literal, is_skip_shaped, unrouted_skips, GateKind};

/// The suites the profile must select. Written out by hand on purpose: this
/// list is what the issues asked for, so a suite dropped from the table has to
/// fail here by name. The first five are issue 1124's (item 3); the last two
/// came with issue 718, when their hand-written `[SKIP]`s were routed through
/// the knobs.
const SUITES: [&str; 7] = [
    "web_fetch_e2e",
    "web_research_e2e",
    "egress_force_routing_e2e",
    "egress_proxy_e2e",
    "email_mitm_e2e",
    "net_demo_egress_e2e",
    "web_search_e2e",
];

/// Suites of the same family that the profile does **not** select, and that
/// are held to the same source rule all the same.
///
/// Every test in them that asks a precondition is `#[ignore]`d: it needs a
/// live SearxNG or an embedding backend, and the profile runs no ignored test
/// (a gate that needed the public internet would be red on a host that is
/// merely offline). What is left to run is one pure policy test a suite, and
/// the gate refuses a binary like that: it reads no knob, so it never installs
/// the panic hook.
///
/// They are scanned anyway, because an operator does run them by hand with
/// `--ignored` and the knobs set, and a `[SKIP]` written by hand would report
/// that run green too. [`a_suite_that_is_only_scanned_has_no_plain_test_the_profile_could_demand`]
/// says when one of them has to move up to [`SUITES`].
///
/// `browser_driver_e2e` is not on this list, though all its tests are
/// `#[ignore]`d too: they need a staged Chromium and nothing off the host, so
/// it has a profile of its own that passes `--ignored` (`browser`, in
/// `browser.rs`).
const SCANNED_ONLY: [&str; 2] = ["search_broker_egress_e2e", "embed_broker_egress_e2e"];

/// The shared helpers an egress suite may ask a precondition through, each
/// with the knob constant its body reads and the variable that constant names.
///
/// An allowlist, like `microvm::guard::REQUIRE_AWARE`: a helper written
/// tomorrow is refused until someone decides it belongs here. The `browser`
/// profile sets the same two knobs and holds its suite to the same list.
pub(super) const KNOB_ROUTED: [(&str, &str, &str); 5] = [
    ("skip_if_no_supervisor", "SUPERVISOR_KNOB", "KASTELLAN_PG_REQUIRE_E2E"),
    ("pg_bin_dir_or_skip", "PG_KNOB", "KASTELLAN_PG_REQUIRE_E2E"),
    ("skip_if_sandbox_unavailable", "SANDBOX_KNOB", "KASTELLAN_SANDBOX_REQUIRE_E2E"),
    ("built_binary_or_skip", "SANDBOX_KNOB", "KASTELLAN_SANDBOX_REQUIRE_E2E"),
    ("egress_proxy_bin_or_skip", "SANDBOX_KNOB", "KASTELLAN_SANDBOX_REQUIRE_E2E"),
];

fn egress_profile() -> Profile {
    profiles()
        .into_iter()
        .find(|p| p.name == "egress")
        .expect("an `egress` profile exists (issue 1124, item 3)")
}

pub(super) fn repo_root() -> PathBuf {
    script_path().parent().and_then(Path::parent).map(PathBuf::from).expect("the repo root")
}

/// The files a `#[path = "…"]` attribute in `src` includes, resolved against
/// the directory of `file` (the rule rustc applies to a file that is not a
/// `mod.rs`, and to a `mod.rs` alike).
fn path_modules(file: &Path, src: &str) -> Vec<PathBuf> {
    let dir = file.parent().expect("a source file has a directory");
    src.lines()
        .filter_map(|line| line.trim().strip_prefix("#[path = \""))
        .filter_map(|rest| rest.split('"').next())
        .map(|relative| dir.join(relative))
        .collect()
}

/// Every source file of the named `core/tests` suites: each
/// `tests/<suite>.rs` and, recursively, every module it includes with
/// `#[path]`. Sorted and without repeats (`web_local/mod.rs` is included by
/// two suites).
pub(super) fn sources_of(suites: &[&str]) -> Vec<(PathBuf, String)> {
    let tests = repo_root().join("core").join("tests");
    let mut pending: Vec<PathBuf> = suites.iter().map(|s| tests.join(format!("{s}.rs"))).collect();
    let mut found: Vec<(PathBuf, String)> = Vec::new();
    while let Some(file) = pending.pop() {
        if found.iter().any(|(seen, _)| *seen == file) {
            continue;
        }
        let src = std::fs::read_to_string(&file)
            .unwrap_or_else(|e| panic!("cannot read {}: {e}", file.display()));
        pending.extend(path_modules(&file, &src));
        found.push((file, src));
    }
    found.sort();
    found
}

/// The tests of a source file that are **not** `#[ignore]`d, each as its name
/// and its body (from the `fn` line to the first line that is `}` alone, which
/// is where rustfmt closes a top-level function).
///
/// The attribute block is read the way `count_ignored_tests` reads it, except
/// that it ends at the `fn` line and nowhere else: an `#[ignore = "…"]` whose
/// reason runs over several lines has lines between it and the `fn` that are
/// neither an attribute nor a comment.
fn plain_tests(src: &str) -> Vec<(String, String)> {
    let lines: Vec<&str> = src.lines().collect();
    let mut found = Vec::new();
    let (mut is_test, mut is_ignored) = (false, false);
    for (at, raw) in lines.iter().enumerate() {
        let line = raw.trim();
        if line.starts_with("#[") {
            is_test |= line == "#[test]" || line.starts_with("#[tokio::test");
            is_ignored |= line.starts_with("#[ignore");
            continue;
        }
        let Some(rest) = ["pub async fn ", "async fn ", "pub fn ", "fn "]
            .iter()
            .find_map(|opener| line.strip_prefix(opener))
        else {
            continue;
        };
        if is_test && !is_ignored {
            let name: String =
                rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
            let end = lines[at..].iter().position(|l| *l == "}").map_or(lines.len(), |n| at + n + 1);
            found.push((name, lines[at..end].join("\n")));
        }
        (is_test, is_ignored) = (false, false);
    }
    found
}

/// The skip-shaped functions the suites define themselves (`ready_or_skip`,
/// `serve_or_skip`, …). Calling one is fine: its body is among the scanned
/// sources, so whatever it asks is held to the same rule.
fn local_skip_helpers(sources: &[(PathBuf, String)]) -> Vec<String> {
    let mut names = Vec::new();
    for (_, src) in sources {
        for line in src.lines() {
            let line = line.trim_start();
            let Some(rest) = line.strip_prefix("pub fn ").or_else(|| line.strip_prefix("fn ")) else {
                continue;
            };
            let name: String =
                rest.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '_').collect();
            if is_skip_shaped(&name) {
                names.push(name);
            }
        }
    }
    names
}

#[test]
fn the_egress_profile_demands_the_egress_suites() {
    let p = egress_profile();
    for suite in SUITES {
        assert!(
            p.cargo_args.split_whitespace().any(|t| t == suite),
            "the egress profile does not select `{suite}`"
        );
    }
    for (_, _, env) in KNOB_ROUTED {
        assert!(
            p.knobs.contains(&format!("{env}=1")),
            "the suites ask preconditions that answer to {env}; without it they skip green"
        );
    }
    for tier in ["supervisor-backed=", "Postgres-backed=", "sandboxed="] {
        assert!(p.e2e_floors.contains(tier), "no [E2E] floor for {tier:?}: {}", p.e2e_floors);
    }
    assert_eq!(p.max_skip, "0", "under the knobs a [SKIP] here can only be a bypass of them");
    assert!(p.harness_args.contains("--nocapture"), "the profile must pass --nocapture");
    // The `#[ignore]`d tests of these suites dial the public internet. A gate
    // that needed them would be red on a host that is merely offline.
    assert!(
        !p.harness_args.contains("--ignored"),
        "the hermetic tests are the gate; the real-network ones stay ignored"
    );
    assert_eq!(p.os, "any", "every one of these suites compiles on Linux and on macOS");
    for suite in SCANNED_ONLY {
        assert!(
            !p.cargo_args.split_whitespace().any(|t| t == suite),
            "`{suite}` is selected by the profile: move it from SCANNED_ONLY to SUITES"
        );
    }
}

/// A suite is left out of the profile only while it has nothing the profile
/// could demand: no test that runs without `--ignored` asks a precondition.
/// The day one does (a hermetic sandboxed test is added to a broker suite, or
/// a live test loses its `#[ignore]`), that test can skip green on a host
/// without a sandbox, and this says the suite belongs in [`SUITES`].
#[test]
fn a_suite_that_is_only_scanned_has_no_plain_test_the_profile_could_demand() {
    let tests = repo_root().join("core").join("tests");
    let mut plain = 0usize;
    for suite in SCANNED_ONLY {
        let file = tests.join(format!("{suite}.rs"));
        let src = std::fs::read_to_string(&file)
            .unwrap_or_else(|e| panic!("cannot read {}: {e}", file.display()));
        assert!(src.contains("#[ignore"), "{suite} has no #[ignore]d test: why is it not selected?");
        for (name, body) in plain_tests(&src) {
            plain += 1;
            // With no helper allowed, every skip-shaped call is reported.
            let asked = unrouted_skips(&body, &[]);
            assert!(
                asked.is_empty(),
                "`{suite}::{name}` runs without --ignored and asks a precondition ({asked:?}), so \
                 it can skip green and no profile demands it. Move `{suite}` from SCANNED_ONLY to \
                 SUITES and add it to the `egress` profile."
            );
        }
    }
    // Positive control: the two broker suites each hold one pure policy test.
    // A reader that found no plain test at all would pass the loop above.
    assert!(plain >= 2, "only {plain} plain tests found in {SCANNED_ONLY:?}: the reader is blind");
}

/// The cap of 0 on `[SKIP]` rests on this: no suite of the profile prints a
/// `[SKIP]` by hand, and none asks a precondition through a helper that
/// answers to a knob the profile does not set.
#[test]
fn no_egress_suite_can_skip_past_the_knobs_the_profile_sets() {
    let all: Vec<&str> = SUITES.iter().chain(&SCANNED_ONLY).copied().collect();
    let sources = sources_of(&all);
    // Positive control: the walk found the suites *and* followed `#[path]`.
    for must in [
        "web_local/mod.rs",
        "egress_proxy_e2e/fail_closed.rs",
        "web_fetch_e2e/plaintext_leak.rs",
        "net_demo_egress_e2e.rs",
        "search_broker_egress_e2e.rs",
    ] {
        assert!(
            sources.iter().any(|(file, _)| file.ends_with(must)),
            "the walk did not reach {must}: {:?}",
            sources.iter().map(|(f, _)| f).collect::<Vec<_>>()
        );
    }
    let local = assert_only_knob_routed_skips("egress", &sources);
    assert!(local.iter().any(|n| n == "serve_or_skip"), "no local helper found: {local:?}");
}

/// Fail unless every way `sources` can skip answers to a knob on
/// [`KNOB_ROUTED`]: no `[SKIP]` printed by hand, and no call to a skip-shaped
/// helper that is neither on that list nor defined in `sources` themselves.
/// Returns the names of the helpers the sources define, so that a caller can
/// check the reader found the ones it knows are there.
pub(super) fn assert_only_knob_routed_skips(
    profile: &str,
    sources: &[(PathBuf, String)],
) -> Vec<String> {
    let local = local_skip_helpers(sources);
    let mut aware: Vec<&str> = KNOB_ROUTED.iter().map(|(name, _, _)| *name).collect();
    aware.extend(local.iter().map(String::as_str));

    for (file, src) in sources {
        // A construct the scanner does not model (a block comment with one
        // quote in it) would blank the rest of the file and read as clean.
        assert!(
            !ends_inside_string_literal(src),
            "{} leaves the scanner inside a string literal, so it saw nothing after it",
            file.display()
        );
        let found = unrouted_skips(src, &aware);
        assert!(
            found.is_empty(),
            "{} can skip in a way the `{profile}` profile's knobs do not refuse: {found:?}. Ask \
             the precondition through one of {:?}, which fail a demanded run.",
            file.display(),
            KNOB_ROUTED.map(|(name, _, _)| name)
        );
    }
    local
}

/// The scan above can fail: with the same list, it refuses the line three of
/// these suites used to carry and a helper that answers to another tier's knob,
/// and it accepts the calls the suites now make.
#[test]
fn the_scan_refuses_a_hand_written_skip_and_a_helper_of_another_tier() {
    let aware = KNOB_ROUTED.map(|(name, _, _)| name);

    let by_hand = "fn t() {\n    eprintln!(\"[SKIP] egress-proxy binary not built\");\n}\n";
    let found = unrouted_skips(by_hand, &aware);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!((found[0].line, &found[0].kind), (2, &GateKind::HandWrittenSkip));

    let other_tier = "fn t() {\n    let Some(w) = resolve_weights_dir_or_skip() else { return };\n}\n";
    let found = unrouted_skips(other_tier, &aware);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].kind, GateKind::Helper("resolve_weights_dir_or_skip".to_string()));

    let routed = "fn t() {\n    if skip_if_sandbox_unavailable() {\n        return;\n    }\n    \
                  let Some(p) = egress_proxy_bin_or_skip() else { return };\n}\n";
    assert!(unrouted_skips(routed, &aware).is_empty());
}

/// Each helper on [`KNOB_ROUTED`] really reads the knob the list says it does.
/// A helper that stopped consulting its knob would otherwise stay on the list
/// and keep excusing the suites that call it.
#[test]
fn every_helper_on_the_list_reads_the_knob_it_is_listed_with() {
    let src_dir = repo_root().join("tests-common").join("src");
    let sources: Vec<String> = super::callers::files_with_extension(&src_dir, "rs")
        .iter()
        .map(|f| std::fs::read_to_string(f).expect("a readable source file"))
        .collect();
    for (helper, knob, _) in KNOB_ROUTED {
        let open = format!("\npub fn {helper}(");
        let body = sources
            .iter()
            .find_map(|src| {
                let from = src.find(&open)?;
                let rest = &src[from..];
                // A top-level fn closes with `}` at column 0.
                Some(&rest[..rest.find("\n}\n").expect("the function closes")])
            })
            .unwrap_or_else(|| panic!("tests-common defines no `pub fn {helper}`"));
        assert!(
            body.contains(knob),
            "`{helper}` no longer mentions {knob}; if it stopped answering to that knob, the \
             egress suites that call it can skip green under the profile:\n{body}"
        );
    }
}

/// [`plain_tests`] on the shapes these suites hold: a plain test, one ignored
/// with a reason that runs over several lines, an async one, and a helper that
/// is no test at all.
#[test]
fn plain_tests_reads_the_attribute_block_and_the_body() {
    let src = "#[test]\nfn pure() {\n    assert!(true);\n}\n\n\
               fn ready_or_skip() -> bool {\n    skip_if_no_supervisor()\n}\n\n\
               #[test]\n#[ignore = \"needs a live service; \\\n            run with --ignored\"]\n\
               fn live() {\n    ready_or_skip();\n}\n\n\
               #[tokio::test]\nasync fn asks() {\n    if skip_if_no_supervisor() {\n        return;\n    }\n}\n";
    let found = plain_tests(src);
    let names: Vec<&str> = found.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["pure", "asks"]);
    assert_eq!(found[0].1, "fn pure() {\n    assert!(true);\n}");
    assert!(unrouted_skips(&found[0].1, &[]).is_empty());
    assert_eq!(unrouted_skips(&found[1].1, &[]).len(), 1, "{:?}", found[1].1);
}

#[test]
fn path_modules_resolves_against_the_including_files_directory() {
    let src = "use x;\n#[path = \"web_local/mod.rs\"]\nmod web_local;\n    #[path = \"a/b.rs\"]\nmod b;\n";
    assert_eq!(
        path_modules(Path::new("/r/core/tests/web_fetch_e2e.rs"), src),
        [PathBuf::from("/r/core/tests/web_local/mod.rs"), PathBuf::from("/r/core/tests/a/b.rs")]
    );
}
