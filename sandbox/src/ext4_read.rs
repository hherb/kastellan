//! Read one file out of an ext4 image without mounting it, and hash it.
//!
//! Two callers ask the same question, "which worker binary is inside this
//! micro-VM rootfs image?":
//!
//! * the test harness, before a Firecracker e2e boots an image (issue #667:
//!   `tests-common/src/microvm/freshness.rs`), and
//! * the daemon, before it registers a tool that runs in a micro-VM (issue
//!   1124, item 8: `core/src/workers/rootfs_freshness.rs`).
//!
//! The reader lived in the test harness alone until the daemon needed it. It
//! is here, in the crate both depend on, so that there is one copy: two
//! readers that came to differ would let the test gate pass an image the
//! daemon refuses, or the other way round.
//!
//! Not `cfg(linux)`-gated, for the reason [`crate::guest_kernel_pin`] is not:
//! everything here is plain `std` plus one host command, and the pure parts
//! are unit-tested on every host.

use std::path::Path;

use crate::bounded_command::{probe_output, timed_out_reason, ProbeFailure, PROBE_BUDGET};

/// Why a file could not be read out of an image.
///
/// Two causes, kept apart because they call for different answers. The first
/// says nothing about the image; the second is evidence about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadFailure {
    /// There is no `debugfs` on this host, so **no** image can be read here.
    ///
    /// Told apart from [`ReadFailure::Unreadable`] by how the spawn failed
    /// (`ErrorKind::NotFound`), never by reading the command's output.
    NoReader,
    /// The reader ran and did not produce this file: the image is missing,
    /// cut short, corrupt or not ext4, or it has no file at that path.
    /// `detail` is what the reader said, for the operator. Never matched on.
    Unreadable {
        /// The reader's own words.
        detail: String,
    },
}

/// The `debugfs` arguments that write the file `in_image` of `image` to
/// stdout.
///
/// Pure, so that the arguments can be pinned by a test on any host. They are
/// worth pinning: with the arguments written inline, changing `-R` to `-Rx`
/// or `cat` to `dump` left every test green while the check stopped checking
/// (#680 review).
///
/// `cat` writes to **stdout**, which is what makes this safe. The first
/// version used `dump <path> <outfile>` into `$TMPDIR`, and `debugfs` splits
/// the `-R` string on whitespace, so a `$TMPDIR` with a space in it produced a
/// malformed request and no image on that host could be read. There is no
/// second path to quote now, and no temp file to create, race or clean up.
pub fn debugfs_argv(image: &Path, in_image: &str) -> Vec<String> {
    vec!["-R".to_string(), format!("cat {in_image}"), image.display().to_string()]
}

/// sha256 (lower-case hex) of `bytes`. The one producer of the digest format
/// of this module, so both sides of a comparison are spelled the same way.
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(bytes))
}

/// sha256 of the file `in_image` inside the ext4 image `image`, read without
/// mounting it.
///
/// `debugfs -R "cat <path>"` walks the inode and writes the file's blocks to
/// stdout. That costs one read of the file, however large the image is, and
/// needs no root and no loop device. `debugfs` ships with `e2fsprogs`, which
/// the Firecracker backend needs anyway (`mkfs.ext4`, at every spawn that
/// shares a directory), so a host that can run a micro-VM can read its image.
/// Verified on the DGX that `cat` gives back binary content byte for byte, CR,
/// LF and NUL included.
///
/// Every way `debugfs` can fail exits **0** with nothing on stdout: a path
/// that is not there, an image that is not ext4 or cannot be opened, a
/// symlink. So the exit status says nothing, and empty output is the signal.
/// No file this is asked for is empty, so empty output always means the read
/// failed.
///
/// The run is bounded ([`PROBE_BUDGET`], #690): a `debugfs` that never answers
/// would otherwise hold a daemon's start, or a test sweep, for ever and say
/// nothing. **Measured on the DGX:** reading a 398 032-byte file back takes
/// 0.01 s at most, even from a 1.3 GB image.
pub fn file_sha256(image: &Path, in_image: &str) -> Result<String, ReadFailure> {
    let mut cmd = std::process::Command::new("debugfs");
    cmd.args(debugfs_argv(image, in_image));
    let output = match probe_output(&mut cmd, PROBE_BUDGET) {
        Ok(output) => output,
        Err(ProbeFailure::Spawn(e)) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(ReadFailure::NoReader)
        }
        Err(ProbeFailure::Spawn(e) | ProbeFailure::Unread(e)) => {
            return Err(ReadFailure::Unreadable { detail: format!("debugfs: {e}") })
        }
        // ⚠️ A reader that hangs is NOT a host without a reader: it exists,
        // and it says nothing about whether the image is right. Read as
        // `NoReader`, a stuck read would pass every image on the host.
        Err(ProbeFailure::Wedged(t)) => {
            return Err(ReadFailure::Unreadable {
                detail: timed_out_reason(
                    "debugfs -R cat",
                    &t,
                    "the image may be on an unresponsive filesystem, or corrupt enough to stall \
                     the inode walk",
                ),
            })
        }
    };
    if output.stdout.is_empty() {
        return Err(ReadFailure::Unreadable { detail: debugfs_complaint(&output.stderr) });
    }
    Ok(sha256_hex(&output.stdout))
}

/// The last line of `debugfs`'s stderr that says something, for the operator.
///
/// `debugfs` always prints its own version first, so that banner is dropped;
/// what is left is the complaint (`"File not found by ext2_lookup"`,
/// `"Filesystem not open"`). Never matched on: this is prose for the
/// operator, and [`file_sha256`] decides by structure.
///
/// The banner is told by its shape, not by a version number: `"debugfs 1.47.0
/// (…)"` puts a **space** after the name, while `debugfs`'s own complaints
/// put a **colon** there (`"debugfs: …"`). A test for the version's digits
/// would let the banner of a later e2fsprogs become somebody's diagnosis.
pub fn debugfs_complaint(stderr: &[u8]) -> String {
    String::from_utf8_lossy(stderr)
        .lines()
        .map(str::trim)
        .rfind(|l| !l.is_empty() && !l.starts_with("debugfs ") && !l.starts_with("Using EXT2FS"))
        .unwrap_or("no output and no diagnostic from debugfs")
        .to_string()
}

#[cfg(test)]
mod tests;
