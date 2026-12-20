//! The two worker `install.sh` scripts against the share root the daemon
//! resolves (issue #976).
//!
//! Both scripts once took their root from `$KASTELLAN_DATA_DIR`. The
//! installed env sets that variable to the Postgres cluster, so an operator
//! with that env in their shell staged the weights or the venv inside the
//! cluster dir, where neither the daemon nor the tests look. The Rust and
//! Python resolver tests stay green if a script goes back to it; this scan
//! does not.

use std::path::Path;

use kastellan_core::install::plan::assets_dir_for;

use crate::gliner_e2e::workspace_root;
use crate::microvm::script_scan::code_body;

const SCRIPTS: [&str; 2] = [
    "scripts/workers/gliner-relex/install.sh",
    "scripts/workers/browser-driver/install.sh",
];

/// What is wrong with a script's root, or `None`. Pure, so the control below
/// can feed it a planted violation. Comments are stripped first: both scripts
/// name the variable in one to say why they do not read it.
fn root_problem(source: &str) -> Option<String> {
    let code = code_body(source);
    if code.contains("KASTELLAN_DATA_DIR") {
        return Some("reads KASTELLAN_DATA_DIR, which names the Postgres cluster".to_string());
    }
    // The shell spelling of `assets_dir_for`, so a moved share root fails here.
    let want = format!("SHARE_DIR=\"{}\"", assets_dir_for(Path::new("$HOME")).display());
    (!code.contains(&want)).then(|| format!("has no `{want}` line"))
}

#[test]
fn install_scripts_take_their_root_from_home_not_the_cluster_variable() {
    for script in SCRIPTS {
        let path = workspace_root().join(script);
        let source = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
        assert_eq!(root_problem(&source), None, "{script}");
    }
}

/// The gliner script builds and downloads where the daemon looks when only
/// `KASTELLAN_GLINER_RELEX_ENABLE=1` is set (issue #1081). The expected paths
/// come from the production resolver, so moving either side alone fails here.
#[test]
fn the_gliner_script_writes_the_paths_the_daemon_defaults_to() {
    use kastellan_core::workers::gliner_relex::resolve_env;

    let path = workspace_root().join(SCRIPTS[0]);
    let source = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
    // Continuation lines joined, so a command reads as one line whatever its
    // indentation.
    let code: String = code_body(&source).split("\\\n").map(str::trim_start).collect();
    let share = assets_dir_for(Path::new("$HOME"));
    // A default path, spelled the way the script spells it.
    let spelled =
        |p: &Path| format!("\"$SHARE_DIR/{}\"", p.strip_prefix(&share).unwrap().display());

    for (model, snapshot) in [
        ("knowledgator/gliner-relex-multi-v1.0", "multi-v1.0"),
        ("knowledgator/gliner-relex-large-v0.5", "large-v0.5"),
    ] {
        let env = resolve_env(
            |k| match k {
                "KASTELLAN_GLINER_RELEX_ENABLE" => Some("1".into()),
                "KASTELLAN_GLINER_RELEX_MODEL" => Some(model.into()),
                "HOME" => Some("$HOME".into()),
                _ => None,
            },
            |_| true,
            |_| true,
        )
        .expect("the defaults resolve");
        assert!(env.weights_dir.ends_with(snapshot));
        // The daemon's override wins in the script too, so the venv it runs is
        // the one the script stamps (issue 1092).
        let venv_default = spelled(&env.venv_dir);
        let venv_default = venv_default.trim_matches('"');
        for want in [
            format!("VENV_DIR=\"${{KASTELLAN_GLINER_RELEX_VENV_DIR:-{venv_default}}}\""),
            "UV_PROJECT_ENVIRONMENT=\"$VENV_DIR\"".to_string(),
            // Without these the jail cannot import the worker, or a re-run
            // keeps the old copy of its code.
            "--no-editable --reinstall-package kastellan-worker-gliner-relex".to_string(),
            format!("WEIGHTS_DIR={}", spelled(env.weights_dir.parent().unwrap())),
            // One string, so swapping two models' targets fails too.
            format!("download {model} --local-dir \"$WEIGHTS_DIR/{snapshot}\""),
        ] {
            assert!(code.contains(&want), "install.sh has no `{want}`");
        }
    }
}

#[test]
fn the_scan_names_a_planted_violation() {
    let good = "# Not $KASTELLAN_DATA_DIR (#976).\nSHARE_DIR=\"$HOME/.local/share/kastellan\"\n";
    assert_eq!(root_problem(good), None);

    let reads_it = format!("{good}DATA_DIR=\"${{KASTELLAN_DATA_DIR:-$SHARE_DIR}}\"\n");
    assert!(root_problem(&reads_it).is_some_and(|p| p.contains("reads KASTELLAN_DATA_DIR")));

    let other_root = "SHARE_DIR=\"$HOME/.kastellan\"\n";
    assert!(root_problem(other_root).is_some_and(|p| p.contains("has no `SHARE_DIR=")));
}

/// Run the real `stamp-venv-source.sh` with `args`; its exit status.
fn stamp_script(args: &[&std::ffi::OsStr]) -> std::process::ExitStatus {
    let out = std::process::Command::new("bash")
        .arg(workspace_root().join("scripts/workers/stamp-venv-source.sh"))
        .args(args)
        .output()
        .unwrap();
    if !out.status.success() {
        eprintln!("{}", String::from_utf8_lossy(&out.stderr));
    }
    out.status
}

/// The stamp the shell writes is the one the daemon reads (issue 1087): run the
/// real `stamp-venv-source.sh` on a temp worker, then the real
/// [`venv_freshness::check`](kastellan_core::workers::venv_freshness::check).
#[test]
fn a_venv_stamped_by_the_script_reads_fresh_until_its_checkout_changes() {
    use kastellan_core::workers::venv_freshness::{check, Freshness};

    let tmp = crate::temp::unique_temp_root("stamp");
    let worker = tmp.join("worker");
    let venv = tmp.join("venv");
    std::fs::create_dir_all(worker.join("src/pkg/__pycache__")).unwrap();
    std::fs::write(worker.join("src/pkg/server.py"), "v1\n").unwrap();
    std::fs::write(worker.join("src/pkg/__pycache__/server.pyc"), "bc1").unwrap();
    std::fs::write(worker.join("uv.lock"), "lock\n").unwrap();
    std::fs::create_dir_all(&venv).unwrap();

    let snapshot = || {
        stamp_script(&[
            "snapshot".as_ref(),
            worker.as_os_str(),
            venv.as_os_str(),
            "src".as_ref(),
            "uv.lock".as_ref(),
        ])
    };
    let commit = || stamp_script(&["commit".as_ref(), venv.as_os_str()]);
    let stamp = || assert!(snapshot().success() && commit().success());

    stamp();
    assert_eq!(check(&venv), Freshness::Fresh);
    // A test run rewriting bytecode is not a change to the sources.
    std::fs::write(worker.join("src/pkg/__pycache__/server.pyc"), "bc2").unwrap();
    assert_eq!(check(&venv), Freshness::Fresh);

    std::fs::write(worker.join("src/pkg/server.py"), "v2\n").unwrap();
    std::fs::write(worker.join("uv.lock"), "lock2\n").unwrap();
    let stale = vec![Path::new("src/pkg/server.py").to_path_buf(), Path::new("uv.lock").into()];
    match check(&venv) {
        Freshness::Stale { differing, .. } => assert_eq!(differing, stale),
        other => panic!("expected Stale, got {other:?}"),
    }

    // A rejected snapshot (a nested input, a missing one) and a commit with
    // nothing staged all fail and leave the stamp as it was.
    for bad in ["src/pkg", "nope"] {
        let args = ["snapshot".as_ref(), worker.as_os_str(), venv.as_os_str(), bad.as_ref()];
        let status = stamp_script(&args);
        assert_eq!(status.code(), Some(2), "snapshot of {bad}");
    }
    assert_eq!(commit().code(), Some(2));
    assert!(matches!(check(&venv), Freshness::Stale { .. }));

    // The snapshot is what gets committed: a checkout edited mid-build (after
    // the snapshot) reads as stale, never as fresh.
    assert!(snapshot().success());
    std::fs::write(worker.join("src/pkg/server.py"), "v3\n").unwrap();
    assert!(commit().success());
    match check(&venv) {
        Freshness::Stale { differing, .. } => {
            assert_eq!(differing, vec![Path::new("src/pkg/server.py").to_path_buf()])
        }
        other => panic!("expected Stale, got {other:?}"),
    }

    // Re-running the install (here: its stamp steps) is the fix the refusal names.
    stamp();
    assert_eq!(check(&venv), Freshness::Fresh);
    let _ = std::fs::remove_dir_all(&tmp);
}

/// Each `install.sh` snapshots the inputs listed here before building the
/// daemon's venv from them, and commits the stamp after the build (issue 1087).
#[test]
fn each_install_script_snapshots_before_building_and_stamps_after() {
    for (script, inputs, built_by) in [
        (SCRIPTS[0], "src pyproject.toml uv.lock", "--no-editable"),
        (SCRIPTS[1], "src pyproject.toml requirements.lock", "--require-hashes"),
    ] {
        let path = workspace_root().join(script);
        let source = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()));
        let code: String = code_body(&source).split("\\\n").map(str::trim_start).collect();
        let find = |needle: &str| {
            code.find(needle).unwrap_or_else(|| panic!("{script} has no `{needle}`"))
        };
        let snapshot = find(&format!(
            "stamp-venv-source.sh\" snapshot \"$WORKER_DIR\" \"$VENV_DIR\" {inputs}"
        ));
        let build = find(built_by);
        let commit = find("stamp-venv-source.sh\" commit \"$VENV_DIR\"");
        assert!(snapshot < build, "{script} must snapshot the inputs before the build");
        assert!(build < commit, "{script} must commit the stamp after the build");
    }
}
