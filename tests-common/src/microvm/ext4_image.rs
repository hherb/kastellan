//! A small ext4 image for a test that must read one, and the tests of the
//! reader itself against a real image.
//!
//! The reader is [`kastellan_sandbox::ext4_read`]. Its real-image tests are
//! here because a host without `e2fsprogs` has to skip them in the one shared
//! wording, and the sandbox crate cannot reach [`crate::skip`] on Linux. They
//! are compiled on Linux only: macOS has no `mkfs.ext4`, so there they could
//! only add a `[SKIP]` line each to every sweep, about images no macOS backend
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

/// The size, in MiB, of an image that is to hold one file of `content_len`
/// bytes. Pure.
///
/// A quarter more than the file, plus 16 MiB. An ext4 filesystem keeps tables
/// of its own (inodes, bitmaps, reserved blocks) that grow with its size, so a
/// fixed margin runs out: with 8 MiB over the file, `mkfs.ext4 -d` failed
/// ("Could not allocate block") on the debug build of a worker, 116 MB, which
/// is what the daemon e2e puts in an image in a checkout without a release
/// build. **Measured on the DGX:** that file does not fit in 118M and fits in
/// 124M (5 % over); a quarter leaves room for a host whose `mkfs.ext4` has
/// other defaults.
pub fn image_size_mib(content_len: usize) -> u64 {
    const MIB: u64 = 1024 * 1024;
    let len = content_len as u64;
    (len + len / 4).div_ceil(MIB) + 16
}

/// Build an ext4 image under `dir` that holds `content` at the absolute path
/// `in_image`, the way the rootfs scripts build theirs (`mkfs.ext4 -d`: no
/// root, no mount).
///
/// The image is `dir/tiny.ext4`; a second call with the same `dir` writes over
/// it, so a caller that wants two images there renames the first. The image
/// holds `content` and nothing else: each call stages its file in a directory
/// of its own and removes it. (With one shared staging directory, a second
/// image built in the same `dir` was also given the first one's file, and a
/// small image then failed to hold a large worker.)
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
    let stage = dir.join(format!("stage-{}", crate::unique_suffix()));
    let file = stage.join(in_image.trim_start_matches('/'));
    let parent = file.parent().expect("an absolute in-image path has a parent");
    std::fs::create_dir_all(parent).expect("stage dir");
    std::fs::write(&file, content).expect("stage file");
    let image = dir.join("tiny.ext4");
    let size = format!("{}M", image_size_mib(content.len()));
    // Journal-less, as every rootfs image is (see `build-rootfs.sh`).
    let mut mkfs = Command::new("mkfs.ext4");
    mkfs.args(["-q", "-F", "-O", "^has_journal", "-d"]).arg(&stage).arg(&image).arg(size);
    let output = probe_output(&mut mkfs, PROBE_BUDGET).expect("mkfs.ext4 did not answer");
    // Before the assertion: a failed build must not leave its file behind for
    // the next one either.
    let _ = std::fs::remove_dir_all(&stage);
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

    #[test]
    fn the_image_grows_with_its_file_by_more_than_a_fixed_margin() {
        const MIB: usize = 1024 * 1024;
        assert_eq!(image_size_mib(0), 16);
        assert_eq!(image_size_mib(1), 17);
        assert_eq!(image_size_mib(100 * MIB), 141);
        // The debug build of the web-fetch worker, which did not fit in 118M.
        assert_eq!(image_size_mib(115_922_856), 155);
    }

    /// The size rule against the real `mkfs.ext4`, with a file as large as a
    /// worker's debug build: 120 MiB of bytes that are not zero (a run of
    /// zeros may be stored as a hole and need no blocks). Only that the image
    /// is built: `tiny_ext4_image` panics when `mkfs.ext4` fails.
    #[test]
    fn a_file_as_large_as_a_debug_worker_fits_in_its_image() {
        let (dir, _guard) = scratch();
        let content = vec![0xa5u8; 120 * 1024 * 1024];
        let Some(image) = tiny_ext4_image(&dir, "/usr/local/bin/worker", &content) else {
            return;
        };
        assert!(image.is_file());
    }

    /// Two images built one after the other in one directory: the second holds
    /// its own file only. The first is far larger than the second image, so a
    /// second build that was also given the first one's file would fail, as
    /// the daemon e2e did in a checkout without a release build.
    #[test]
    fn a_second_image_in_the_same_directory_holds_only_its_own_file() {
        let (dir, _guard) = scratch();
        let large = vec![0xa5u8; 40 * 1024 * 1024];
        let Some(first) = tiny_ext4_image(&dir, "/usr/local/bin/large", &large) else {
            return;
        };
        std::fs::rename(&first, dir.join("first.ext4")).unwrap();
        let second = tiny_ext4_image(&dir, "/usr/local/bin/small", b"small").expect("checked above");
        assert_eq!(file_sha256(&second, "/usr/local/bin/small"), Ok(sha256_hex(b"small")));
        assert!(
            matches!(
                file_sha256(&second, "/usr/local/bin/large"),
                Err(ReadFailure::Unreadable { .. })
            ),
            "the second image must not hold the first one's file"
        );
        // Nothing staged is left behind.
        let left: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with("stage"))
            .collect();
        assert!(left.is_empty(), "{left:?}");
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
