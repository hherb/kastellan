//! The manifest against an installed venv's build stamp (issue 1087): a stale
//! venv is refused, one whose checkout is gone still registers. The stamp
//! logic itself is tested in `workers/venv_freshness/tests.rs`.

use super::*;
use crate::workers::venv_freshness::{SOURCE_FILE, STAMP_DIR, TREE_DIR};

/// A temp checkout worker dir and a venv stamped from it, plus the manifest's
/// verdict on that venv. `edit` runs on the checkout after stamping.
fn resolve_stamped(edit: impl FnOnce(&Path)) -> Resolution {
    let tmp = tempfile::tempdir().unwrap();
    let worker = tmp.path().join("worker");
    let venv = tmp.path().join("venv");
    for root in [worker.clone(), venv.join(STAMP_DIR).join(TREE_DIR)] {
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::write(root.join("src/server.py"), "v1\n").unwrap();
    }
    std::fs::write(venv.join(STAMP_DIR).join(SOURCE_FILE), format!("{}\n", worker.display()))
        .unwrap();
    edit(&worker);

    let venv_s = venv.display().to_string();
    let shim = venv.join("bin/kastellan-worker-gliner-relex");
    let get_env = move |k: &str| match k {
        "KASTELLAN_GLINER_RELEX_ENABLE" => Some("1".to_string()),
        "KASTELLAN_GLINER_RELEX_WEIGHTS_DIR" => Some("/weights".to_string()),
        "KASTELLAN_GLINER_RELEX_VENV_DIR" => Some(venv_s.clone()),
        _ => None,
    };
    let is_dir = |p: &Path| p == Path::new("/weights");
    let exists = move |p: &Path| p == shim;
    GlinerRelexManifest.resolve(&gliner_ctx(&get_env, &is_dir, &exists))
}

#[test]
fn manifest_refuses_a_venv_built_from_other_sources_than_its_checkout() {
    match resolve_stamped(|w| std::fs::write(w.join("src/server.py"), "v2\n").unwrap()) {
        Resolution::Misconfigured { detail } => {
            assert!(detail.contains("venv is stale: src/server.py changed"), "{detail}");
            assert!(detail.contains("scripts/workers/gliner-relex/install.sh"), "{detail}");
        }
        _ => panic!("expected Misconfigured for a stale venv"),
    }
}

#[test]
fn manifest_still_registers_a_venv_whose_checkout_is_gone() {
    match resolve_stamped(|w| std::fs::remove_dir_all(w).unwrap()) {
        Resolution::Register(_) => {}
        // Linux registers only with the lockdown-exec shim, which this
        // fixture does not provide: that refusal, not a freshness one.
        Resolution::Misconfigured { detail } if cfg!(target_os = "linux") => {
            assert!(detail.contains("lockdown-exec"), "{detail}");
        }
        _ => panic!("a gone checkout must not refuse the worker"),
    }
}
