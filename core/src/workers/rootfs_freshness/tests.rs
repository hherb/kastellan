//! Tests of the boot check on a micro-VM image. The decision ([`verdict`]) and
//! the two path rules are pure and run on every host; [`compare`] is run
//! against a real ext4 image where the host can build one.

use super::*;
use std::path::{Path, PathBuf};

const SWITCH: &str = "KASTELLAN_WEB_FETCH_USE_MICROVM";
const IN_IMAGE: &str = "/usr/local/bin/kastellan-worker-web-fetch";

fn baked() -> BakedWorker {
    BakedWorker {
        image: PathBuf::from("/var/lib/kastellan/microvm/web-fetch.ext4"),
        in_image: IN_IMAGE.to_string(),
        host_copy: Some(PathBuf::from("/home/k/.local/lib/kastellan/kastellan-worker-web-fetch")),
    }
}

fn verdict_of(compared: Compared) -> Verdict {
    verdict("web-fetch", SWITCH, &baked(), &compared)
}

fn refused(compared: Compared) -> String {
    match verdict_of(compared) {
        Verdict::Refused { detail } => detail,
        other => panic!("expected a refusal, got {other:?}"),
    }
}

fn unchecked(v: Verdict) -> String {
    match v {
        Verdict::Unchecked { why } => why,
        other => panic!("expected an unchecked image, got {other:?}"),
    }
}

// ---- the decision ---------------------------------------------------------

#[test]
fn an_image_that_holds_the_hosts_worker_is_fresh() {
    assert_eq!(verdict_of(Compared::Same), Verdict::Fresh);
}

#[test]
fn an_image_that_holds_another_worker_is_refused_and_the_refusal_says_what_to_do() {
    let detail = refused(Compared::Differs);
    // What differs from what, by path, so the operator can hash both.
    assert!(detail.contains("/var/lib/kastellan/microvm/web-fetch.ext4"), "{detail}");
    assert!(detail.contains(IN_IMAGE), "{detail}");
    assert!(
        detail.contains("/home/k/.local/lib/kastellan/kastellan-worker-web-fetch"),
        "{detail}"
    );
    // Both ways out: rebuild the image, or leave the micro-VM.
    assert!(detail.contains(REBUILD_ALL_SCRIPT), "{detail}");
    assert!(detail.contains(RELEASE_BUILD_SCRIPT), "{detail}");
    assert!(detail.contains(SWITCH), "{detail}");
    assert!(detail.contains("is not started"), "{detail}");
}

#[test]
fn an_image_the_reader_could_not_read_is_refused_with_the_readers_words() {
    let detail = refused(Compared::ImageUnreadable("cat: Filesystem not open".to_string()));
    assert!(detail.contains("cat: Filesystem not open"), "{detail}");
    assert!(detail.contains("/var/lib/kastellan/microvm/web-fetch.ext4"), "{detail}");
    assert!(detail.contains(IN_IMAGE), "{detail}");
    assert!(detail.contains(REBUILD_ALL_SCRIPT), "{detail}");
    assert!(detail.contains(SWITCH), "{detail}");
    // It must not be worded as the other refusal: nothing was compared.
    assert!(!detail.contains("differs"), "{detail}");
}

/// A reader that gave no answer is not a finding about the image, so it is not
/// worded as one: no "corrupt", no "differs". It is not a pass either.
#[test]
fn a_reader_that_gave_no_answer_is_neither_a_refusal_of_the_image_nor_a_pass() {
    let run = "`debugfs -R cat` did not answer within 10s".to_string();
    let detail = match verdict_of(Compared::ReaderGaveNoAnswer(run.clone())) {
        Verdict::Unanswered { detail } => detail,
        other => panic!("expected Unanswered, got {other:?}"),
    };
    for needle in [
        run.as_str(),
        "/var/lib/kastellan/microvm/web-fetch.ext4",
        IN_IMAGE,
        SWITCH,
        "is not started",
        "says nothing about the image",
    ] {
        assert!(detail.contains(needle), "{needle:?} missing from: {detail}");
    }
    for wrong in ["corrupt", "cut short", "differs"] {
        assert!(!detail.contains(wrong), "{wrong:?} in: {detail}");
    }
}

/// The three cases in which nothing could be compared, and no fault of the
/// image was seen. Each is said, in its own words, and none refuses: a host
/// that cannot read images says nothing about this image.
#[test]
fn an_image_that_could_not_be_compared_is_said_and_not_refused() {
    let no_copy = unchecked(verdict_of(Compared::NoHostCopy));
    assert!(no_copy.contains("there is no"), "{no_copy}");
    assert!(no_copy.contains("kastellan-worker-web-fetch"), "{no_copy}");

    let unreadable =
        unchecked(verdict_of(Compared::HostCopyUnreadable("Permission denied".to_string())));
    assert!(unreadable.contains("Permission denied"), "{unreadable}");

    let no_reader = unchecked(verdict_of(Compared::NoImageReader));
    assert!(no_reader.contains("debugfs"), "{no_reader}");
    assert!(no_reader.contains("e2fsprogs"), "{no_reader}");

    for why in [&no_copy, &unreadable, &no_reader] {
        assert!(why.contains("web-fetch.ext4"), "names the image: {why}");
        assert!(why.contains("was not compared"), "{why}");
        assert!(why.contains("may hold other code"), "says what that leaves open: {why}");
    }
    // Three causes, three sentences.
    assert_ne!(no_copy, unreadable);
    assert_ne!(no_copy, no_reader);
    assert_ne!(unreadable, no_reader);
}

#[test]
fn a_daemon_that_does_not_know_its_own_directory_compares_nothing_and_says_so() {
    let q = BakedWorker { host_copy: None, ..baked() };
    // No comparison is made at all, so the probe must not be called.
    let v = check("web-fetch", SWITCH, &q, &|_, _, _| panic!("nothing to compare with"));
    let why = unchecked(v);
    assert!(why.contains("its own directory"), "{why}");
    assert!(why.contains("was not compared"), "{why}");
}

#[test]
fn check_asks_the_probe_about_exactly_the_three_paths_of_the_question() {
    let q = baked();
    let asked = std::cell::RefCell::new(Vec::new());
    let v = check("web-fetch", SWITCH, &q, &|image, in_image, host| {
        asked.borrow_mut().push((image.to_path_buf(), in_image.to_string(), host.to_path_buf()));
        Compared::Same
    });
    assert_eq!(v, Verdict::Fresh);
    assert_eq!(
        asked.into_inner(),
        vec![(q.image.clone(), q.in_image.clone(), q.host_copy.clone().unwrap())]
    );
}

// ---- where the host's copy is ----------------------------------------------

#[test]
fn an_installed_daemon_compares_with_the_worker_beside_it() {
    let exe_dir = Path::new("/home/k/.local/lib/kastellan");
    assert_eq!(reference_dir(exe_dir, &|_| true), exe_dir);
    assert_eq!(
        host_copy(Some(exe_dir), Path::new(IN_IMAGE), &|_| true),
        Some(PathBuf::from("/home/k/.local/lib/kastellan/kastellan-worker-web-fetch"))
    );
}

/// Every image is built from `target/release/`. A debug daemon in a checkout
/// has debug workers beside it, which no image ever holds, so it compares with
/// the release build of the same tree.
#[test]
fn a_debug_daemon_in_a_checkout_compares_with_the_release_build() {
    let exe_dir = Path::new("/src/kastellan/target/debug");
    let release = PathBuf::from("/src/kastellan/target/release");
    let is_dir = |p: &Path| p == release;
    assert_eq!(reference_dir(exe_dir, &is_dir), release);
    assert_eq!(
        host_copy(Some(exe_dir), Path::new(IN_IMAGE), &is_dir),
        Some(release.join("kastellan-worker-web-fetch"))
    );
}

#[test]
fn a_directory_named_debug_without_a_release_beside_it_is_taken_as_it_is() {
    let exe_dir = Path::new("/opt/debug");
    assert_eq!(reference_dir(exe_dir, &|_| false), exe_dir);
    // And a release build compares with itself, whatever is beside it.
    let release = Path::new("/src/kastellan/target/release");
    assert_eq!(reference_dir(release, &|_| true), release);
}

#[test]
fn without_a_daemon_directory_or_a_file_name_there_is_no_host_copy() {
    assert_eq!(host_copy(None, Path::new(IN_IMAGE), &|_| true), None);
    assert_eq!(host_copy(Some(Path::new("/lib")), Path::new("/"), &|_| true), None);
}

// ---- the names the refusals give ------------------------------------------

/// The two scripts a refusal names are copies of paths in this repository.
/// A script that moved would send the operator to a path that is not there.
#[test]
fn the_scripts_a_refusal_names_exist() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    for script in [REBUILD_ALL_SCRIPT, RELEASE_BUILD_SCRIPT] {
        assert!(repo.join(script).is_file(), "{script} is not in the repository");
    }
}

#[test]
fn the_switch_is_named_after_the_tool() {
    assert_eq!(vm_switch("web-fetch"), "KASTELLAN_WEB_FETCH_USE_MICROVM");
    assert_eq!(vm_switch("python-exec"), "KASTELLAN_PYTHON_EXEC_USE_MICROVM");
    assert_eq!(vm_switch("matrix"), "KASTELLAN_MATRIX_USE_MICROVM");
}

// ---- against a real image --------------------------------------------------

/// A real image, a real host file, the real `debugfs`: the same bytes are
/// `Same`, other bytes `Differs`, and each of the ways to have nothing to read
/// is told apart. One `[SKIP]` line on a Linux host without e2fsprogs.
///
/// Linux only. macOS has no `mkfs.ext4`, so there the test could only skip, and
/// this binary is the `pg-lib` gate profile, which allows no `[SKIP]` line at
/// all (`scripts/run-e2e-gate.sh`). No tool runs in a Firecracker micro-VM on
/// macOS, so nothing is left unproved there.
#[cfg(target_os = "linux")]
#[test]
fn compare_reads_a_real_image_and_a_real_host_copy() {
    let dir = tempfile::tempdir().unwrap();
    let worker = b"\x7fELF the worker this daemon was built with\0\r\n".repeat(400);
    let Some(image) =
        kastellan_tests_common::microvm::tiny_ext4_image(dir.path(), IN_IMAGE, &worker)
    else {
        return;
    };
    let host = dir.path().join("kastellan-worker-web-fetch");

    std::fs::write(&host, &worker).unwrap();
    assert_eq!(compare(&image, IN_IMAGE, &host), Compared::Same);

    // One byte more on the host: the image is of another build.
    let mut newer = worker.clone();
    newer.push(b'!');
    std::fs::write(&host, &newer).unwrap();
    assert_eq!(compare(&image, IN_IMAGE, &host), Compared::Differs);

    // The image does not hold the worker at that path.
    assert!(matches!(
        compare(&image, "/usr/local/bin/kastellan-worker-other", &host),
        Compared::ImageUnreadable(_)
    ));
    // The image is not there at all.
    assert!(matches!(
        compare(&dir.path().join("gone.ext4"), IN_IMAGE, &host),
        Compared::ImageUnreadable(_)
    ));

    // No host copy: said as that, and the image is not even read (a missing
    // image beside a missing host copy is still "no host copy").
    let no_host = dir.path().join("not-installed");
    assert_eq!(compare(&image, IN_IMAGE, &no_host), Compared::NoHostCopy);
    assert_eq!(compare(&dir.path().join("gone.ext4"), IN_IMAGE, &no_host), Compared::NoHostCopy);

    // A host copy that is there and cannot be read (a directory in its place).
    let a_dir = dir.path().join("a-directory");
    std::fs::create_dir(&a_dir).unwrap();
    assert!(matches!(compare(&image, IN_IMAGE, &a_dir), Compared::HostCopyUnreadable(_)));
}
