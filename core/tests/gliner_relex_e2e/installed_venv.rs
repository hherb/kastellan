//! The installed venv shape, end to end (issue 1088).
//!
//! An installed host runs gliner-relex from a **non-editable** venv: the
//! worker's code is copied into the venv, there is no `src/` beside it, and a
//! build stamp records what it was built from. Every other test in this binary
//! spawns the checkout's **editable** `workers/gliner-relex/.venv`, so a
//! package-data file the non-editable build leaves out, or a sandbox backend
//! that starts refusing the missing `src` read path, passed every gate and
//! showed only on a real installed host.
//!
//! This test builds that venv with `build-daemon-venv.sh`, the same script
//! `install.sh` runs for the daemon's venv, then boots it the way the daemon
//! does (`GlinerRelexManifest::resolve`) and sends one `extract`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use kastellan_core::secrets::Vault;
use kastellan_core::tool_host;
use kastellan_core::worker_lifecycle::{IdleTimeoutLifecycle, WorkerLifecycleManager};
use kastellan_core::worker_manifest::{Resolution, ResolveCtx, WorkerManifest};
use kastellan_core::workers::gliner_relex::{ExtractRequest, ExtractResponse, GlinerRelexManifest};
use kastellan_core::workers::venv_freshness::{self, Freshness};
use kastellan_tests_common::binaries::workspace_target_binary;
use kastellan_tests_common::gliner_e2e::{
    gliner_host_env, report_unmet, require_action, workspace_root, EnableFlag, KNOB,
    LOCKDOWN_SHIM_BIN,
};

/// The script that builds the daemon's venv, relative to the workspace root.
const BUILD_SCRIPT: &str = "scripts/workers/gliner-relex/build-daemon-venv.sh";

#[tokio::test(flavor = "multi_thread")]
async fn the_installed_non_editable_venv_boots_and_extracts() {
    // The tier's shared preconditions (sandbox, supervisor, a staged checkout
    // venv, the weights). Only the weights path is used from it: the venv this
    // test runs is the one built below.
    let Some(staged) = gliner_host_env(EnableFlag::Ignored) else {
        return;
    };
    if std::process::Command::new("uv").arg("--version").output().is_err() {
        // A skip by default, a panic when the knob demands a real run.
        let _: Option<()> =
            report_unmet(require_action(), "uv is not on PATH, so no venv can be built");
        return;
    }
    let Some((_cluster, pool)) = super::bring_up_pg("inst").await else {
        return;
    };

    // Under target/ and not the system temp dir: uv links packages from its
    // cache only on the same filesystem (a copy of torch is several GB), and
    // /tmp is scrubbed mid-run on both hosts. Built from nothing each run, so
    // a file left by an earlier build cannot stand in for one this build omits.
    let root = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("gliner-installed-venv");
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("create the venv's parent dir");
    let venv = root.join(".venv");
    let build = std::process::Command::new("bash")
        .arg(workspace_root().join(BUILD_SCRIPT))
        .arg(&venv)
        .output()
        .expect("run bash");
    assert!(
        build.status.success(),
        "{BUILD_SCRIPT} failed ({}):\n{}",
        build.status,
        String::from_utf8_lossy(&build.stderr)
    );
    KNOB.announce(require_action(), &format!("installed-shape venv built at {}", venv.display()));

    // The shape an installed host has. Asserted here because the manifest below
    // registers an unstamped venv too (it only warns), and an editable build
    // would import the checkout's code and prove nothing about the copy.
    assert!(!venv_freshness::is_editable(&venv), "the daemon's venv must not be editable");
    assert_eq!(venv_freshness::check(&venv), Freshness::Fresh, "built and stamped just now");
    assert!(!root.join("src").exists(), "an installed venv has no src/ beside it");

    // Boot it as the daemon does: the production manifest over the real
    // filesystem, with an env that names only this venv and the weights (the
    // operator's own gliner variables are not read).
    let weights = staged.weights_dir.display().to_string();
    let venv_dir = venv.display().to_string();
    let get_env = |k: &str| match k {
        "KASTELLAN_GLINER_RELEX_ENABLE" => Some("1".to_string()),
        "KASTELLAN_GLINER_RELEX_VENV_DIR" => Some(venv_dir.clone()),
        "KASTELLAN_GLINER_RELEX_WEIGHTS_DIR" => Some(weights.clone()),
        _ => None,
    };
    let exists = |p: &Path| p.exists();
    let is_dir = |p: &Path| p.is_dir();
    let canonicalize = |p: &Path| std::fs::canonicalize(p).ok();
    let allowlist = |_: &str| Vec::new();
    // Linux finds the lockdown-exec shim beside the daemon binary.
    let shim = workspace_target_binary(LOCKDOWN_SHIM_BIN);
    let ctx = ResolveCtx {
        get_env: &get_env,
        exists: &exists,
        is_dir: &is_dir,
        exe_dir: shim.parent(),
        canonicalize: &canonicalize,
        allowlist: &allowlist,
    };
    let entry = match GlinerRelexManifest.resolve(&ctx) {
        Resolution::Register(entry) => entry,
        Resolution::Disabled { detail } | Resolution::Misconfigured { detail } => {
            panic!("the daemon would not register the installed venv: {detail}")
        }
    };

    let sandboxes = Arc::new(kastellan_sandbox::SandboxBackends::default_for_current_os());
    let lifecycle = IdleTimeoutLifecycle::new(sandboxes);
    let mut handle = lifecycle
        .acquire("gliner-relex", &entry)
        .await
        .expect("acquire gliner-relex from the installed venv");
    let req = ExtractRequest {
        text: "Dr Smith treats asthma in Mosman.".to_string(),
        entity_labels: vec!["person".into(), "disease".into(), "location".into()],
        relation_labels: vec!["treats".into()],
        threshold: Some(0.5),
        relation_threshold: Some(0.5),
        max_entities: Some(64),
    };
    let result = tool_host::dispatch(
        &pool,
        &Vault::new(),
        None, // guard tier: not exercised by this suite
        handle.worker_mut(),
        "gliner-relex",
        "extract",
        serde_json::to_value(&req).expect("serialise ExtractRequest"),
    )
    .await
    .expect("dispatch extract to the installed venv's worker");
    let response: ExtractResponse = serde_json::from_value(result).expect("decode ExtractResponse");
    assert!(!response.entities.is_empty(), "the model should find at least one entity");

    // Kept on a failure (the panics above) for a look at what was built.
    drop(handle);
    let _ = std::fs::remove_dir_all(&root);
}
