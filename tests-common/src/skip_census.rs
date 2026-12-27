//! Issue 718: every `[SKIP]` line a test prints **by hand**, counted file by
//! file, and held to the count written down here.
//!
//! # What a hand-written `[SKIP]` costs
//!
//! Many suites here are skip-as-pass: without their fixture they print
//! `[SKIP]` and report green. A `KASTELLAN_*_REQUIRE_E2E` knob turns that skip
//! into a failure, but only for a precondition that is asked through a helper
//! which reads the knob (`skip_if_sandbox_unavailable`, `pg_bin_dir_or_skip`,
//! `built_binary_or_skip`, …). A test that writes
//! `eprintln!("[SKIP] bwrap probe failed")` itself reads no knob, so a run
//! that *demanded* the tier still passes without it. It also bypasses
//! [`crate::skip::skip_line`], the one place that gives the line the shape the
//! gate script counts.
//!
//! # What this module does about it
//!
//! It is the first step issue 718 asks for: a ratchet. [`HAND_WRITTEN`] lists
//! every file that still prints a `[SKIP]` by hand, with how many. The test
//! below reads every Rust source of the workspace and fails when
//!
//! * a file prints more of them than its row says, or has no row at all
//!   (a **new** site: ask the precondition through a helper instead), or
//! * a file prints fewer than its row says (a **drained** site: lower the
//!   number, or delete the row, in the same commit).
//!
//! So the table can only shrink, and it is the list of what is left to do.
//!
//! # What it cannot see
//!
//! The scanner is `microvm::guard`'s rule 2: a literal `[SKIP]` inside a print
//! macro (`eprintln!`, `println!`, `writeln!`, …), read across the lines of
//! one invocation. A message built elsewhere and passed in
//! (`let m = "[SKIP] …"; eprintln!("{m}")`) is out of its reach, as that
//! module's header explains. A line under a `REQUIRE-EXEMPT` comment is not
//! counted: that marker is for a test's own opt-in flag, which is not a host
//! precondition.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::gate_script_tests::files_with_extension;
use crate::microvm::guard::{ends_inside_string_literal, unrouted_skips, GateKind};

/// Every file that prints a `[SKIP]` by hand, with how many print macros in
/// it do. Paths are relative to the repository root. Sorted by path.
///
/// ⚠️ **This table only ever shrinks.** Never add a row or raise a number to
/// make the test pass: route the precondition through a helper that reads the
/// tier's knob (see `tests_common::require`). Lower a number, or delete the
/// row, in the commit that drains the file.
///
/// Measured 2026-12-28: 103 print macros in 46 files, after the five suites of
/// the egress family were drained (ten sites). The issue counted 92 in 47 with
/// a `grep` for `eprintln!("[SKIP]`, which misses a macro whose message starts
/// on the next line; it called its own number a floor.
const HAND_WRITTEN: &[(&str, usize)] = &[
    ("core/src/workers/venv_freshness/tests.rs", 1),
    ("core/tests/agent_prompts_e2e.rs", 1),
    ("core/tests/audit_dispatch_e2e.rs", 1),
    ("core/tests/cli_ask_e2e.rs", 1),
    ("core/tests/cli_dispatcher_bad_args_e2e.rs", 12),
    ("core/tests/cli_entities_e2e.rs", 1),
    ("core/tests/cli_memory_l3_run_daemon_e2e.rs", 2),
    ("core/tests/cli_memory_l3_run_e2e.rs", 1),
    ("core/tests/cli_memory_l3py_run_daemon_e2e.rs", 2),
    ("core/tests/cli_relations_show_e2e.rs", 1),
    ("core/tests/embed_broker_spawn_e2e.rs", 1),
    ("core/tests/gliner_relex_e2e.rs", 2),
    ("core/tests/guard_boot_row_e2e.rs", 1),
    ("core/tests/guard_calibrate_cli_e2e.rs", 1),
    ("core/tests/guard_capture_cli_e2e.rs", 2),
    ("core/tests/guard_weights_pin_cli_e2e.rs", 1),
    ("core/tests/injection_guard_e2e.rs", 1),
    ("core/tests/kv_demo_persistent_e2e.rs", 3),
    ("core/tests/mail_daemon_e2e.rs", 2),
    ("core/tests/mail_e2e.rs", 5),
    ("core/tests/matrix_channel_e2e.rs", 1),
    ("core/tests/matrix_live_e2e.rs", 6),
    ("core/tests/observation_replay_cli_e2e.rs", 3),
    ("core/tests/persistent_worker_e2e.rs", 3),
    ("core/tests/python_exec_e2e.rs", 2),
    ("core/tests/scheduler_step_dispatch_e2e.rs", 4),
    ("core/tests/secret_vault_e2e.rs", 7),
    ("core/tests/shell_exec_e2e.rs", 1),
    ("core/tests/supervisor_e2e.rs", 1),
    ("core/tests/worker_lifecycle_idle_timeout_e2e.rs", 7),
    ("sandbox/src/macos_seatbelt/tests.rs", 1),
    ("sandbox/tests/linux_force_routing.rs", 1),
    ("sandbox/tests/linux_smoke.rs", 3),
    ("sandbox/tests/macos_smoke.rs", 4),
    ("sandbox/tests/seatbelt_uds_probe.rs", 2),
    ("supervisor/src/launchd_agents/tests.rs", 1),
    ("supervisor/src/systemd_user/tests.rs", 1),
    ("supervisor/tests/systemd_user_smoke.rs", 1),
    ("supervisor/tests/target_smoke.rs", 2),
    ("tests-common/src/guard_pin.rs", 1),
    ("tests-common/src/microvm/kernel_pin_tests.rs", 1),
    ("workers/prelude/tests/coreutils_smoke.rs", 2),
    ("workers/prelude/tests/landlock_smoke.rs", 3),
    ("workers/prelude/tests/lockdown_exec_smoke.rs", 1),
    ("workers/prelude/tests/seccomp_smoke.rs", 1),
    ("workers/python-exec/tests/real_python.rs", 1),
];

/// Files the scanner cannot read to the end: a construct it does not model (a
/// raw string with an odd number of quotes, a `'"'` char literal) leaves it
/// inside a string literal, and everything after that reads as clean.
///
/// For these the count is not trusted. They are listed so that the blind spot
/// has a name, and the test fails when a file joins or leaves the list.
const UNREADABLE: &[&str] = &[];

/// The 1-based lines of `src` on which a print macro that renders a `[SKIP]`
/// opens. Pure.
pub(crate) fn hand_written_skips(src: &str) -> Vec<usize> {
    // No helper is "allowed" here, so rule 1 reports every skip-shaped call
    // too; those are the per-tier scans' business, not this census's.
    unrouted_skips(src, &[])
        .into_iter()
        .filter(|found| found.kind == GateKind::HandWrittenSkip)
        .map(|found| found.line)
        .collect()
}

/// The member directories a workspace manifest lists, in its order. Pure.
///
/// Reads the `members = [ … ]` array line by line, one quoted path a line,
/// which is how this repository's `Cargo.toml` is written. A manifest written
/// otherwise yields fewer members, and the test's floor on that number fails.
pub(crate) fn workspace_members(manifest: &str) -> Vec<String> {
    manifest
        .lines()
        .map(str::trim)
        .skip_while(|line| !line.starts_with("members = ["))
        .skip(1)
        .take_while(|line| !line.starts_with(']'))
        .filter_map(|line| line.strip_prefix('"')?.split('"').next().map(str::to_string))
        .collect()
}

/// How a file's count differs from its row in the table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Drift {
    /// More print macros render a `[SKIP]` than the table allows (`pinned` is
    /// 0 for a file with no row).
    New { file: String, found: usize, pinned: usize },
    /// Fewer than the table says: the row is out of date.
    Drained { file: String, found: usize, pinned: usize },
}

/// Every difference between what the sources hold (`found`, files with a
/// count above 0 only) and the table (`pinned`), sorted by file. Pure.
pub(crate) fn drift(found: &BTreeMap<String, usize>, pinned: &[(&str, usize)]) -> Vec<Drift> {
    let pinned: BTreeMap<&str, usize> = pinned.iter().copied().collect();
    let mut files: Vec<&str> = found.keys().map(String::as_str).chain(pinned.keys().copied()).collect();
    files.sort_unstable();
    files.dedup();
    files
        .into_iter()
        .filter_map(|file| {
            let found = found.get(file).copied().unwrap_or(0);
            let pinned = pinned.get(file).copied().unwrap_or(0);
            let file = file.to_string();
            match found.cmp(&pinned) {
                std::cmp::Ordering::Greater => Some(Drift::New { file, found, pinned }),
                std::cmp::Ordering::Less => Some(Drift::Drained { file, found, pinned }),
                std::cmp::Ordering::Equal => None,
            }
        })
        .collect()
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("tests-common has a parent").to_path_buf()
}

/// What the workspace's sources hold today.
#[derive(Default)]
struct Census {
    /// Rust files read.
    files: usize,
    /// Workspace members walked.
    members: usize,
    /// Files with at least one hand-written `[SKIP]`, by path from the root,
    /// each with the lines its print macros open on.
    hand_written: BTreeMap<String, Vec<usize>>,
    /// Files that leave the scanner inside a string literal.
    unreadable: Vec<String>,
}

impl Census {
    /// Count one source file, named by its path from the root. Pure, so the
    /// two things it records can be tested on text no real file holds: the
    /// tree has no unreadable file today, and a recorder nothing exercises
    /// could stop recording unseen.
    fn add(&mut self, name: String, src: &str) {
        self.files += 1;
        if ends_inside_string_literal(src) {
            self.unreadable.push(name.clone());
        }
        let lines = hand_written_skips(src);
        if !lines.is_empty() {
            self.hand_written.insert(name, lines);
        }
    }
}

/// Read every `.rs` file of every workspace member.
fn census() -> Census {
    let root = repo_root();
    let manifest = std::fs::read_to_string(root.join("Cargo.toml")).expect("the workspace manifest");
    let members = workspace_members(&manifest);
    let mut census = Census { members: members.len(), ..Census::default() };
    for member in &members {
        for file in files_with_extension(&root.join(member), "rs") {
            // A member's own build output, should one ever sit inside it.
            if file.components().any(|part| part.as_os_str() == "target") {
                continue;
            }
            let src = std::fs::read_to_string(&file)
                .unwrap_or_else(|e| panic!("cannot read {}: {e}", file.display()));
            let name = file.strip_prefix(&root).expect("under the root").to_string_lossy().into_owned();
            census.add(name, &src);
        }
    }
    census
}

/// The ratchet itself.
#[test]
fn no_file_prints_more_skips_by_hand_than_the_table_allows() {
    let census = census();
    // Positive controls: a walk that found nothing would pass everything below.
    assert!(census.members >= 27, "only {} workspace members parsed", census.members);
    assert!(census.files >= 800, "only {} Rust files read: the walk is short", census.files);

    let counts: BTreeMap<String, usize> =
        census.hand_written.iter().map(|(file, lines)| (file.clone(), lines.len())).collect();
    let found = drift(&counts, HAND_WRITTEN);
    // A new site is reported with the lines to look at, since the table holds
    // counts only.
    let new: Vec<String> = found
        .iter()
        .filter_map(|d| match d {
            Drift::New { file, found, pinned } => Some(format!(
                "{file}: {found} found, {pinned} allowed, at lines {:?}",
                census.hand_written[file]
            )),
            Drift::Drained { .. } => None,
        })
        .collect();
    assert!(
        new.is_empty(),
        "a `[SKIP]` is printed by hand where the table does not allow it: {new:#?}\n\
         A line written by hand reads no REQUIRE knob, so a run that demanded the tier still \
         passes without it. Ask the precondition through a helper that reads the tier's knob \
         (`skip_if_sandbox_unavailable`, `built_binary_or_skip`, `pg_bin_dir_or_skip`, …) or \
         through `RequireKnob::report_unmet`. Do not add to HAND_WRITTEN."
    );
    let drained: Vec<&Drift> = found.iter().filter(|d| matches!(d, Drift::Drained { .. })).collect();
    assert!(
        drained.is_empty(),
        "HAND_WRITTEN is out of date, these files print fewer `[SKIP]`s by hand than their rows \
         say: {drained:#?}\nLower the number, or delete the row when it reaches 0, in this commit."
    );
}

/// The table is sorted, names each file once, and holds no row of 0: a row
/// that allows nothing is a row someone forgot to delete.
#[test]
fn the_table_is_sorted_and_holds_no_empty_row() {
    for pair in HAND_WRITTEN.windows(2) {
        assert!(pair[0].0 < pair[1].0, "HAND_WRITTEN is not sorted at {:?}", pair[1].0);
    }
    for (file, count) in HAND_WRITTEN {
        assert!(*count > 0, "{file} has a row of 0: delete it");
    }
}

/// The files the scanner cannot read to the end are exactly the listed ones.
#[test]
fn the_files_the_scanner_cannot_read_are_the_listed_ones() {
    let census = census();
    assert_eq!(
        census.unreadable, UNREADABLE,
        "the scanner is left inside a string literal by another set of files than UNREADABLE \
         lists. For a file that joined: its count of hand-written `[SKIP]`s is not trusted \
         after the construct that confuses the scanner (a raw string, a `'\"'`), so rewrite \
         that construct if it is cheap, else list the file. For one that left: delete its row."
    );
}

#[test]
fn hand_written_skips_finds_the_print_macro_and_not_the_mention() {
    let src = "fn t() {\n    if probe().is_err() {\n        eprintln!(\"[SKIP] bwrap probe failed\");\n        \
               return;\n    }\n    assert!(!out.contains(\"[SKIP]\"));\n    // a [SKIP] in a comment\n    \
               let Some(p) = built_binary_or_skip(\"x\") else { return };\n    eprintln!(\n        \
               \"\\n[SKIP] split over lines {}\\n\",\n        1\n    );\n}\n";
    assert_eq!(hand_written_skips(src), [3, 9]);
}

#[test]
fn an_exempt_marker_takes_a_line_out_of_the_count() {
    let src = "fn t() {\n    // REQUIRE-EXEMPT: the test's own opt-in flag.\n    if off() {\n        \
               eprintln!(\"[SKIP] FLAG unset\");\n    }\n}\n";
    assert!(hand_written_skips(src).is_empty());
}

/// What [`Census::add`] records for a file: that it was read, the lines of its
/// hand-written `[SKIP]`s, and whether the scanner could read it to the end.
#[test]
fn the_census_records_a_files_skips_and_whether_it_could_be_read() {
    let mut census = Census::default();
    census.add("clean.rs".into(), "fn t() {\n    assert!(true);\n}\n");
    census.add("by_hand.rs".into(), "fn t() {\n    eprintln!(\"[SKIP] no fixture\");\n}\n");
    census.add("open.rs".into(), "fn t() {\n    let a = \"never closed;\n}\n");
    assert_eq!(census.files, 3);
    assert_eq!(census.hand_written, BTreeMap::from([("by_hand.rs".to_string(), vec![2])]));
    assert_eq!(census.unreadable, ["open.rs"]);
}

#[test]
fn workspace_members_reads_the_array_and_stops_at_its_end() {
    // The arrays before and after it hold a quoted path a line too: a reader
    // that began at the top, or ran past the first `]`, would take one for a
    // member.
    let manifest = "[workspace]\nresolver = \"2\"\ndefault-members = [\n    \"only-this\",\n]\n\
                    members = [\n    \"core\",\n    \"workers/mail\",\n]\n\
                    exclude = [\n    \"scratch\",\n]\n\n[workspace.package]\nversion = \"0.2.0\"\n";
    assert_eq!(workspace_members(manifest), ["core", "workers/mail"]);
    assert!(workspace_members("[package]\nname = \"x\"\n").is_empty());
}

#[test]
fn drift_tells_a_new_site_from_a_drained_one() {
    let found: BTreeMap<String, usize> =
        [("a.rs", 2), ("b.rs", 1), ("d.rs", 3)].map(|(f, n)| (f.to_string(), n)).into();
    let pinned = [("a.rs", 2), ("b.rs", 3), ("c.rs", 1)];
    assert_eq!(
        drift(&found, &pinned),
        [
            Drift::Drained { file: "b.rs".into(), found: 1, pinned: 3 },
            Drift::Drained { file: "c.rs".into(), found: 0, pinned: 1 },
            Drift::New { file: "d.rs".into(), found: 3, pinned: 0 },
        ]
    );
    assert!(drift(&found, &[("a.rs", 2), ("b.rs", 1), ("d.rs", 3)]).is_empty());
}
