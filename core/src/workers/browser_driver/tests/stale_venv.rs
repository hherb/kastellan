//! The manifest refuses a venv built from other sources than its checkout holds
//! now (issue 1087). The stamp logic itself is tested in
//! `workers/venv_freshness/tests.rs`; gliner-relex's twin of this test is in
//! `gliner_relex/tests/stale_venv.rs`.

use crate::worker_manifest::{Resolution, ResolveCtx, WorkerManifest};
use crate::workers::browser_driver::BrowserDriverManifest;
use crate::workers::venv_freshness::{SOURCE_FILE, STAMP_DIR, TREE_DIR};
use std::path::Path;

#[test]
fn manifest_refuses_a_stale_venv() {
    let tmp = tempfile::tempdir().unwrap();
    let worker = tmp.path().join("worker");
    let venv = tmp.path().join("venv");
    for (root, body) in [(&worker, "v2\n"), (&venv.join(STAMP_DIR).join(TREE_DIR), "v1\n")] {
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/render.py"), body).unwrap();
    }
    std::fs::write(venv.join(STAMP_DIR).join(SOURCE_FILE), format!("{}\n", worker.display()))
        .unwrap();

    let venv_s = venv.display().to_string();
    let get_env = move |k: &str| match k {
        "KASTELLAN_BROWSER_DRIVER_ENABLE" => Some("1".to_string()),
        "KASTELLAN_BROWSER_DRIVER_VENV_DIR" => Some(venv_s.clone()),
        _ => None,
    };
    let c = ResolveCtx {
        get_env: &get_env,
        exists: &|_p: &Path| true,
        is_dir: &|_p| false,
        exe_dir: None,
        canonicalize: &|_p| None,
        allowlist: &|_t| Vec::new(),
    };
    match BrowserDriverManifest.resolve(&c) {
        Resolution::Misconfigured { detail } => {
            assert!(detail.contains("venv is stale: src/render.py changed"), "{detail}");
            assert!(detail.contains("scripts/workers/browser-driver/install.sh"), "{detail}");
        }
        _ => panic!("expected Misconfigured for a stale venv"),
    }
}
