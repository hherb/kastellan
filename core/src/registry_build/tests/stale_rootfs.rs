//! Assembly tests for a micro-VM image that holds another worker than the
//! host's (issue 1124, item 8), through the real manifests. The rule itself is
//! tested in `workers/rootfs_freshness/tests.rs`; these hold the wiring: which
//! tool is asked about, which three paths, and what each answer costs.
//!
//! Linux only: no other build has a tool that runs in a Firecracker micro-VM.
#![cfg(target_os = "linux")]

use super::*;
use crate::workers::rootfs_freshness::Compared;
use std::cell::RefCell;

/// One question the assembly asked: the image, the worker's path inside it,
/// the host's copy.
type Asked = (PathBuf, String, PathBuf);

/// Assemble one real manifest with `env` (force-routing is on, so that the
/// screen before this one lets a network tool through), the daemon in
/// `/install/bin`, and a host on which every image read answers `found`.
/// Gives back: was the tool registered, the log, and what was asked.
fn assemble_on(
    manifest: &dyn WorkerManifest,
    env: &[(&str, &str)],
    found: Compared,
) -> (bool, String, Vec<Asked>) {
    let get_env = |k: &str| {
        (k == "KASTELLAN_EGRESS_FORCE_ROUTING")
            .then(|| "1".to_string())
            .or_else(|| env.iter().find(|(key, _)| *key == k).map(|(_, v)| v.to_string()))
    };
    let allowlist = |_t: &str| domain_rows(&["example.org"]);
    let exe_dir = PathBuf::from("/install/bin");
    let ctx = ResolveCtx {
        get_env: &get_env,
        exists: &|_p: &Path| true,
        exe_dir: Some(exe_dir.as_path()),
        ..test_ctx(&allowlist)
    };
    let asked: RefCell<Vec<Asked>> = RefCell::new(Vec::new());
    let baked_worker = |image: &Path, in_image: &str, host: &Path| {
        asked.borrow_mut().push((image.to_path_buf(), in_image.to_string(), host.to_path_buf()));
        found.clone()
    };
    let probes = HostProbes { env_is_not_text: &|_key| false, baked_worker: &baked_worker };
    let mut registered = false;
    let log = env_entries::logged(|| {
        let (reg, _loaded, _docs) = assemble_registry_probing(&[manifest], &ctx, &probes);
        registered = reg.lookup(manifest.name()).is_some();
    });
    (registered, log, asked.into_inner())
}

/// Every tool that can run in a micro-VM: its manifest, the settings that put
/// it there, its image, and its worker (the file name is the same inside the
/// image and beside the daemon).
type VmTool = (&'static dyn WorkerManifest, &'static [(&'static str, &'static str)], &'static str, &'static str);
const VM_TOOLS: [VmTool; 5] = [
    (
        &crate::workers::web_fetch::WebFetchManifest,
        &[("KASTELLAN_WEB_FETCH_USE_MICROVM", "1")],
        "web-fetch.ext4",
        "kastellan-worker-web-fetch",
    ),
    (
        &crate::workers::web_search::WebSearchManifest,
        &[
            ("KASTELLAN_WEB_SEARCH_USE_MICROVM", "1"),
            ("KASTELLAN_WEB_SEARCH_ENDPOINT", "https://example.org/search"),
        ],
        "web-search.ext4",
        "kastellan-worker-web-search",
    ),
    (
        &crate::workers::web_research::WebResearchManifest,
        &[
            ("KASTELLAN_WEB_RESEARCH_USE_MICROVM", "1"),
            ("KASTELLAN_WEB_RESEARCH_ENDPOINT", "https://example.org/search"),
        ],
        "web-research.ext4",
        "kastellan-worker-web-research",
    ),
    (
        &crate::workers::python_exec::PythonExecManifest,
        &[("KASTELLAN_PYTHON_EXEC_USE_MICROVM", "1"), ("KASTELLAN_PYTHON_EXEC_ENABLE", "1")],
        "python-exec.ext4",
        "kastellan-worker-python-exec",
    ),
    (
        &crate::workers::browser_driver::BrowserDriverManifest,
        &[("KASTELLAN_BROWSER_DRIVER_USE_MICROVM", "1"), ("KASTELLAN_BROWSER_DRIVER_ENABLE", "1")],
        "browser-driver.ext4",
        "kastellan-worker-browser-driver",
    ),
];

/// The first setting of every tool above is its micro-VM switch, which a
/// refusal names.
fn switch_of(settings: &[(&'static str, &'static str)]) -> &'static str {
    settings[0].0
}

#[test]
fn a_micro_vm_tool_is_asked_about_its_own_image_its_own_worker_and_the_copy_beside_the_daemon() {
    for (manifest, settings, image, worker) in VM_TOOLS {
        let (registered, log, asked) = assemble_on(manifest, settings, Compared::Same);
        assert!(registered, "{}: {log}", manifest.name());
        assert_eq!(
            asked,
            vec![(
                // The default image directory: the one a spawn boots from.
                PathBuf::from("/var/lib/kastellan/microvm").join(image),
                format!("/usr/local/bin/{worker}"),
                PathBuf::from("/install/bin").join(worker),
            )],
            "{}",
            manifest.name()
        );
        // The same worker in the image: nothing to say.
        assert!(!log.contains("WARN") && !log.contains("ERROR"), "{}: {log}", manifest.name());
    }
}

#[test]
fn the_image_asked_about_is_in_the_directory_the_operator_set() {
    let mut env = VM_TOOLS[0].1.to_vec();
    env.push(("KASTELLAN_MICROVM_DIR", "/srv/images"));
    let (_registered, _log, asked) = assemble_on(VM_TOOLS[0].0, &env, Compared::Same);
    assert_eq!(asked[0].0, PathBuf::from("/srv/images/web-fetch.ext4"));
}

#[test]
fn a_micro_vm_tool_whose_image_holds_another_worker_is_not_registered() {
    for (manifest, settings, image, worker) in VM_TOOLS {
        let (registered, log, _asked) = assemble_on(manifest, settings, Compared::Differs);
        assert!(!registered, "{}: the VM would run another build", manifest.name());
        for needle in ["ERROR", "worker misconfigured; skipping", image, worker, switch_of(settings)]
        {
            assert!(log.contains(needle), "{}: {needle:?} missing from: {log}", manifest.name());
        }
    }
}

#[test]
fn a_micro_vm_tool_whose_image_cannot_be_read_is_not_registered() {
    let (manifest, settings, image, _worker) = VM_TOOLS[0];
    let found = Compared::ImageUnreadable("cat: Filesystem not open".to_string());
    let (registered, log, _asked) = assemble_on(manifest, settings, found);
    assert!(!registered);
    for needle in ["ERROR", "cat: Filesystem not open", image, switch_of(settings)] {
        assert!(log.contains(needle), "{needle:?} missing from: {log}");
    }
}

/// A reader that gave no answer: the tool is not registered on an image nobody
/// looked at, and the log does not call the tool misconfigured or the image
/// broken. It says when the question is asked again.
#[test]
fn a_micro_vm_tool_whose_image_reader_gave_no_answer_is_not_registered_and_not_called_broken() {
    let (manifest, settings, image, _worker) = VM_TOOLS[0];
    let found = Compared::ReaderGaveNoAnswer("debugfs could not be started: EAGAIN".to_string());
    let (registered, log, _asked) = assemble_on(manifest, settings, found);
    assert!(!registered);
    for needle in [
        "ERROR",
        "debugfs could not be started: EAGAIN",
        image,
        switch_of(settings),
        "until the daemon is restarted",
    ] {
        assert!(log.contains(needle), "{needle:?} missing from: {log}");
    }
    for wrong in ["misconfigured", "corrupt"] {
        assert!(!log.contains(wrong), "{wrong:?} in: {log}");
    }
}

/// Nothing compared and nothing seen to be wrong: the tool registers, and the
/// log says that its image was not checked.
#[test]
fn a_micro_vm_tool_whose_image_could_not_be_compared_registers_with_a_warning() {
    for found in [
        Compared::NoHostCopy,
        Compared::NoImageReader,
        Compared::HostCopyUnreadable("Permission denied".to_string()),
    ] {
        let (manifest, settings, image, _worker) = VM_TOOLS[0];
        let (registered, log, _asked) = assemble_on(manifest, settings, found.clone());
        assert!(registered, "{found:?}: {log}");
        assert!(!log.contains("ERROR"), "{found:?}: {log}");
        for needle in ["WARN", "was not compared", image] {
            assert!(log.contains(needle), "{found:?}: {needle:?} missing from: {log}");
        }
    }
}

/// A tool in the host sandbox runs the binary beside the daemon, so there is no
/// image to ask about, and none is read.
#[test]
fn a_tool_in_the_host_sandbox_is_not_asked_about_an_image() {
    // No setting puts either of them in a micro-VM.
    let host_mode: [&dyn WorkerManifest; 2] =
        [&crate::workers::web_fetch::WebFetchManifest, &crate::workers::shell_exec::ShellExecManifest];
    for manifest in host_mode {
        // `Differs` would refuse it, if it were asked.
        let (registered, log, asked) = assemble_on(manifest, &[], Compared::Differs);
        assert!(asked.is_empty(), "{}: {asked:?}", manifest.name());
        assert!(registered, "{}: {log}", manifest.name());
    }
}

/// A micro-VM tool that the screen before this one refuses is not asked about
/// its image: the refusal that needs no read of the host comes first, and one
/// tool is refused once.
#[test]
fn a_tool_already_refused_is_not_asked_about_its_image() {
    let (manifest, settings, _image, _worker) = VM_TOOLS[0];
    // Force-routing is off here, so `assemble_on` (which turns it on) is not
    // used: a network tool in a micro-VM cannot boot without the proxy.
    let env = settings.to_vec();
    let get_env = |k: &str| env.iter().find(|(key, _)| *key == k).map(|(_, v)| v.to_string());
    let allowlist = |_t: &str| domain_rows(&["example.org"]);
    let exe_dir = PathBuf::from("/install/bin");
    let ctx = ResolveCtx {
        get_env: &get_env,
        exists: &|_p: &Path| true,
        exe_dir: Some(exe_dir.as_path()),
        ..test_ctx(&allowlist)
    };
    let asked = RefCell::new(0usize);
    let baked_worker = |_: &Path, _: &str, _: &Path| {
        *asked.borrow_mut() += 1;
        Compared::Differs
    };
    let probes = HostProbes { env_is_not_text: &|_key| false, baked_worker: &baked_worker };
    let (reg, _loaded, _docs) = assemble_registry_probing(&[manifest], &ctx, &probes);
    assert!(reg.lookup(manifest.name()).is_none());
    assert_eq!(*asked.borrow(), 0);
}
