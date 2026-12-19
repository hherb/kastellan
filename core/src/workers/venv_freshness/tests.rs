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
