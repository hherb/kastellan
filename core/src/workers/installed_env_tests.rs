//! The installed `kastellan.env` against the venv resolvers (issue #976).
//!
//! `KASTELLAN_DATA_DIR` names the Postgres cluster (`…/kastellan/pg/data`).
//! The gliner-relex and browser-driver resolvers once also read it as the
//! share root, so under the installed env they looked for their venvs inside
//! the cluster dir, where no install script puts them. These tests render the
//! env file the real installer writes and check that both resolvers land
//! under the installer's `assets_dir`.
//!
//! That is where the two `scripts/workers/*/install.sh` scripts put them, so
//! the worker's `*_ENABLE=1` is the only key an operator sets (issue #1081).
//! `kastellan-tests-common` (`worker_install_script_tests.rs`) pins both
//! scripts' share root, and the gliner script's exact venv and weights paths.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use kastellan_supervisor::env_file::parse_env_file;

use crate::install::plan::{parse_install_args, render_env_file, resolve_layout, Layout};
use crate::workers::{browser_driver, gliner_relex};

/// The installed env for a test home, read with the supervisor's own parser,
/// plus the given extra keys and `HOME`. `HOME` is in neither the env file
/// nor the service spec: the daemon inherits it from the systemd `--user`
/// manager or launchd.
fn installed_env(layout: &Layout, extra: &[(&str, &str)]) -> HashMap<String, String> {
    let args = parse_install_args(&[]).expect("the default install args parse");
    let mut env: HashMap<String, String> =
        parse_env_file(&render_env_file(&args, layout)).into_iter().collect();
    // The premise of every test here. Without the cluster path in the env,
    // a resolver that read it again would still pass.
    assert_eq!(env.get("KASTELLAN_DATA_DIR"), Some(&layout.data_dir.display().to_string()));
    env.insert("HOME".into(), layout.home.display().to_string());
    for (k, v) in extra {
        env.insert((*k).into(), (*v).into());
    }
    env
}

fn test_layout() -> Layout {
    resolve_layout(Path::new("/home/u"), "u")
}

#[test]
fn the_installed_env_still_names_the_cluster_as_data_dir() {
    // `installed_env` asserts the variable is the cluster dir. This is the
    // other half of the premise: the cluster dir is not the share root.
    let layout = test_layout();
    installed_env(&layout, &[]);
    assert_ne!(layout.data_dir, layout.assets_dir);
}

#[test]
fn gliner_relex_resolves_under_the_installers_share_root_with_only_enable_set() {
    let layout = test_layout();
    let env = installed_env(&layout, &[("KASTELLAN_GLINER_RELEX_ENABLE", "1")]);
    let got = gliner_relex::resolve_env(|k| env.get(k).cloned(), |_| true, |_| true)
        .expect("resolves with every path present");
    assert_eq!(got.venv_dir, layout.assets_dir.join("workers/gliner-relex/.venv"));
    assert_eq!(
        got.weights_dir,
        layout.assets_dir.join("workers/gliner-relex/weights/multi-v1.0")
    );
}

#[test]
fn browser_driver_resolves_its_venv_under_the_installers_share_root() {
    let layout = test_layout();
    let env = installed_env(&layout, &[("KASTELLAN_BROWSER_DRIVER_ENABLE", "1")]);
    let got = browser_driver::resolve_env(
        |k| env.get(k).cloned(),
        |_| true,
        |_| true,
        |_: &Path| None::<PathBuf>,
        |_: &Path| None::<PathBuf>,
        |_: &Path| Vec::<PathBuf>::new(),
    )
    .expect("resolves with every path present");
    assert_eq!(got.venv_dir, layout.assets_dir.join("workers/browser-driver/.venv"));
}
