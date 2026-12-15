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

#[test]
fn the_scan_names_a_planted_violation() {
    let good = "# Not $KASTELLAN_DATA_DIR (#976).\nSHARE_DIR=\"$HOME/.local/share/kastellan\"\n";
    assert_eq!(root_problem(good), None);

    let reads_it = format!("{good}DATA_DIR=\"${{KASTELLAN_DATA_DIR:-$SHARE_DIR}}\"\n");
    assert!(root_problem(&reads_it).is_some_and(|p| p.contains("reads KASTELLAN_DATA_DIR")));

    let other_root = "SHARE_DIR=\"$HOME/.kastellan\"\n";
    assert!(root_problem(other_root).is_some_and(|p| p.contains("has no `SHARE_DIR=")));
}
