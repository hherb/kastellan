//! A small ext4 image for a test that must read one, and the tests of the
//! reader itself against a real image.
//!
//! The reader is [`kastellan_sandbox::ext4_read`]. Its real-image tests are
//! here because a host without `e2fsprogs` has to skip them in the one shared
//! wording, and the sandbox crate cannot reach [`crate::skip`] on Linux. They
//! are compiled on Linux only: macOS has no `mkfs.ext4`, so there they could
//! only add three `[SKIP]` lines to every sweep, about images no macOS backend
//! boots.
//! The daemon's boot check is tested with the same image
//! (`core/src/workers/rootfs_freshness/tests.rs`).

use std::path::{Path, PathBuf};
use std::process::Command;

use kastellan_sandbox::bounded_command::{probe_output, PROBE_BUDGET};

/// `true` when `program` can be started on this host. Bounded like every
/// other host probe (#690).
fn runs(program: &str) -> bool {
    probe_output(Command::new(program).arg("-V"), PROBE_BUDGET).is_ok()
}

/// Build an ext4 image under `dir` that holds `content` at the absolute path
/// `in_image`, the way the rootfs scripts build theirs (`mkfs.ext4 -d`: no
/// root, no mount).
///
/// `None`, after one `[SKIP]` line, on a host without `mkfs.ext4` or without
/// `debugfs`: such a host can neither build an image nor read one, so the
/// caller has nothing to test and returns.
pub fn tiny_ext4_image(dir: &Path, in_image: &str, content: &[u8]) -> Option<PathBuf> {
    if !runs("mkfs.ext4") || !runs("debugfs") {
        eprint!(
            "{}",
            crate::skip::skip_line(
                "no mkfs.ext4 or no debugfs on this host (e2fsprogs), so no ext4 image is \
                 built or read"
            )
        );
        return None;
    }
    let stage = dir.join("stage");
    let file = stage.join(in_image.trim_start_matches('/'));
    let parent = file.parent().expect("an absolute in-image path has a parent");
    std::fs::create_dir_all(parent).expect("stage dir");
    std::fs::write(&file, content).expect("stage file");
    let image = dir.join("tiny.ext4");
    // Room for the file and for the filesystem's own tables: a test may put a
    // whole worker binary (tens of megabytes) in it.
    let size = format!("{}M", content.len() / (1024 * 1024) + 8);
    // Journal-less, as every rootfs image is (see `build-rootfs.sh`).
    let mut mkfs = Command::new("mkfs.ext4");
    mkfs.args(["-q", "-F", "-O", "^has_journal", "-d"]).arg(&stage).arg(&image).arg(size);
    let output = probe_output(&mut mkfs, PROBE_BUDGET).expect("mkfs.ext4 did not answer");
    assert!(
        output.status.success(),
        "mkfs.ext4 failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Some(image)
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use kastellan_sandbox::ext4_read::{file_sha256, sha256_hex, ReadFailure};

    /// Content that would show a reader that is not byte-exact: every byte
    /// value, NUL, CR and LF among them, over more than one block.
    fn every_byte() -> Vec<u8> {
        (0..=255u8).cycle().take(20_000).collect()
    }

    /// A directory of this test's own, removed when the guard is dropped.
    /// The crate's own helpers and not the `tempfile` crate: one more
    /// dev-dependency here would change `Cargo.lock`.
    fn scratch() -> (PathBuf, crate::PathGuard) {
        let dir = crate::unique_temp_root("ext4-image");
        std::fs::create_dir_all(&dir).expect("create a scratch directory");
        (dir.clone(), crate::PathGuard { path: dir })
    }

    #[test]
    fn a_file_is_read_out_of_a_real_image_byte_for_byte() {
        let (dir, _guard) = scratch();
        let content = every_byte();
        let Some(image) = tiny_ext4_image(&dir, "/usr/local/bin/worker", &content) else {
            return;
        };
        assert_eq!(file_sha256(&image, "/usr/local/bin/worker"), Ok(sha256_hex(&content)));
    }

    #[test]
    fn a_path_the_image_does_not_hold_is_unreadable_and_not_a_missing_reader() {
        let (dir, _guard) = scratch();
        let Some(image) = tiny_ext4_image(&dir, "/usr/local/bin/worker", b"worker bytes")
        else {
            return;
        };
        match file_sha256(&image, "/usr/local/bin/another") {
            Err(ReadFailure::Unreadable { detail }) => {
                assert!(!detail.is_empty());
                assert!(!detail.starts_with("debugfs "), "the banner is no diagnosis: {detail}");
            }
            other => panic!("expected Unreadable, got {other:?}"),
        }
    }

    #[test]
    fn a_file_that_is_no_image_and_an_image_that_is_not_there_are_unreadable() {
        let (dir, _guard) = scratch();
        // Built only to learn whether this host has the two programs.
        if tiny_ext4_image(&dir, "/x", b"x").is_none() {
            return;
        }
        let no_image = dir.join("no-image.ext4");
        std::fs::write(&no_image, vec![0x5au8; 64 * 1024]).unwrap();
        let not_there = dir.join("not-there.ext4");
        for image in [no_image, not_there] {
            assert!(
                matches!(file_sha256(&image, "/x"), Err(ReadFailure::Unreadable { .. })),
                "{image:?}"
            );
        }
    }
}
