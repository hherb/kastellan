//! A worker set to run in a micro-VM is started only if its rootfs image holds
//! the worker this host would run (issue 1124, item 8).
//!
//! The rule is unit-tested (`core/src/workers/rootfs_freshness/tests.rs`) and
//! so is its place among the registry's screens
//! (`core/src/registry_build/tests/stale_rootfs.rs`), both with a faked read of
//! the image. This file proves what a fake cannot: that the **daemon** hands
//! the registry and the Matrix boot the real reader, and that the reader works
//! from the daemon's own environment. It starts the real `kastellan` five times
//! against real ext4 images and reads its log.
//!
//! No VM is booted. Registering a tool spawns nothing, and the one boot that
//! would go on to start a Matrix worker is the one that must refuse to. So
//! this needs Postgres (the registry is built after the database is up) and
//! `e2fsprogs`, but neither KVM nor Firecracker.
//!
//! Linux only: no other build has a worker that runs in a Firecracker micro-VM.

use std::path::{Path, PathBuf};
use std::process::Child;
use std::time::{Duration, Instant};

use kastellan_core::channel::boot_supervisor::CHANNEL_DISABLED_LOG_PHRASE;
use kastellan_core::workers::rootfs_freshness::host_copy;
use kastellan_tests_common::microvm::tiny_ext4_image;
use kastellan_tests_common::skip::PG_KNOB;
use kastellan_tests_common::{
    init_pg_cluster, pg_bin_dir_or_skip, skip_if_no_supervisor, unique_suffix, unique_temp_root,
    PathGuard, PG_BRING_UP_TIMEOUT_SECS,
};

use super::{read_until, spawn_daemon_with};

/// Where the web-fetch worker is inside its image
/// (`core/src/workers/web_fetch.rs`, `MICROVM_WORKER_BIN`).
const WEB_FETCH_IN_IMAGE: &str = "/usr/local/bin/kastellan-worker-web-fetch";

/// Where the Matrix worker is inside its image
/// (`core/src/channel/matrix/policy.rs`, `MATRIX_MICROVM_WORKER_BIN`).
const MATRIX_IN_IMAGE: &str = "/usr/local/bin/kastellan-worker-matrix";

/// The daemon logs this right after the registry is built, so every line a
/// tool's registration writes is before it.
const AFTER_THE_REGISTRY: &str = r#""message":"sift""#;

/// The deployed daemon's kind of `PATH`: `debugfs` is in `/usr/sbin`.
const PATH_WITH_DEBUGFS: &str = "/usr/sbin:/usr/bin:/sbin:/bin";

/// A `Child` is not killed on drop; this one is, so a failed assertion does not
/// leave a daemon running.
struct KillOnDrop(Child);
impl Drop for KillOnDrop {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The host's copy of the worker at `in_image`, as the daemon under test would
/// choose it, with its bytes. `None` after one `[SKIP]` line when it is not
/// built (a failure under the Postgres knob, like every other thing this test
/// needs).
///
/// The path is asked of the daemon's own rule
/// (`rootfs_freshness::host_copy`: beside the daemon, or the release build's
/// for a debug daemon in a checkout), so this test and the daemon cannot come
/// to look at two files.
fn host_worker_or_skip(in_image: &str) -> Option<(PathBuf, Vec<u8>)> {
    let daemon = PathBuf::from(env!("CARGO_BIN_EXE_kastellan"));
    let reference = host_copy(daemon.parent(), Path::new(in_image), &|p| p.is_dir())
        .expect("the daemon binary is in a directory");
    match std::fs::read(&reference) {
        Ok(bytes) => Some((reference, bytes)),
        Err(e) => PG_KNOB.report_unmet(
            PG_KNOB.action(),
            &format!(
                "no worker at {} to compare an image with ({e}): build the workspace, or run \
                 bash scripts/build-release.sh if target/release exists",
                reference.display()
            ),
        ),
    }
}

/// Start the daemon with `settings` added to its environment, and give back
/// its log up to the first line that holds `until`.
///
/// The daemon is given the checkout's prompts, which it otherwise looks for in
/// its working directory: without them it exits right after the registry is
/// built, before it comes to its channels.
fn boot_log(data_dir: &Path, home: &Path, settings: &[(&str, String)], until: &str) -> Vec<String> {
    let prompts = Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("workspace root").join("prompts");
    let mut all = vec![("KASTELLAN_PROMPTS_DIR", prompts.display().to_string())];
    all.extend(settings.iter().cloned());
    let (child, rx) = spawn_daemon_with(data_dir, home, &all);
    let mut child = KillOnDrop(child);
    let mut seen = Vec::new();
    // Migrations run on the first boot; generous for a loaded sweep.
    let deadline = Instant::now() + Duration::from_secs(90);
    let reached = read_until(&rx, &mut seen, until, deadline);
    let exited = child.0.try_wait().expect("poll kastellan");
    drop(child);
    if !reached {
        // What the daemon said between the deadline and the kill.
        while let Ok(line) = rx.recv_timeout(Duration::from_secs(1)) {
            seen.push(line);
        }
    }
    assert!(
        reached,
        "the daemon should have logged {until:?} (exited: {exited:?}); its log:\n{}",
        seen.join("\n")
    );
    seen
}

/// The settings that put web-fetch in a micro-VM whose images are in
/// `image_dir`, for a daemon with `path` as its `PATH`.
fn web_fetch_in_a_vm(image_dir: &Path, path: &str) -> Vec<(&'static str, String)> {
    vec![
        ("KASTELLAN_WEB_FETCH_USE_MICROVM", "1".to_string()),
        // A network tool in a micro-VM is registered only with force-routing.
        ("KASTELLAN_EGRESS_FORCE_ROUTING", "1".to_string()),
        ("KASTELLAN_MICROVM_DIR", image_dir.display().to_string()),
        ("PATH", path.to_string()),
    ]
}

/// The lines of `log` that are about web-fetch.
fn about_web_fetch(log: &[String]) -> Vec<&String> {
    log.iter().filter(|l| l.contains("web-fetch")).collect()
}

#[test]
fn a_micro_vm_worker_starts_only_when_its_image_holds_the_hosts_copy() {
    if skip_if_no_supervisor() {
        return;
    }
    let Some(bin_dir) = pg_bin_dir_or_skip() else {
        return;
    };
    let Some((web_fetch, worker)) = host_worker_or_skip(WEB_FETCH_IN_IMAGE) else {
        return;
    };
    let Some((matrix, _)) = host_worker_or_skip(MATRIX_IN_IMAGE) else {
        return;
    };

    let root = unique_temp_root("stale-rootfs");
    std::fs::create_dir_all(&root).expect("create scratch root");
    let _root_guard = PathGuard { path: root.clone() };
    // An image named `file` in the directory `root/<dir>`, holding `content`
    // at `in_image`.
    let image = |dir: &str, file: &str, in_image: &str, content: &[u8]| -> Option<PathBuf> {
        let dir = root.join(dir);
        std::fs::create_dir_all(&dir).expect("create image dir");
        let built = tiny_ext4_image(&dir, in_image, content)?;
        std::fs::rename(&built, dir.join(file)).expect("name the image");
        Some(dir)
    };
    // Two image directories. `fresh` holds the host's web-fetch worker.
    // `stale` holds a web-fetch worker that is one byte longer, and a Matrix
    // worker that is some other file altogether.
    let Some(fresh) = image("fresh", "web-fetch.ext4", WEB_FETCH_IN_IMAGE, &worker) else {
        return;
    };
    let mut other = worker.clone();
    other.push(b'!');
    let Some(stale) = image("stale", "web-fetch.ext4", WEB_FETCH_IN_IMAGE, &other) else {
        return;
    };
    if image("stale", "matrix.ext4", MATRIX_IN_IMAGE, b"a Matrix worker of another build").is_none()
    {
        return;
    }

    let init = init_pg_cluster(&bin_dir, "srf-d", "srf-l");
    let data_dir = init.data_dir.clone();
    let _cluster = init.start(
        &format!("kastellan-supervisor-test-pg-srf-{}", unique_suffix()),
        Duration::from_secs(PG_BRING_UP_TIMEOUT_SECS),
    );
    let home = root.join("home");
    std::fs::create_dir_all(&home).expect("create scratch HOME");

    // 1. The image holds the host's worker: the tool registers, and nothing is
    //    said about its image.
    let log =
        boot_log(&data_dir, &home, &web_fetch_in_a_vm(&fresh, PATH_WITH_DEBUGFS), AFTER_THE_REGISTRY);
    let lines = about_web_fetch(&log);
    assert!(
        lines.iter().any(|l| l.contains("registering tool")),
        "web-fetch should register on a fresh image; its lines:\n{lines:#?}"
    );
    assert!(
        !lines.iter().any(|l| l.contains("was not compared") || l.contains("differs from")),
        "nothing to say about a fresh image; its lines:\n{lines:#?}"
    );

    // 2. The image holds another worker: the tool is refused, in words that
    //    name the image, the host's copy and both ways out.
    let log =
        boot_log(&data_dir, &home, &web_fetch_in_a_vm(&stale, PATH_WITH_DEBUGFS), AFTER_THE_REGISTRY);
    let lines = about_web_fetch(&log);
    assert!(
        !lines.iter().any(|l| l.contains("registering tool")),
        "web-fetch must not register on an image of another build; its lines:\n{lines:#?}"
    );
    let refusal = lines
        .iter()
        .find(|l| l.contains("worker misconfigured; skipping"))
        .unwrap_or_else(|| panic!("no refusal for web-fetch; its lines:\n{lines:#?}"));
    for needle in [
        "\"level\":\"ERROR\"",
        "differs from",
        "web-fetch.ext4",
        "KASTELLAN_WEB_FETCH_USE_MICROVM",
        "rebuild-all-rootfs.sh",
        &web_fetch.display().to_string(),
    ] {
        assert!(refusal.contains(needle), "{needle:?} missing from the refusal: {refusal}");
    }

    // 3. The same image of another build, and a daemon that has no `debugfs`:
    //    it cannot tell, so it says so at WARN and registers the tool. This is
    //    the limit of the check, pinned so that it stays a loud one.
    //
    //    Its PATH is one empty directory, so no host layout can put a
    //    `debugfs` on it.
    let no_programs = root.join("no-programs");
    std::fs::create_dir_all(&no_programs).expect("create an empty PATH dir");
    let log = boot_log(
        &data_dir,
        &home,
        &web_fetch_in_a_vm(&stale, &no_programs.display().to_string()),
        AFTER_THE_REGISTRY,
    );
    let lines = about_web_fetch(&log);
    assert!(
        lines.iter().any(|l| l.contains("registering tool")),
        "web-fetch should register when its image cannot be compared; its lines:\n{lines:#?}"
    );
    let warning = lines
        .iter()
        .find(|l| l.contains("was not compared"))
        .unwrap_or_else(|| panic!("no warning for an image nobody compared; its lines:\n{lines:#?}"));
    for needle in ["\"level\":\"WARN\"", "debugfs", "web-fetch.ext4"] {
        assert!(warning.contains(needle), "{needle:?} missing from the warning: {warning}");
    }

    // 4. A `debugfs` that is there and cannot be started (a file of that name
    //    that is not executable): the daemon learned nothing about the image.
    //    The tool is not registered on an image nobody looked at, and the log
    //    does not call the image broken or the tool misconfigured.
    let broken = root.join("broken-debugfs");
    std::fs::create_dir_all(&broken).expect("create a PATH dir");
    std::fs::write(broken.join("debugfs"), "not a program\n").expect("write a debugfs that cannot run");
    let log = boot_log(
        &data_dir,
        &home,
        &web_fetch_in_a_vm(&fresh, &broken.display().to_string()),
        AFTER_THE_REGISTRY,
    );
    let lines = about_web_fetch(&log);
    assert!(
        !lines.iter().any(|l| l.contains("registering tool")),
        "web-fetch must not register on an image nobody looked at; its lines:\n{lines:#?}"
    );
    let unanswered = lines
        .iter()
        .find(|l| l.contains("could not be looked at"))
        .unwrap_or_else(|| panic!("no line for a reader that gave no answer; its lines:\n{lines:#?}"));
    for needle in ["\"level\":\"ERROR\"", "debugfs could not be started", "web-fetch.ext4"] {
        assert!(unanswered.contains(needle), "{needle:?} missing from the line: {unanswered}");
    }
    assert!(
        !lines.iter().any(|l| l.contains("worker misconfigured") || l.contains("differs from")),
        "nothing is known to be wrong with the image; its lines:\n{lines:#?}"
    );

    // 5. The Matrix channel in a micro-VM, on an image that holds another
    //    worker: the channel is not started and not retried, before any worker
    //    is spawned (so nothing here dials the homeserver, which is not a real
    //    one).
    let matrix_in_a_vm = [
        ("KASTELLAN_MATRIX_HOMESERVER_URL", "https://matrix.example.org".to_string()),
        ("KASTELLAN_MATRIX_USER", "@kastellan:example.org".to_string()),
        ("KASTELLAN_MATRIX_USE_MICROVM", "1".to_string()),
        ("KASTELLAN_MICROVM_DIR", stale.display().to_string()),
        ("PATH", PATH_WITH_DEBUGFS.to_string()),
    ];
    let log = boot_log(&data_dir, &home, &matrix_in_a_vm, CHANNEL_DISABLED_LOG_PHRASE);
    let disabled = log.last().expect("the line that ended the wait");
    for needle in [
        "\"level\":\"ERROR\"",
        "\"channel\":\"matrix\"",
        "differs from",
        "matrix.ext4",
        "KASTELLAN_MATRIX_USE_MICROVM",
        "rebuild-all-rootfs.sh",
        &matrix.display().to_string(),
    ] {
        assert!(disabled.contains(needle), "{needle:?} missing from the line: {disabled}");
    }
}
