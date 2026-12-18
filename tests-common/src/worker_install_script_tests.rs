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
        for want in [
            format!("VENV_DIR={}", spelled(&env.venv_dir)),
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
