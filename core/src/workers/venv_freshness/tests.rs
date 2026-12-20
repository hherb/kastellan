//! Tests for [`super`]: the pure decision first, then [`check`] against real
//! directory layouts in a temp dir.

use super::*;

fn map(entries: &[(&str, &str)]) -> BTreeMap<PathBuf, Vec<u8>> {
    entries.iter().map(|(p, b)| (PathBuf::from(p), b.as_bytes().to_vec())).collect()
}

#[test]
fn bytecode_and_dotfiles_are_not_compared() {
    assert!(compared(Path::new("src/pkg/server.py")));
    assert!(compared(Path::new("uv.lock")));
    assert!(!compared(Path::new("src/pkg/__pycache__/server.cpython-312.pyc")));
    assert!(!compared(Path::new("src/pkg/server.pyc")));
    assert!(!compared(Path::new("src/.DS_Store")));
}

#[test]
fn differing_names_changed_added_and_removed_paths_sorted() {
    let built = map(&[("a.py", "1"), ("b.py", "same"), ("gone.py", "x")]);
    let now = map(&[("a.py", "2"), ("b.py", "same"), ("new.py", "y")]);
    assert_eq!(
        differing(&built, &now),
        vec![PathBuf::from("a.py"), PathBuf::from("gone.py"), PathBuf::from("new.py")]
    );
    assert!(differing(&built, &built).is_empty());
}

#[test]
fn a_stale_detail_names_five_paths_then_counts_the_rest() {
    let differing: Vec<PathBuf> = (0..7).map(|i| PathBuf::from(format!("f{i}.py"))).collect();
    let stale = Freshness::Stale { source: PathBuf::from("/co/w"), differing };
    let detail = stale.detail("install.sh").unwrap();
    assert!(detail.contains("f0.py, f1.py, f2.py, f3.py, f4.py, and 2 more"), "{detail}");
    assert!(detail.contains("/co/w") && detail.ends_with("(run install.sh)"), "{detail}");
    assert_eq!(Freshness::Fresh.detail("install.sh"), None);
    assert_eq!(Freshness::Unstamped.detail("install.sh"), None);
}

/// A checkout worker dir and a venv stamped from it, the way
/// `stamp-venv-source.sh` lays it out (that script's own test is in
/// `tests-common`, against this same [`check`]).
struct Layout {
    _tmp: tempfile::TempDir,
    worker: PathBuf,
    venv: PathBuf,
}

impl Layout {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let worker = tmp.path().join("worker");
        let venv = tmp.path().join("venv");
        for root in [worker.clone(), venv.join(STAMP_DIR).join(TREE_DIR)] {
            std::fs::create_dir_all(root.join("src/pkg")).unwrap();
            std::fs::write(root.join("src/pkg/server.py"), "print(1)\n").unwrap();
            std::fs::write(root.join("uv.lock"), "lock\n").unwrap();
        }
        std::fs::write(
            venv.join(STAMP_DIR).join(SOURCE_FILE),
            format!("{}\n", worker.display()),
        )
        .unwrap();
        Layout { _tmp: tmp, worker, venv }
    }
}

#[test]
fn a_venv_without_a_stamp_is_not_checked() {
    let layout = Layout::new();
    std::fs::remove_dir_all(layout.venv.join(STAMP_DIR)).unwrap();
    assert_eq!(check(&layout.venv), Freshness::Unstamped);
}

#[test]
fn a_venv_built_from_the_checkout_as_it_is_now_is_fresh() {
    let layout = Layout::new();
    // A test run's bytecode in the checkout is not a change.
    std::fs::create_dir_all(layout.worker.join("src/pkg/__pycache__")).unwrap();
    std::fs::write(layout.worker.join("src/pkg/__pycache__/server.pyc"), "bc").unwrap();
    // Files outside the stamped inputs are not compared.
    std::fs::write(layout.worker.join("README.md"), "docs").unwrap();
    assert_eq!(check(&layout.venv), Freshness::Fresh);
}

#[test]
fn an_edited_added_or_removed_source_makes_the_venv_stale() {
    let layout = Layout::new();
    std::fs::write(layout.worker.join("src/pkg/server.py"), "print(2)\n").unwrap();
    std::fs::write(layout.worker.join("src/pkg/shim.py"), "new\n").unwrap();
    std::fs::remove_file(layout.worker.join("uv.lock")).unwrap();
    assert_eq!(
        check(&layout.venv),
        Freshness::Stale {
            source: layout.worker.clone(),
            differing: vec![
                PathBuf::from("src/pkg/server.py"),
                PathBuf::from("src/pkg/shim.py"),
                PathBuf::from("uv.lock"),
            ],
        }
    );
}

#[test]
fn a_moved_checkout_is_reported_not_failed() {
    let layout = Layout::new();
    std::fs::remove_dir_all(&layout.worker).unwrap();
    assert_eq!(check(&layout.venv), Freshness::SourceGone { source: layout.worker.clone() });
}

#[test]
fn a_stamp_without_an_absolute_source_is_unreadable() {
    let layout = Layout::new();
    let source = layout.venv.join(STAMP_DIR).join(SOURCE_FILE);
    std::fs::write(&source, "worker\n").unwrap();
    assert!(matches!(check(&layout.venv), Freshness::Unreadable { .. }));
    std::fs::remove_file(&source).unwrap();
    assert!(matches!(check(&layout.venv), Freshness::Unreadable { .. }));
}

/// A checkout the daemon cannot stat is not a *gone* one: that would only warn
/// and register a venv nobody checked. Needs a non-root run (root ignores modes).
#[cfg(unix)]
#[test]
fn a_checkout_the_daemon_cannot_stat_refuses_the_worker() {
    use std::os::unix::fs::PermissionsExt;
    let layout = Layout::new();
    let locked = layout.worker.parent().unwrap().join("locked");
    std::fs::create_dir(&locked).unwrap();
    let worker = locked.join("worker");
    std::fs::rename(&layout.worker, &worker).unwrap();
    std::fs::write(layout.venv.join(STAMP_DIR).join(SOURCE_FILE), format!("{}\n", worker.display()))
        .unwrap();
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000)).unwrap();
    let as_root = std::fs::metadata(&worker).is_ok();
    let verdict = (check(&layout.venv), refusal(&layout.venv, "install.sh", "w"));
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o755)).unwrap();
    if as_root {
        eprintln!("[SKIP] running as root: a mode-000 dir does not deny stat");
        return;
    }
    assert!(matches!(verdict.0, Freshness::Unreadable { .. }), "{:?}", verdict.0);
    let detail = verdict.1.expect("an unstattable checkout must refuse");
    assert!(detail.contains(&worker.display().to_string()), "{detail}");
    assert!(detail.contains("install.sh"), "{detail}");
}

/// A stamp that is there but cannot be read refuses the worker; a stamp whose
/// checkout is gone, or no stamp at all, does not.
#[test]
fn refusal_refuses_an_unreadable_stamp_and_registers_the_rest() {
    let refuse = |layout: &Layout| refusal(&layout.venv, "install.sh", "w");

    let no_tree = Layout::new();
    std::fs::remove_dir_all(no_tree.venv.join(STAMP_DIR).join(TREE_DIR)).unwrap();
    let detail = refuse(&no_tree).expect("a stamp without its tree must refuse");
    assert!(detail.contains("install.sh"), "{detail}");

    let relative = Layout::new();
    std::fs::write(relative.venv.join(STAMP_DIR).join(SOURCE_FILE), "worker\n").unwrap();
    assert!(refuse(&relative).is_some());

    let gone = Layout::new();
    std::fs::remove_dir_all(&gone.worker).unwrap();
    assert_eq!(refuse(&gone), None);

    let unstamped = Layout::new();
    std::fs::remove_dir_all(unstamped.venv.join(STAMP_DIR)).unwrap();
    assert_eq!(refuse(&unstamped), None);
}

/// A dangling link where the stamp should be is a broken stamp, not no stamp.
#[cfg(unix)]
#[test]
fn a_dangling_stamp_link_is_unreadable_not_unstamped() {
    let layout = Layout::new();
    let stamp = layout.venv.join(STAMP_DIR);
    std::fs::remove_dir_all(&stamp).unwrap();
    std::os::unix::fs::symlink(layout.venv.join("nowhere"), &stamp).unwrap();
    assert!(matches!(check(&layout.venv), Freshness::Unreadable { .. }));
}

/// A directory link that loops is not followed, and a FIFO is not read (a read
/// would block the daemon's boot forever).
#[cfg(unix)]
#[test]
fn a_looping_link_and_a_fifo_neither_hang_nor_count() {
    let layout = Layout::new();
    std::os::unix::fs::symlink("..", layout.worker.join("src/pkg/loop")).unwrap();
    let fifo = layout.worker.join("src/pkg/pipe");
    let made = std::process::Command::new("mkfifo").arg(&fifo).status().unwrap();
    assert!(made.success());
    let venv = layout.venv.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || tx.send(check(&venv)).unwrap());
    let verdict = rx.recv_timeout(std::time::Duration::from_secs(20)).expect("check hung");
    assert_eq!(verdict, Freshness::Fresh);
}

#[test]
fn editor_backups_are_not_compared() {
    assert!(!compared(Path::new("src/pkg/server.py~")));
    assert!(!compared(Path::new("src/pkg/#server.py#")));
}

#[test]
fn direct_url_says_editable_only_for_a_true_editable_flag() {
    // The shapes uv and pip write (PEP 610), read off this Mac's venvs.
    let uv_editable = r#"{"url":"file:///co/w","dir_info":{"editable":true}}"#;
    let uv_installed = r#"{"url":"file:///co/w","dir_info":{"editable":false}}"#;
    let pip_installed = r#"{"dir_info": {}, "url": "file:///co/w"}"#;
    assert!(direct_url_is_editable(uv_editable));
    assert!(!direct_url_is_editable(uv_installed));
    assert!(!direct_url_is_editable(pip_installed));
    assert!(!direct_url_is_editable(r#"{"dir_info":{"editable":"true"}}"#));
    assert!(!direct_url_is_editable("not json"));
}

/// Write `json` as the `direct_url.json` of dist `dist` in a venv at `venv`.
fn plant_direct_url(venv: &Path, dist: &str, json: &str) {
    let info = venv.join("lib/python3.12/site-packages").join(format!("{dist}-0.0.1.dist-info"));
    std::fs::create_dir_all(&info).unwrap();
    std::fs::write(info.join("direct_url.json"), json).unwrap();
}

#[test]
fn a_venv_is_editable_only_when_its_worker_package_is() {
    let tmp = tempfile::tempdir().unwrap();
    let editable = r#"{"url":"file:///co/w","dir_info":{"editable":true}}"#;

    let worker = tmp.path().join("worker");
    plant_direct_url(&worker, "kastellan_worker_gliner_relex", editable);
    assert!(is_editable(&worker));

    // An editable dependency does not make the worker's own install editable.
    let dep = tmp.path().join("dep");
    plant_direct_url(&dep, "some_dependency", editable);
    plant_direct_url(&dep, "kastellan_worker_gliner_relex", r#"{"dir_info":{}}"#);
    assert!(!is_editable(&dep));

    // A venv with no site-packages at all (a bare shim) cannot be shown editable.
    assert!(!is_editable(&tmp.path().join("bare")));
}
