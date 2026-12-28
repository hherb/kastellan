//! Every gate run keeps a log file of its own.
//!
//! The gate's promise is that the WHOLE log of a run is kept, so a verdict can
//! be audited afterwards. The log's name used to be the profile plus a
//! timestamp with one-second resolution, and the script opens its log with
//! `: > "$LOG"`, which empties a file that is already there. Two runs of one
//! profile that started in the same second therefore shared one file: the
//! second run emptied the first run's log and both wrote into it.
//!
//! That is not a thought experiment. It was found while running the negative
//! controls for issue 718: two `browser` runs were started together, both
//! printed `==> log : …-094703.log`, and the file held only one of them.
//!
//! The fix is the process id in the name (`…-<stamp>-<pid>.log`). Two runs
//! that are alive at the same moment cannot have the same process id.
//!
//! How the test makes "the same second" happen on purpose: a fake `date` goes
//! on `PATH` beside the fake `cargo` (see `run.rs`) and always prints the same
//! stamp, so no sleeping and no race is needed.

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use super::run::{describe, healthy_log_for, run_gate_with, GateEdits, PROFILE};

/// The stamp the fake `date` prints, whatever format it is asked for.
const FROZEN_STAMP: &str = "20260101-000000";

/// A throwaway `$HOME` that BOTH runs of a test share, so their logs land in
/// one directory, as they do for a real operator. Removed on drop.
struct SharedHome(PathBuf);

impl SharedHome {
    fn new(tag: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        let root = std::env::temp_dir().join(format!(
            "kastellan-gate-home-{tag}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&root).unwrap_or_else(|e| panic!("create {}: {e}", root.display()));
        Self(root)
    }

    /// The text of every file in the gate's log directory, sorted by name.
    fn logs(&self) -> Vec<(String, String)> {
        let dir = self.0.join(".local/state/kastellan/gate-logs");
        let mut logs: Vec<(String, String)> = std::fs::read_dir(&dir)
            .unwrap_or_else(|e| panic!("read {}: {e}", dir.display()))
            .map(|entry| {
                let path = entry.expect("read a log dir entry").path();
                let name = path.file_name().unwrap().to_string_lossy().into_owned();
                let text = std::fs::read_to_string(&path)
                    .unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
                (name, text)
            })
            .collect();
        logs.sort();
        logs
    }
}

impl Drop for SharedHome {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// One healthy gate run in `home`, at the frozen second. `marker` is an extra
/// line in the test log, so the run that wrote a log file can be told apart.
fn run_at_the_frozen_second(home: &SharedHome, tag: &str, marker: &str) {
    let date = format!("echo {FROZEN_STAMP}");
    let home_dir = home.0.to_string_lossy().into_owned();
    let edits = GateEdits {
        tools: &[("date", &date)],
        // Applied after the harness's own throwaway `HOME`, so it wins.
        env: &[("HOME", &home_dir)],
        ..GateEdits::default()
    };
    let log = format!("{marker}\n{}", healthy_log_for(PROFILE));
    let out = run_gate_with(PROFILE, tag, &log, 0, &edits);
    assert_eq!(out.status.code(), Some(0), "a healthy run must pass:\n{}", describe(&out));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains(FROZEN_STAMP),
        "the fake `date` was not used, so this test froze nothing:\n{}",
        describe(&out)
    );
}

#[test]
fn two_runs_started_in_the_same_second_keep_a_log_each() {
    let home = SharedHome::new("same-second");
    run_at_the_frozen_second(&home, "same-second-1", "marker of the first run");
    run_at_the_frozen_second(&home, "same-second-2", "marker of the second run");

    let logs = home.logs();
    assert_eq!(
        logs.len(),
        2,
        "two runs must leave two log files, found: {:?}",
        logs.iter().map(|(name, _)| name).collect::<Vec<_>>()
    );
    for marker in ["marker of the first run", "marker of the second run"] {
        let holders = logs.iter().filter(|(_, text)| text.contains(marker)).count();
        assert_eq!(holders, 1, "exactly one log must hold `{marker}`");
    }
}

#[test]
fn the_log_is_named_for_its_profile_second_and_process() {
    let home = SharedHome::new("log-name");
    run_at_the_frozen_second(&home, "log-name", "marker");

    let logs = home.logs();
    assert_eq!(logs.len(), 1, "one run, one log");
    let name = &logs[0].0;
    let prefix = format!("e2e-gate-{PROFILE}-{FROZEN_STAMP}-");
    let pid = name
        .strip_prefix(&prefix)
        .and_then(|rest| rest.strip_suffix(".log"))
        .unwrap_or_else(|| panic!("log name `{name}` is not `{prefix}<pid>.log`"));
    assert!(
        !pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit()),
        "the part after the stamp must be a process id, got `{pid}` in `{name}`"
    );
}
