//! Tests of the pure half of the image reader (the arguments, the complaint,
//! the digest), which run on every host.
//!
//! The half that reads a real image is tested from `tests-common`
//! (`src/microvm/ext4_image.rs`), not here: a host without `e2fsprogs` must
//! skip in the one shared wording (`skip_line`), and on Linux this crate does
//! not depend on `tests-common`, not even for its tests.

use super::*;
use std::path::Path;

/// Where the guest init sits in every rootfs image, and what its build
/// product is called. The two differ, which is what the first test is about.
const IN_IMAGE: &str = "/sbin/init";
const TARGET_NAME: &str = "kastellan-microvm-init";

/// The arguments must name the path INSIDE the image, not the name of the
/// build product. The two differ for the binary that is in every image (the
/// init is renamed to `/sbin/init`), so a reader that used the build product's
/// name would look for a path no image holds, and find nothing, for ever.
#[test]
fn the_debugfs_argv_reads_the_in_image_path() {
    let argv = debugfs_argv(Path::new("/img/kv-demo.ext4"), IN_IMAGE);
    assert_eq!(
        argv,
        vec!["-R".to_string(), format!("cat {IN_IMAGE}"), "/img/kv-demo.ext4".to_string()]
    );
    assert!(!argv.iter().any(|a| a.contains(TARGET_NAME)), "must not use the target name");
}

/// `cat` writes to stdout, which is the whole reason there is no temp file:
/// the first version wrote `dump <path> <outfile>` into `$TMPDIR`, and
/// `debugfs` splits the `-R` string on whitespace, so a `$TMPDIR` with a space
/// in it produced a malformed request on that host.
#[test]
fn the_debugfs_argv_names_no_output_path() {
    let argv = debugfs_argv(Path::new("/img/kv-demo.ext4"), "/sbin/init");
    assert_eq!(argv[1], "cat /sbin/init", "one operand, so no path can need quoting: {argv:?}");
}

/// `debugfs` prints its version on stderr before it says anything useful, so
/// the banner must not become the operator's diagnosis.
#[test]
fn the_debugfs_complaint_drops_the_version_banner() {
    let stderr = b"debugfs 1.47.0 (5-Feb-2023)\n/sbin/nope: File not found by ext2_lookup \n";
    assert_eq!(debugfs_complaint(stderr), "/sbin/nope: File not found by ext2_lookup");
}

/// A reader that says nothing at all must still give a sentence: an empty
/// detail would be printed as an empty pair of brackets.
#[test]
fn the_debugfs_complaint_is_never_empty() {
    assert!(!debugfs_complaint(b"").is_empty());
    assert!(!debugfs_complaint(b"debugfs 1.47.0 (5-Feb-2023)\n").is_empty());
}

/// The banner must not be told by a version number, or the next e2fsprogs
/// release becomes somebody's diagnosis. `debugfs`'s own complaints use a
/// colon, so the space is what tells the two apart.
#[test]
fn the_debugfs_complaint_drops_a_future_version_banner_too() {
    let stderr = b"debugfs 2.0.1 (1-Jan-2030)\ncat: Filesystem not open\n";
    assert_eq!(debugfs_complaint(stderr), "cat: Filesystem not open");
    // ...but a real complaint that begins `debugfs:` must be kept.
    assert_eq!(debugfs_complaint(b"debugfs: boom\n"), "debugfs: boom");
}

#[test]
fn the_digest_is_lower_case_hex_of_sha256() {
    // The well-known digest of the empty input.
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
}

/// How a run of `debugfs` that gave nothing to look at is read. Only "not
/// found" means the host has no reader; every other way is "no answer this
/// time", and none of them is a finding about the image.
#[test]
fn a_run_that_gave_no_answer_is_neither_a_missing_reader_nor_an_unreadable_image() {
    use crate::bounded_command::TimedOut;
    use std::io::{Error, ErrorKind};
    use std::time::Duration;

    assert_eq!(run_failure(ProbeFailure::Spawn(Error::from(ErrorKind::NotFound))), ReadFailure::NoReader);

    let no_answer = |failure: ProbeFailure| match run_failure(failure) {
        ReadFailure::NoAnswer { detail } => detail,
        other => panic!("expected NoAnswer, got {other:?}"),
    };
    // Found and not startable (not executable, out of processes).
    let denied = no_answer(ProbeFailure::Spawn(Error::from(ErrorKind::PermissionDenied)));
    assert!(denied.contains("could not be started"), "{denied}");
    let again = no_answer(ProbeFailure::Spawn(Error::from(ErrorKind::WouldBlock)));
    assert!(again.contains("could not be started"), "{again}");
    // Ran, and its output could not be read to the end.
    let unread = no_answer(ProbeFailure::Unread(Error::from(ErrorKind::BrokenPipe)));
    assert!(unread.contains("could not be read"), "{unread}");
    // Ran, and did not finish inside its budget.
    let wedged = no_answer(ProbeFailure::Wedged(TimedOut {
        budget: Duration::from_secs(10),
        partial_stderr: String::new(),
    }));
    assert!(wedged.contains("debugfs -R cat"), "{wedged}");
}
