//! `resolve_env` tests for the gliner-relex worker, split out of `tests.rs`.

use super::*;

// ---- resolve_env unit tests --------------------------------------
//
// The resolver is the pure core wrapped by `GlinerRelexManifest::resolve`.
// Tests pass in-memory env-var + filesystem fakes so every skip-register
// branch is reachable without touching the process environment or the
// real filesystem. Production behaviour is exercised by the e2e tests
// in `core/tests/gliner_relex_e2e.rs`.

use std::collections::{HashMap, HashSet};

/// Build an env-lookup closure backed by a fixed map.
fn env_map_of(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs
        .iter()
        .map(|(k, v)| ((*k).to_string(), (*v).to_string()))
        .collect()
}

/// Match-anything fs predicate (every path exists / is a dir).
fn always_true(_: &Path) -> bool {
    true
}

/// Match-nothing fs predicate (no path exists / is a dir).
fn always_false(_: &Path) -> bool {
    false
}

#[test]
fn resolve_env_disabled_when_enable_unset() {
    let env = env_map_of(&[]);
    let r = resolve_env(|k| env.get(k).cloned(), always_true, always_true);
    assert_eq!(r, Err(ResolveSkipReason::Disabled));
}

#[test]
fn resolve_env_disabled_only_for_falsy_enable_values() {
    // #459 unified the flag dialect (`1|true|yes|on`, trimmed, case-insensitive)
    // across every worker flag. Genuinely-off values keep the worker Disabled…
    for v in ["0", "", "false", "off", "banana"] {
        let env = env_map_of(&[("KASTELLAN_GLINER_RELEX_ENABLE", v)]);
        let r = resolve_env(|k| env.get(k).cloned(), always_true, always_true);
        assert_eq!(
            r,
            Err(ResolveSkipReason::Disabled),
            "enable={v:?} (falsy) must be Disabled"
        );
    }
    // …while truthy aliases now pass the opt-in gate (they then fail later, on
    // the weights dir having no default without `HOME`, not with Disabled).
    for v in ["1", "true", "yes", "on", " TRUE "] {
        let env = env_map_of(&[("KASTELLAN_GLINER_RELEX_ENABLE", v)]);
        let r = resolve_env(|k| env.get(k).cloned(), always_true, always_true);
        assert_ne!(
            r,
            Err(ResolveSkipReason::Disabled),
            "enable={v:?} (truthy) must pass the opt-in gate"
        );
    }
}

#[test]
fn resolve_env_trims_whitespace_on_enable() {
    // Common operator footgun: `echo "1" > /etc/kastellan/env` yields
    // a value ending in `\n`. The README documents `=1` but trimming
    // is cheap insurance.
    let env = env_map_of(&[
        ("KASTELLAN_GLINER_RELEX_ENABLE", " 1\n"),
        ("KASTELLAN_GLINER_RELEX_WEIGHTS_DIR", "/srv/weights"),
        ("HOME", "/home/op"),
    ]);
    let r = resolve_env(|k| env.get(k).cloned(), always_true, always_true);
    assert!(
        r.is_ok(),
        "trimmed \" 1\\n\" must be accepted, got {r:?}"
    );
}

#[test]
fn resolve_env_returns_weights_unresolvable_without_a_default() {
    // No `HOME` to anchor the default, or a model `install.sh` does not
    // download: there is no default to fall back to (#1081).
    for rest in [
        &[("KASTELLAN_DATA_DIR", "/srv/pg/data")][..],
        &[("HOME", "/home/op"), ("KASTELLAN_GLINER_RELEX_MODEL", "someone/else")],
    ] {
        let mut env = env_map_of(rest);
        env.insert("KASTELLAN_GLINER_RELEX_ENABLE".into(), "1".into());
        let r = resolve_env(|k| env.get(k).cloned(), always_true, always_true);
        assert_eq!(r, Err(ResolveSkipReason::WeightsDirUnresolvable), "{rest:?}");
    }
}

#[test]
fn resolve_env_defaults_the_weights_to_the_models_snapshot_under_home() {
    // `ENABLE=1` and `HOME` are enough (#1081). The snapshot follows the
    // model, so asking for the large one never loads the other's weights.
    for (model, snapshot) in [
        (None, "multi-v1.0"),
        (Some("knowledgator/gliner-relex-multi-v1.0"), "multi-v1.0"),
        (Some("knowledgator/gliner-relex-large-v0.5"), "large-v0.5"),
    ] {
        let mut env =
            env_map_of(&[("KASTELLAN_GLINER_RELEX_ENABLE", "1"), ("HOME", "/home/op")]);
        if let Some(m) = model {
            env.insert("KASTELLAN_GLINER_RELEX_MODEL".into(), m.into());
        }
        let r = resolve_env(|k| env.get(k).cloned(), always_true, always_true)
            .expect("defaults resolve");
        assert_eq!(
            r.weights_dir,
            Path::new("/home/op/.local/share/kastellan/workers/gliner-relex/weights")
                .join(snapshot),
            "{model:?}"
        );
    }
}

#[test]
fn resolve_env_returns_weights_dir_not_a_dir() {
    let env = env_map_of(&[
        ("KASTELLAN_GLINER_RELEX_ENABLE", "1"),
        ("KASTELLAN_GLINER_RELEX_WEIGHTS_DIR", "/srv/missing"),
        ("HOME", "/home/op"),
    ]);
    let r = resolve_env(|k| env.get(k).cloned(), always_false, always_true);
    match r {
        Err(ResolveSkipReason::WeightsDirNotADir { path }) => {
            assert_eq!(path, PathBuf::from("/srv/missing"));
        }
        other => panic!("expected WeightsDirNotADir, got {other:?}"),
    }
}

#[test]
fn resolve_env_returns_venv_unresolvable_when_no_anchor() {
    // Enable + weights set + dir exists, but neither venv anchor set.
    // Pre-refactor this would silently fall through to
    // `/tmp/.local/share/kastellan/...`; now it surfaces a structured
    // skip reason so the operator log says exactly what's missing.
    // `KASTELLAN_DATA_DIR` is set because it is not an anchor (#976).
    let env = env_map_of(&[
        ("KASTELLAN_GLINER_RELEX_ENABLE", "1"),
        ("KASTELLAN_GLINER_RELEX_WEIGHTS_DIR", "/srv/weights"),
        ("KASTELLAN_DATA_DIR", "/srv/pg/data"),
    ]);
    let r = resolve_env(|k| env.get(k).cloned(), always_true, always_true);
    assert_eq!(r, Err(ResolveSkipReason::VenvDirUnresolvable));
}

#[test]
fn resolve_env_returns_script_shim_missing() {
    // Weights dir exists but the venv shim doesn't (operator
    // staged the weights but forgot `uv sync`).
    let env = env_map_of(&[
        ("KASTELLAN_GLINER_RELEX_ENABLE", "1"),
        ("KASTELLAN_GLINER_RELEX_WEIGHTS_DIR", "/srv/weights"),
        ("KASTELLAN_GLINER_RELEX_VENV_DIR", "/opt/glr/.venv"),
    ]);
    // weights dir is a dir; script doesn't exist.
    let r = resolve_env(
        |k| env.get(k).cloned(),
        |p| p == Path::new("/srv/weights"),
        always_false,
    );
    match r {
        Err(ResolveSkipReason::ScriptShimMissing { path }) => {
            assert_eq!(
                path,
                PathBuf::from("/opt/glr/.venv/bin/kastellan-worker-gliner-relex")
            );
        }
        other => panic!("expected ScriptShimMissing, got {other:?}"),
    }
}

#[test]
fn resolve_env_happy_path_explicit_venv_dir_wins() {
    // Explicit `KASTELLAN_GLINER_RELEX_VENV_DIR` must override the
    // `HOME`-derived default, even when both are set.
    let env = env_map_of(&[
        ("KASTELLAN_GLINER_RELEX_ENABLE", "1"),
        ("KASTELLAN_GLINER_RELEX_WEIGHTS_DIR", "/srv/weights"),
        ("KASTELLAN_GLINER_RELEX_VENV_DIR", "/opt/explicit/.venv"),
        ("HOME", "/home/op"),
    ]);
    let exists_paths: HashSet<PathBuf> = ["/srv/weights", "/opt/explicit/.venv/bin/kastellan-worker-gliner-relex"]
        .iter()
        .map(PathBuf::from)
        .collect();
    let r = resolve_env(
        |k| env.get(k).cloned(),
        |p| exists_paths.contains(p),
        |p| exists_paths.contains(p),
    )
    .expect("happy path");
    assert_eq!(r.venv_dir, PathBuf::from("/opt/explicit/.venv"));
    assert_eq!(
        r.script_path,
        PathBuf::from("/opt/explicit/.venv/bin/kastellan-worker-gliner-relex")
    );
    assert_eq!(r.weights_dir, PathBuf::from("/srv/weights"));
    assert_eq!(r.model_id, "knowledgator/gliner-relex-multi-v1.0");
    assert_eq!(r.device, "auto");
}

#[test]
fn resolve_env_ignores_kastellan_data_dir() {
    // `KASTELLAN_DATA_DIR` names the Postgres cluster, and the installer
    // sets it in every supervised env (#976). The venv default must come
    // from `HOME` even when it is set; only the HOME-derived shim exists.
    let env = env_map_of(&[
        ("KASTELLAN_GLINER_RELEX_ENABLE", "1"),
        ("KASTELLAN_GLINER_RELEX_WEIGHTS_DIR", "/srv/weights"),
        ("KASTELLAN_DATA_DIR", "/home/op/.local/share/kastellan/pg/data"),
        ("HOME", "/home/op"),
        ("KASTELLAN_GLINER_RELEX_MODEL", "knowledgator/gliner-relex-large-v0.5"),
        ("KASTELLAN_GLINER_RELEX_DEVICE", "cuda"),
    ]);
    let exists_paths: HashSet<PathBuf> = [
        "/srv/weights",
        "/home/op/.local/share/kastellan/workers/gliner-relex/.venv/bin/kastellan-worker-gliner-relex",
    ]
    .iter()
    .map(PathBuf::from)
    .collect();
    let r = resolve_env(
        |k| env.get(k).cloned(),
        |p| exists_paths.contains(p),
        |p| exists_paths.contains(p),
    )
    .expect("happy path");
    assert_eq!(
        r.venv_dir,
        PathBuf::from("/home/op/.local/share/kastellan/workers/gliner-relex/.venv")
    );
    assert_eq!(r.model_id, "knowledgator/gliner-relex-large-v0.5");
    assert_eq!(r.device, "cuda");
}

#[test]
fn resolve_env_happy_path_home_fallback() {
    let env = env_map_of(&[
        ("KASTELLAN_GLINER_RELEX_ENABLE", "1"),
        ("KASTELLAN_GLINER_RELEX_WEIGHTS_DIR", "/srv/weights"),
        ("HOME", "/home/op"),
    ]);
    let exists_paths: HashSet<PathBuf> = [
        "/srv/weights",
        "/home/op/.local/share/kastellan/workers/gliner-relex/.venv/bin/kastellan-worker-gliner-relex",
    ]
    .iter()
    .map(PathBuf::from)
    .collect();
    let r = resolve_env(
        |k| env.get(k).cloned(),
        |p| exists_paths.contains(p),
        |p| exists_paths.contains(p),
    )
    .expect("happy path");
    assert_eq!(
        r.venv_dir,
        PathBuf::from("/home/op/.local/share/kastellan/workers/gliner-relex/.venv")
    );
}

// macOS-only: on Linux `resolve_env` forces `use_container_backend`
// to a compile-time `false` (issue #144), so this assertion only holds
// on macOS where the env var is actually read.
#[cfg(target_os = "macos")]
#[test]
fn resolve_env_sets_use_container_backend_when_env_var_is_one() {
    let env_map = std::collections::HashMap::from([
        ("KASTELLAN_GLINER_RELEX_ENABLE", "1"),
        ("KASTELLAN_GLINER_RELEX_WEIGHTS_DIR", "/tmp/fake-weights"),
        ("KASTELLAN_GLINER_RELEX_USE_CONTAINER", "1"),
    ]);
    let env_lookup = |k: &str| env_map.get(k).map(|v| v.to_string());
    let is_dir = |_: &Path| true;   // pretend /tmp/fake-weights exists
    let exists = |_: &Path| true;   // pretend any script_path exists
    let env = resolve_env(env_lookup, is_dir, exists).expect("resolve_env ok");
    assert!(
        env.use_container_backend,
        "KASTELLAN_GLINER_RELEX_USE_CONTAINER=1 must set use_container_backend = true"
    );
}

// macOS-only: the parsing of KASTELLAN_GLINER_RELEX_USE_CONTAINER only runs on
// macOS; on Linux the flag is compile-time `false` (issue #144).
#[cfg(target_os = "macos")]
#[test]
fn resolve_env_use_container_honors_unified_truthiness_dialect() {
    // #459 unified the flag dialect (`1|true|yes|on`, trimmed, case-insensitive)
    // across every worker flag, so USE_CONTAINER now goes through the one
    // `env_flag_enabled` primitive like ENABLE / USE_MICROVM / force-routing.
    // Truthy aliases select container mode…
    for value in &["1", "true", "yes", "on", " TRUE "] {
        let env_map = std::collections::HashMap::from([
            ("KASTELLAN_GLINER_RELEX_ENABLE", "1"),
            ("KASTELLAN_GLINER_RELEX_WEIGHTS_DIR", "/tmp/fake-weights"),
            ("KASTELLAN_GLINER_RELEX_USE_CONTAINER", *value),
            // Anchor required so a host-mode fall-through can resolve venv dir
            // (needs VENV_DIR or HOME set).
            ("HOME", "/tmp/fake-home"),
        ]);
        let env_lookup = |k: &str| env_map.get(k).map(|v| v.to_string());
        let is_dir = |_: &Path| true;
        let exists = |_: &Path| true;
        let env = resolve_env(env_lookup, is_dir, exists).expect("resolve_env ok");
        assert!(
            env.use_container_backend,
            "value {value:?} (truthy) should yield use_container_backend = true"
        );
    }
    // …while falsy / non-dialect values fall through to host mode.
    for value in &["0", "false", "off", "banana", ""] {
        let env_map = std::collections::HashMap::from([
            ("KASTELLAN_GLINER_RELEX_ENABLE", "1"),
            ("KASTELLAN_GLINER_RELEX_WEIGHTS_DIR", "/tmp/fake-weights"),
            ("KASTELLAN_GLINER_RELEX_USE_CONTAINER", *value),
            ("HOME", "/tmp/fake-home"),
        ]);
        let env_lookup = |k: &str| env_map.get(k).map(|v| v.to_string());
        let is_dir = |_: &Path| true;
        let exists = |_: &Path| true;
        let env = resolve_env(env_lookup, is_dir, exists).expect("resolve_env ok");
        assert!(
            !env.use_container_backend,
            "value {value:?} (falsy) should yield use_container_backend = false"
        );
    }
}

// macOS-only: container mode (and thus the venv-check skip) only exists
// on macOS (issue #144); on Linux the same env always resolves host mode.
#[cfg(target_os = "macos")]
#[test]
fn resolve_env_skips_venv_existence_check_in_container_mode() {
    // In container mode the host venv is unused (the worker shim lives
    // inside the image at /usr/local/bin/...). Don't force operators to
    // maintain a host venv when they're running container-mode-only.
    let env_map = std::collections::HashMap::from([
        ("KASTELLAN_GLINER_RELEX_ENABLE", "1"),
        ("KASTELLAN_GLINER_RELEX_WEIGHTS_DIR", "/tmp/fake-weights"),
        ("KASTELLAN_GLINER_RELEX_USE_CONTAINER", "1"),
        ("HOME", "/nonexistent/home"),
    ]);
    let env_lookup = |k: &str| env_map.get(k).map(|v| v.to_string());
    let is_dir = |p: &Path| p == Path::new("/tmp/fake-weights");
    let exists = |_: &Path| false;  // host venv shim DOES NOT exist anywhere
    let result = resolve_env(env_lookup, is_dir, exists);
    let env = result.expect("container mode must skip venv check; got ScriptShimMissing");
    assert!(env.use_container_backend);
    assert_eq!(env.script_path, PathBuf::new(), "script_path empty in container mode");
    assert_eq!(env.venv_dir, PathBuf::new(), "venv_dir empty in container mode");
    assert_eq!(env.weights_dir, PathBuf::from("/tmp/fake-weights"));
}

// macOS-only: the scenario sets USE_CONTAINER=1 and expects the
// container path; on Linux that env resolves to host mode and (lacking a
// venv anchor) would return VenvDirUnresolvable. Gated per issue #144.
#[cfg(target_os = "macos")]
#[test]
fn resolve_env_picks_up_container_image_override() {
    let env_map = std::collections::HashMap::from([
        ("KASTELLAN_GLINER_RELEX_ENABLE", "1"),
        ("KASTELLAN_GLINER_RELEX_WEIGHTS_DIR", "/tmp/fake-weights"),
        ("KASTELLAN_GLINER_RELEX_USE_CONTAINER", "1"),
        ("KASTELLAN_GLINER_RELEX_IMAGE", "kastellan/gliner-relex:v0.0.1"),
    ]);
    let env_lookup = |k: &str| env_map.get(k).map(|v| v.to_string());
    let is_dir = |_: &Path| true;
    let exists = |_: &Path| true;
    let env = resolve_env(env_lookup, is_dir, exists).expect("resolve_env ok");
    assert_eq!(
        env.container_image.as_deref(),
        Some("kastellan/gliner-relex:v0.0.1"),
        "KASTELLAN_GLINER_RELEX_IMAGE override must flow into GlinerRelexEnv.container_image"
    );
}

#[test]
fn resolve_env_treats_blank_overrides_as_unset() {
    // install.sh says an old `_VENV_DIR`/`_WEIGHTS_DIR` line "can be removed";
    // an operator who blanks it instead must get the defaults, not path `""`.
    let env = env_map_of(&[
        ("KASTELLAN_GLINER_RELEX_ENABLE", "1"),
        ("KASTELLAN_GLINER_RELEX_WEIGHTS_DIR", ""),
        ("KASTELLAN_GLINER_RELEX_VENV_DIR", " "),
        ("KASTELLAN_GLINER_RELEX_MODEL", ""),
        ("HOME", "/home/op"),
    ]);
    let r = resolve_env(|k| env.get(k).cloned(), always_true, always_true)
        .expect("blank overrides fall back to the defaults");
    let share = Path::new("/home/op/.local/share/kastellan/workers/gliner-relex");
    assert_eq!(r.weights_dir, share.join("weights/multi-v1.0"));
    assert_eq!(r.venv_dir, share.join(".venv"));
    assert_eq!(r.model_id, "knowledgator/gliner-relex-multi-v1.0");

    // A blank HOME is no anchor either: never a relative share root.
    let env = env_map_of(&[("KASTELLAN_GLINER_RELEX_ENABLE", "1"), ("HOME", "")]);
    let r = resolve_env(|k| env.get(k).cloned(), always_true, always_true);
    assert_eq!(r, Err(ResolveSkipReason::WeightsDirUnresolvable));
}

#[test]
fn resolve_env_takes_an_explicit_weights_dir_for_any_model() {
    // Only the *default* is limited to the models install.sh downloads.
    let env = env_map_of(&[
        ("KASTELLAN_GLINER_RELEX_ENABLE", "1"),
        ("KASTELLAN_GLINER_RELEX_MODEL", "someone/else"),
        ("KASTELLAN_GLINER_RELEX_WEIGHTS_DIR", "/srv/else"),
        ("HOME", "/home/op"),
    ]);
    let r = resolve_env(|k| env.get(k).cloned(), always_true, always_true)
        .expect("an explicit dir needs no default");
    assert_eq!(r.weights_dir, PathBuf::from("/srv/else"));
    assert_eq!(r.model_id, "someone/else");
}

/// A host where only `ENABLE=1` is set and install.sh never ran (#1081): the
/// defaulted paths are still checked on disk, and the operator log says what
/// to run — naming the opt-in knob for the large model.
#[test]
fn manifest_on_a_host_without_install_names_the_script_to_run() {
    use crate::worker_manifest::{ResolveCtx, Resolution, WorkerManifest};

    let share = Path::new("/home/op/.local/share/kastellan/workers/gliner-relex");
    let multi = share.join("weights/multi-v1.0");
    let detail = |model: Option<&str>, dirs: &[&Path]| {
        let get_env = |k: &str| match k {
            "KASTELLAN_GLINER_RELEX_ENABLE" => Some("1".to_string()),
            "KASTELLAN_GLINER_RELEX_MODEL" => model.map(str::to_string),
            "HOME" => Some("/home/op".to_string()),
            _ => None,
        };
        let is_dir = |p: &Path| dirs.contains(&p);
        let exists = |_: &Path| false;
        let ctx = ResolveCtx {
            get_env: &get_env,
            exists: &exists,
            is_dir: &is_dir,
            exe_dir: None,
            canonicalize: &|_p| None,
            allowlist: &|_t| Vec::new(),
        };
        match GlinerRelexManifest.resolve(&ctx) {
            Resolution::Misconfigured { detail } => detail,
            _ => panic!("expected Misconfigured for model {model:?}"),
        }
    };
    let hint = "(run scripts/workers/gliner-relex/install.sh)";

    let d = detail(None, &[]);
    assert!(d.contains(&multi.display().to_string()) && d.ends_with(hint), "{d}");

    let d = detail(Some("knowledgator/gliner-relex-large-v0.5"), &[&multi]);
    assert!(d.contains("weights/large-v0.5"), "{d}");
    assert!(
        d.ends_with("(run KASTELLAN_GLINER_RELEX_INSTALL_LARGE=1 scripts/workers/gliner-relex/install.sh)"),
        "{d}"
    );

    let d = detail(None, &[&multi]);
    let shim = share.join(".venv/bin/kastellan-worker-gliner-relex");
    assert!(d.contains(&shim.display().to_string()) && d.ends_with(hint), "{d}");
}
