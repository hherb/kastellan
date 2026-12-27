//! Does a micro-VM image hold the worker this daemon was built with?
//! (issue 1124, item 8)
//!
//! # The fault
//!
//! A worker that runs in a Firecracker micro-VM is not started from the host's
//! copy of its binary. The rootfs image holds a **copy**, taken when the image
//! was built (`scripts/workers/microvm/build-*-rootfs.sh`), and the VM runs
//! that one. A change to a worker therefore reaches the VM only when its image
//! is built again, and until this module nothing at run time said so: after an
//! upgrade the daemon ran new code, its micro-VM ran the old worker, and both
//! reported healthy. Some rules live in the worker itself (which page a web
//! worker may fetch, for one), so an old worker is an old rule.
//!
//! The test harness has had this check since issue #667, for the images the
//! e2e suites boot. It is a test-time gate; a deployed daemon never ran it.
//!
//! # The check
//!
//! When the daemon is about to register a tool that runs in a micro-VM (and
//! when it is about to start the Matrix worker in one), it reads the worker
//! binary **out of the image** and compares it, by sha256, with the host's
//! copy of the same worker: the file of that name beside the daemon, which is
//! the one the host sandbox would run. `scripts/build-release.sh` produces
//! both, so after a correct upgrade they are the same bytes.
//!
//! | What was found ([`Compared`]) | What happens ([`Verdict`]) |
//! | --- | --- |
//! | the same bytes | the worker starts |
//! | other bytes | **refused**: the image is of another build |
//! | the reader ran and got no worker out of the image | **refused**: missing, cut short, corrupt, or another tool's image |
//! | the host has no copy, or it cannot be read | a warning; the worker starts |
//! | the host has no `debugfs` | a warning; the worker starts |
//! | there is a `debugfs` and it gave no answer this time | **not answered**: the worker is not started on it, and the question can be asked again |
//!
//! The two warning rows do not refuse because they are no evidence about the
//! image: nothing was compared, and nothing will be on this host. They are the
//! same split the test gate makes (`tests-common/src/microvm/freshness.rs`),
//! and for the same reason: a check that refuses a correct image is a check
//! that gets removed.
//!
//! The last row is its own verdict ([`Verdict::Unanswered`]) because it is
//! neither. A reader that hung or could not be started says nothing about the
//! image, so calling the image corrupt would send the operator to a rebuild
//! that mends nothing. But it is a reader that exists, so passing the image
//! would let a stuck read wave every image through. The worker is not started
//! on an image nobody looked at, and each caller says how the question gets
//! asked again: the Matrix boot tries again by itself, a tool is asked at the
//! next start of the daemon.
//!
//! # What it reads, and what it does not
//!
//! The **content** of the image, never a date and never a note beside it. An
//! mtime rule was measured for #667 and refused six correct images (cargo had
//! relinked an unchanged binary). A stamp file beside the image would be a
//! second thing that can be out of step with the first.
//!
//! Only the worker binary is compared. **Not compared:** the guest init
//! (`/sbin/init`; an installed host has no copy of it), the interpreter and
//! the Python sources an image may hold (python-exec's `python3`, the
//! browser-driver's worker, which is Python and has no binary on the host, so
//! its image is always reported as not compared), and the Apple `container`
//! image on macOS, which is not ext4. The test gate covers the init; the rest
//! is open (issue 1138).
//!
//! # What it is not
//!
//! Not a defence against someone who can write to the image directory. That
//! is the agent's own OS user, who can as well replace the binaries beside the
//! daemon. This check tells an operator that an upgrade is half done.

use std::path::{Path, PathBuf};

use kastellan_sandbox::ext4_read::{file_sha256, sha256_hex, ReadFailure};

/// Builds every micro-VM image again. Named in a refusal; held against the
/// repository by `the_scripts_a_refusal_names_exist`.
pub const REBUILD_ALL_SCRIPT: &str = "scripts/workers/microvm/rebuild-all-rootfs.sh";

/// The one producer of `target/release/`, which every image is built from.
/// Named in a refusal; held against the repository by the same test.
pub const RELEASE_BUILD_SCRIPT: &str = "scripts/build-release.sh";

/// The question: one worker binary inside one image, and the host's copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BakedWorker {
    /// The rootfs image on the host, e.g. `/var/lib/kastellan/microvm/web-fetch.ext4`.
    pub image: PathBuf,
    /// The worker's absolute path **inside** the image, e.g.
    /// `/usr/local/bin/kastellan-worker-web-fetch`. It is the program the VM
    /// is told to run, so it is the file whose age matters.
    pub in_image: String,
    /// The host's copy of that worker ([`host_copy`]). `None` when the daemon
    /// could not tell where its own binary is, so there is nowhere to look.
    pub host_copy: Option<PathBuf>,
}

/// What comparing the two copies found. Produced by [`compare`], which does
/// the reading; decided on by [`verdict`], which is pure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Compared {
    /// Both were read and are the same bytes.
    Same,
    /// Both were read and they differ.
    Differs,
    /// The host has no file where its copy should be.
    NoHostCopy,
    /// The host's copy is there and could not be read. Holds the error.
    HostCopyUnreadable(String),
    /// This host has no `debugfs`, so no image can be read on it.
    NoImageReader,
    /// The reader ran and did not get the worker out of this image. Holds the
    /// reader's own words.
    ImageUnreadable(String),
    /// There is a reader, and this time it gave no answer (it could not be
    /// started, or did not finish). Holds what went wrong with the run.
    /// Nothing was learned about the image.
    ReaderGaveNoAnswer(String),
}

/// What the daemon does about one image.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    /// The image holds the host's worker. Nothing to say.
    Fresh,
    /// Nothing could be compared, and nothing was seen to be wrong. The worker
    /// starts; `why` is logged as a warning.
    Unchecked {
        /// One sentence for the log.
        why: String,
    },
    /// The image holds another worker, or none that could be read. The worker
    /// is not started; `detail` says why and what to do.
    Refused {
        /// What is logged as the error.
        detail: String,
    },
    /// The reader gave no answer, so nothing is known about the image. The
    /// worker is not started on it now, and the question may be asked again:
    /// unlike [`Verdict::Refused`], this can pass by itself. `detail` says
    /// what happened; the caller adds how it is asked again.
    Unanswered {
        /// What is logged as the error.
        detail: String,
    },
}

/// The setting that puts `worker` in a micro-VM: every one is named after its
/// worker (`KASTELLAN_WEB_FETCH_USE_MICROVM`). A refusal names it, because
/// removing it is one of the two ways out. Pure.
///
/// `registry_build`'s test `a_micro_vm_network_tool_registers_only_with_force_routing`
/// holds the name built here against each manifest that has one.
pub fn vm_switch(worker: &str) -> String {
    format!("KASTELLAN_{}_USE_MICROVM", worker.replace('-', "_").to_uppercase())
}

/// The directory that holds the worker binaries the images were built from,
/// for a daemon whose own binary is in `exe_dir`. Pure: `is_dir` is the probe.
///
/// * **An installed daemon, and a release build in a checkout:** `exe_dir`
///   itself. `kastellan-cli install` copies the binaries of one release build
///   side by side, and the images are built from that same build.
/// * **A debug build in a checkout** (`target/debug`): the `release` directory
///   beside it, when there is one. Every image is built from `target/release`
///   (the build scripts run `scripts/build-release.sh`), so the debug workers
///   beside a debug daemon are bytes no image ever holds. Compared with those,
///   every correct image would be refused, and the refusal would send a
///   developer to rebuild images that are right.
pub fn reference_dir(exe_dir: &Path, is_dir: &dyn Fn(&Path) -> bool) -> PathBuf {
    if exe_dir.file_name().is_some_and(|name| name == "debug") {
        if let Some(release) = exe_dir.parent().map(|target| target.join("release")) {
            if is_dir(&release) {
                return release;
            }
        }
    }
    exe_dir.to_path_buf()
}

/// Where the host's copy of the worker at `in_image` is: the file of the same
/// name in [`reference_dir`]. `None` when `exe_dir` is not known, or when
/// `in_image` has no file name. Pure.
pub fn host_copy(
    exe_dir: Option<&Path>,
    in_image: &Path,
    is_dir: &dyn Fn(&Path) -> bool,
) -> Option<PathBuf> {
    let name = in_image.file_name()?;
    Some(reference_dir(exe_dir?, is_dir).join(name))
}

/// Read both copies and compare them. The one function of this module that
/// touches the host.
///
/// The host's copy is read first, and the image only if that worked: without
/// something to compare with, what the image holds changes nothing, so the
/// answer is "no host copy" whatever state the image is in.
pub fn compare(image: &Path, in_image: &str, host_copy: &Path) -> Compared {
    let on_host = match std::fs::read(host_copy) {
        Ok(bytes) => sha256_hex(&bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Compared::NoHostCopy,
        Err(e) => return Compared::HostCopyUnreadable(e.to_string()),
    };
    match file_sha256(image, in_image) {
        Ok(baked) if baked == on_host => Compared::Same,
        Ok(_) => Compared::Differs,
        Err(ReadFailure::NoReader) => Compared::NoImageReader,
        Err(ReadFailure::NoAnswer { detail }) => Compared::ReaderGaveNoAnswer(detail),
        Err(ReadFailure::Unreadable { detail }) => Compared::ImageUnreadable(detail),
    }
}

/// Decide about one image: ask `probe` (in production, [`compare`]) and judge
/// its answer with [`verdict`]. With no host copy to name, `probe` is not
/// called.
///
/// `worker` is the name the operator knows the worker by (a tool's name, or
/// `matrix`), `switch` the setting that put it in a micro-VM ([`vm_switch`]).
pub fn check(
    worker: &str,
    switch: &str,
    baked: &BakedWorker,
    probe: &dyn Fn(&Path, &str, &Path) -> Compared,
) -> Verdict {
    match &baked.host_copy {
        Some(host) => verdict(worker, switch, baked, &probe(&baked.image, &baked.in_image, host)),
        None => Verdict::Unchecked {
            why: format!(
                "{} the daemon could not tell its own directory, so it does not know where \
                 this host's copy of that worker is. {NOT_COMPARED_TAIL}",
                not_compared_head(worker, baked)
            ),
        },
    }
}

/// The decision, from what [`compare`] found. Pure.
///
/// The module's table is this function. A refusal names both copies by path
/// (so that an operator can hash them), and both ways out.
pub fn verdict(worker: &str, switch: &str, baked: &BakedWorker, compared: &Compared) -> Verdict {
    let image = baked.image.display();
    let in_image = &baked.in_image;
    let host = baked.host_copy.as_deref().map(|p| p.display().to_string()).unwrap_or_default();
    let ways_out = format!(
        "Build the images again from the tree this daemon was built from (bash \
         {REBUILD_ALL_SCRIPT}), or remove {switch} to run {worker} in the host sandbox."
    );
    let unchecked = |cause: String| Verdict::Unchecked {
        why: format!("{} {cause} {NOT_COMPARED_TAIL}", not_compared_head(worker, baked)),
    };
    match compared {
        Compared::Same => Verdict::Fresh,
        Compared::Differs => Verdict::Refused {
            detail: format!(
                "{switch} puts {worker} in a micro-VM, and the copy of the worker inside its \
                 image ({in_image} in {image}) differs from {host}, this host's copy of it. \
                 The VM would run other code than this daemon was built with, so {worker} is \
                 not started. {ways_out} In a checkout, run bash \
                 {RELEASE_BUILD_SCRIPT} first: a narrower `cargo build --release` changes a \
                 binary's bytes without a change of its source."
            ),
        },
        Compared::ImageUnreadable(reader) => Verdict::Refused {
            detail: format!(
                "{switch} puts {worker} in a micro-VM, and {in_image} could not be read out of \
                 its image {image}: {reader}. The image is missing, cut short or corrupt, or it \
                 is another worker's image, so {worker} is not started. {ways_out}"
            ),
        },
        Compared::ReaderGaveNoAnswer(run) => Verdict::Unanswered {
            detail: format!(
                "{switch} puts {worker} in a micro-VM, and the worker inside its image \
                 ({in_image} in {image}) could not be compared with {host}: {run}. That says \
                 nothing about the image, good or bad, so {worker} is not started on it. If \
                 the same happens again, look at the filesystem the image is on before \
                 anything else. {ways_out}"
            ),
        },
        Compared::NoHostCopy => unchecked(format!("there is no {host} to compare it with.")),
        Compared::HostCopyUnreadable(error) => {
            unchecked(format!("{host}, the copy to compare it with, could not be read: {error}."))
        }
        Compared::NoImageReader => unchecked(
            "this host has no debugfs (package e2fsprogs), so no image can be read on it."
                .to_string(),
        ),
    }
}

/// How every "not compared" warning begins: which worker, which image.
fn not_compared_head(worker: &str, baked: &BakedWorker) -> String {
    format!(
        "{worker} runs in a micro-VM, and the worker inside its image {} was not compared \
         with this host's copy:",
        baked.image.display()
    )
}

/// How every "not compared" warning ends: what that leaves open.
const NOT_COMPARED_TAIL: &str =
    "The image may hold other code than this daemon was built with.";

#[cfg(test)]
mod tests;
