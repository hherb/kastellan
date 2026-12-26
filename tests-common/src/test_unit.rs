//! A unit that a test installs must not belong to the production target
//! (issue 548).
//!
//! The fixtures build their units from the **production** specs
//! (`postgres_service_spec`, `core_service_spec`), so that a test runs what
//! an install runs. Both specs say `part_of: Some("kastellan")`. On systemd
//! that becomes `PartOf=kastellan.target` and `WantedBy=kastellan.target`,
//! and `install` enables the unit. A test unit carried all of it along:
//!
//! - a restart of the real `kastellan.target` (every deploy on a host that
//!   is also the development host) stopped the Postgres of a test that was
//!   running at that moment; and
//! - a unit left behind by a hard-killed run (no `Drop` runs) stayed linked
//!   into `kastellan.target.wants/`, so the production target started it at
//!   every deploy and every boot. Seen on 2026-12-26: six test Postgres
//!   servers came up with the live daemon.
//!
//! [`detached`] cuts that tie, and every fixture that starts from a
//! production spec passes it through here.
//!
//! It does **not** end the residue itself. A unit left by a killed run is
//! still enabled, now under `default.target` (as a spec without `part_of`
//! always was), and starts at the next login until someone removes it. That
//! half is still issue 548.
//!
//! launchd has no targets and ignores `part_of`, so nothing changes on
//! macOS.

use kastellan_supervisor::ServiceSpec;

/// `spec` without its tie to a target bundle.
///
/// Call it on a production spec **before** renaming it for a test: the
/// result has no `PartOf=` line, and its `WantedBy=` is `default.target`.
pub fn detached(mut spec: ServiceSpec) -> ServiceSpec {
    spec.part_of = None;
    spec
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use kastellan_supervisor::specs::{
        core_service_spec, postgres_service_spec, KASTELLAN_TARGET_NAME,
    };

    use super::*;

    /// The production target's unit name, as a unit file spells it.
    fn production_target() -> String {
        format!("{KASTELLAN_TARGET_NAME}.target")
    }

    /// The two production specs the fixtures start from.
    fn production_specs() -> Vec<ServiceSpec> {
        vec![
            postgres_service_spec(Path::new("/x/postgres"), Path::new("/x/data"), Path::new("/x/log")),
            core_service_spec(Path::new("/x/kastellan"), Path::new("/x/log")),
        ]
    }

    /// Whether the unit file systemd would get for `spec` names the
    /// production target anywhere (`PartOf=`, `WantedBy=`).
    #[cfg(target_os = "linux")]
    fn unit_names_production_target(spec: &ServiceSpec) -> bool {
        kastellan_supervisor::systemd_user::build_unit_file(spec).contains(&production_target())
    }

    /// The control and the claim in one: a production spec **does** belong
    /// to the production target (or the second half would pass on nothing),
    /// and a detached one does not.
    #[test]
    fn a_detached_production_spec_no_longer_belongs_to_the_production_target() {
        for spec in production_specs() {
            assert_eq!(
                spec.part_of.as_deref(),
                Some(KASTELLAN_TARGET_NAME),
                "{}: the production spec is expected to be part of the target",
                spec.name,
            );
            #[cfg(target_os = "linux")]
            assert!(unit_names_production_target(&spec), "{}", spec.name);

            let name = spec.name.clone();
            let spec = detached(spec);
            assert_eq!(spec.part_of, None, "{name}");
            #[cfg(target_os = "linux")]
            assert!(
                !unit_names_production_target(&spec),
                "{name}: a detached unit must not name {} at all",
                production_target(),
            );
        }
    }

    /// Detaching changes the tie and nothing else: a test still runs the
    /// program, arguments, environment and restart policy an install runs.
    #[test]
    fn detaching_changes_nothing_but_the_tie() {
        for spec in production_specs() {
            let mut expected = spec.clone();
            expected.part_of = None;
            assert_eq!(
                serde_json::to_value(detached(spec)).expect("spec to JSON"),
                serde_json::to_value(expected).expect("spec to JSON"),
            );
        }
    }

    /// The per-test Postgres cluster's unit ([`crate::pg`]).
    #[test]
    fn the_postgres_fixtures_unit_is_detached() {
        let spec = crate::pg::service_spec(
            Path::new("/x/postgres"),
            Path::new("/x/data"),
            Path::new("/x/log"),
            "kastellan-sched-test-pg-x",
        );
        assert_eq!(spec.part_of, None);
        assert_eq!(spec.name, "kastellan-sched-test-pg-x");
    }

    /// The test daemon's unit ([`crate::daemon::DaemonSpec`]).
    #[test]
    fn the_daemon_fixtures_unit_is_detached() {
        let daemon = crate::daemon::DaemonSpec::new(
            "detached",
            Path::new("/x/data"),
            crate::daemon::LlmEndpoint::Base("http://127.0.0.1:9".into()),
        );
        let spec = daemon.service_spec(Path::new("/x/kastellan"), Path::new("/x/log"), Path::new("/x/state"));
        assert_eq!(spec.part_of, None);
    }

    /// No test code builds a unit from a production spec without detaching
    /// it: every line that calls one of the two builders, in a test
    /// directory or in this crate, also calls [`detached`].
    ///
    /// A text scan, so it holds only what it can read: a call split over
    /// two lines, or a spec built by hand with `part_of: Some(..)` naming
    /// the production target, passes it.
    #[test]
    fn every_test_fixture_that_starts_from_a_production_spec_detaches_it() {
        let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("workspace root");
        let mut files = Vec::new();
        for dir in ["tests-common/src", "core/tests", "supervisor/tests", "db/tests"] {
            rust_files(&workspace.join(dir), &mut files);
        }
        assert!(files.len() > 100, "the scan found {} files: wrong directory?", files.len());

        let mut calls = 0;
        let mut bare = Vec::new();
        for file in files {
            // This file's own tests call the builders bare, as the control.
            if file.ends_with("tests-common/src/test_unit.rs") {
                continue;
            }
            let text = std::fs::read_to_string(&file).expect("read a source file");
            for (number, line) in text.lines().enumerate() {
                let code = line.trim_start();
                let is_call = ["core_service_spec(", "postgres_service_spec("]
                    .iter()
                    .any(|builder| code.contains(builder));
                if !is_call || code.starts_with("//") {
                    continue;
                }
                calls += 1;
                if !code.contains("detached(") {
                    bare.push(format!("{}:{}: {code}", file.display(), number + 1));
                }
            }
        }
        assert!(calls >= 3, "the scan found {calls} calls of the builders; three fixtures make one");
        assert!(bare.is_empty(), "built from a production spec and not detached:\n{}", bare.join("\n"));
    }

    /// Every `.rs` file under `dir`, at any depth.
    fn rust_files(dir: &Path, into: &mut Vec<std::path::PathBuf>) {
        for entry in std::fs::read_dir(dir).expect("read a source directory") {
            let path = entry.expect("directory entry").path();
            if path.is_dir() {
                rust_files(&path, into);
            } else if path.extension().is_some_and(|ext| ext == "rs") {
                into.push(path);
            }
        }
    }
}
