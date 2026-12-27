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
/// Three causes, kept apart because they call for different answers. The
/// first two say nothing about the image; the third is evidence about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReadFailure {
    /// There is no `debugfs` on this host, so **no** image can be read here.
    ///
    /// Told apart from [`ReadFailure::Unreadable`] by how the spawn failed
    /// (`ErrorKind::NotFound`), never by reading the command's output.
    NoReader,
    /// There is a `debugfs`, and this time it gave no answer: it could not be
    /// started (out of processes, not executable), it did not finish inside
    /// its budget, or its output could not be read to the end. `detail` says
    /// which, for the operator.
    ///
    /// ⚠️ Not [`ReadFailure::NoReader`]: a reader that hangs exists, and read
    /// as "no reader" a stuck read would pass every image on the host. And
    /// not [`ReadFailure::Unreadable`]: nothing was learned about the image,
    /// and the same question may be answered a minute later. A caller that
    /// tells an operator "the image is corrupt, build it again" on this is
    /// sending them to a ten-minute build that mends nothing.
    NoAnswer {
        /// What went wrong with the run.
        detail: String,
    },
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
/// nothing. A run that gave no answer is [`ReadFailure::NoAnswer`]
/// ([`run_failure`]), never a finding about the image. **Measured on the DGX:** reading a 398 032-byte file back takes
/// 0.01 s at most, even from a 1.3 GB image.
pub fn file_sha256(image: &Path, in_image: &str) -> Result<String, ReadFailure> {
    let mut cmd = std::process::Command::new("debugfs");
    cmd.args(debugfs_argv(image, in_image));
    let output = probe_output(&mut cmd, PROBE_BUDGET).map_err(run_failure)?;
    if output.stdout.is_empty() {
        return Err(ReadFailure::Unreadable { detail: debugfs_complaint(&output.stderr) });
    }
    Ok(sha256_hex(&output.stdout))
}

/// Why a run of `debugfs` gave no output to look at. Pure.
///
/// * Not found on `PATH`: [`ReadFailure::NoReader`]. Told by the kind of the
///   spawn error, never by reading output.
/// * Any other way of not starting, a run that did not finish in its budget,
///   and output that could not be read to the end: [`ReadFailure::NoAnswer`].
///
/// Never [`ReadFailure::Unreadable`], which is a finding about the image:
/// that one needs a run that finished ([`file_sha256`]).
pub fn run_failure(failure: ProbeFailure) -> ReadFailure {
    match failure {
        ProbeFailure::Spawn(e) if e.kind() == std::io::ErrorKind::NotFound => ReadFailure::NoReader,
        ProbeFailure::Spawn(e) => {
            ReadFailure::NoAnswer { detail: format!("debugfs could not be started: {e}") }
        }
        ProbeFailure::Unread(e) => {
            ReadFailure::NoAnswer { detail: format!("the output of debugfs could not be read: {e}") }
        }
        ProbeFailure::Wedged(t) => ReadFailure::NoAnswer {
            detail: timed_out_reason(
                "debugfs -R cat",
                &t,
                "the image may be on an unresponsive filesystem, or corrupt enough to stall the \
                 inode walk",
            ),
        },
    }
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
