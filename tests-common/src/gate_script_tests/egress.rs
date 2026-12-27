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

use std::path::{Path, PathBuf};

use super::{profiles, script_path, Profile};
use crate::microvm::guard::{ends_inside_string_literal, is_skip_shaped, unrouted_skips, GateKind};

/// The suites the profile must select. Written out by hand on purpose: this
/// list is what the issue asked for, so a suite dropped from the table has to
/// fail here by name.
const SUITES: [&str; 5] = [
    "web_fetch_e2e",
    "web_research_e2e",
    "egress_force_routing_e2e",
    "egress_proxy_e2e",
    "email_mitm_e2e",
];

/// The shared helpers an egress suite may ask a precondition through, each
/// with the knob constant its body reads and the variable that constant names.
///
/// An allowlist, like `microvm::guard::REQUIRE_AWARE`: a helper written
/// tomorrow is refused until someone decides it belongs here.
const KNOB_ROUTED: [(&str, &str, &str); 5] = [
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

fn repo_root() -> PathBuf {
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

/// Every source file of the profile's suites: each `tests/<suite>.rs` and,
/// recursively, every module it includes with `#[path]`. Sorted and without
/// repeats (`web_local/mod.rs` is included by two suites).
fn suite_sources() -> Vec<(PathBuf, String)> {
    let tests = repo_root().join("core").join("tests");
    let mut pending: Vec<PathBuf> = SUITES.iter().map(|s| tests.join(format!("{s}.rs"))).collect();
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
}

/// The cap of 0 on `[SKIP]` rests on this: no suite of the profile prints a
/// `[SKIP]` by hand, and none asks a precondition through a helper that
/// answers to a knob the profile does not set.
#[test]
fn no_egress_suite_can_skip_past_the_knobs_the_profile_sets() {
    let sources = suite_sources();
    // Positive control: the walk found the suites *and* followed `#[path]`.
    for must in ["web_local/mod.rs", "egress_proxy_e2e/fail_closed.rs", "web_fetch_e2e/plaintext_leak.rs"] {
        assert!(
            sources.iter().any(|(file, _)| file.ends_with(must)),
            "the walk did not reach {must}: {:?}",
            sources.iter().map(|(f, _)| f).collect::<Vec<_>>()
        );
    }

    let local = local_skip_helpers(&sources);
    assert!(local.iter().any(|n| n == "serve_or_skip"), "no local helper found: {local:?}");
    let mut aware: Vec<&str> = KNOB_ROUTED.iter().map(|(name, _, _)| *name).collect();
    aware.extend(local.iter().map(String::as_str));

    for (file, src) in &sources {
        // A construct the scanner does not model (a raw string with an odd
        // number of quotes) would blank the rest of the file and read as clean.
        assert!(
            !ends_inside_string_literal(src),
            "{} leaves the scanner inside a string literal, so it saw nothing after it",
            file.display()
        );
        let found = unrouted_skips(src, &aware);
        assert!(
            found.is_empty(),
            "{} can skip in a way the egress profile's knobs do not refuse: {found:?}. Ask the \
             precondition through one of {:?}, which fail a demanded run.",
            file.display(),
            KNOB_ROUTED.map(|(name, _, _)| name)
        );
    }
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

#[test]
fn path_modules_resolves_against_the_including_files_directory() {
    let src = "use x;\n#[path = \"web_local/mod.rs\"]\nmod web_local;\n    #[path = \"a/b.rs\"]\nmod b;\n";
    assert_eq!(
        path_modules(Path::new("/r/core/tests/web_fetch_e2e.rs"), src),
        [PathBuf::from("/r/core/tests/web_local/mod.rs"), PathBuf::from("/r/core/tests/a/b.rs")]
    );
}
