//! Assembly tests for settings that do not work: a network tool in a micro-VM
//! without force-routing (issue 1129), a web tool without its endpoint (issue
//! 1128), and a python-exec setting that cannot be read (issue 1130).

use super::*;

/// Assemble one real manifest with these settings, its binary present and
/// `example.org` on its allowlist; the log text beside the answer.
fn assemble_real(manifest: &dyn WorkerManifest, env: &[(&str, &str)]) -> (bool, String) {
    let get_env =
        |k: &str| env.iter().find(|(key, _)| *key == k).map(|(_, value)| value.to_string());
    let allowlist = |_t: &str| domain_rows(&["example.org"]);
    let exe_dir = PathBuf::from("/install/bin");
    let ctx = ResolveCtx {
        get_env: &get_env,
        exists: &|_p: &Path| true,
        exe_dir: Some(exe_dir.as_path()),
        ..test_ctx(&allowlist)
    };
    let mut registered = false;
    let log = env_entries::logged(|| {
        let (reg, _loaded, _docs) = assemble_registry(&[manifest], &ctx);
        registered = reg.lookup(manifest.name()).is_some();
    });
    (registered, log)
}

/// Every tool that can run its network worker in a micro-VM, with the settings
/// it needs beside the micro-VM flag, whose name the refusal must get right.
#[cfg(target_os = "linux")]
#[test]
fn a_micro_vm_network_tool_registers_only_with_force_routing() {
    type Settings = &'static [(&'static str, &'static str)];
    let tools: [(&dyn WorkerManifest, &'static str, Settings); 5] = [
        (&crate::workers::web_fetch::WebFetchManifest, "KASTELLAN_WEB_FETCH_USE_MICROVM", &[]),
        (
            &crate::workers::web_search::WebSearchManifest,
            "KASTELLAN_WEB_SEARCH_USE_MICROVM",
            &[("KASTELLAN_WEB_SEARCH_ENDPOINT", "https://example.org/search")],
        ),
        // Through the broker its allowlist is empty; a VM is refused all the same.
        (
            &crate::workers::web_search::WebSearchManifest,
            "KASTELLAN_WEB_SEARCH_USE_MICROVM",
            &[
                ("KASTELLAN_WEB_SEARCH_ENDPOINT", "https://example.org/search"),
                ("KASTELLAN_WEB_SEARCH_USE_BROKER", "1"),
            ],
        ),
        (
            &crate::workers::web_research::WebResearchManifest,
            "KASTELLAN_WEB_RESEARCH_USE_MICROVM",
            &[("KASTELLAN_WEB_RESEARCH_ENDPOINT", "https://example.org/search")],
        ),
        (
            &crate::workers::browser_driver::BrowserDriverManifest,
            "KASTELLAN_BROWSER_DRIVER_USE_MICROVM",
            &[("KASTELLAN_BROWSER_DRIVER_ENABLE", "1")],
        ),
    ];
    for (manifest, vm_flag, needs) in tools {
        let mut env = needs.to_vec();
        env.push((vm_flag, "1"));
        let (registered, log) = assemble_real(manifest, &env);
        assert!(!registered, "{}: no spawn can boot", manifest.name());
        for needle in ["ERROR", vm_flag, "KASTELLAN_EGRESS_FORCE_ROUTING"] {
            assert!(log.contains(needle), "{}: {needle:?} missing from: {log}", manifest.name());
        }

        env.push(("KASTELLAN_EGRESS_FORCE_ROUTING", "1"));
        let (registered, log) = assemble_real(manifest, &env);
        assert!(registered, "{} with force-routing on: {log}", manifest.name());
    }
}

/// A tool that dials nothing boots in a VM without the proxy, and a network
/// tool outside a VM runs without it (the documented legacy path).
#[cfg(target_os = "linux")]
#[test]
fn force_routing_off_refuses_only_a_network_tool_in_a_micro_vm() {
    let vm_python: &[(&str, &str)] =
        &[("KASTELLAN_PYTHON_EXEC_ENABLE", "1"), ("KASTELLAN_PYTHON_EXEC_USE_MICROVM", "1")];
    let (registered, log) =
        assemble_real(&crate::workers::python_exec::PythonExecManifest, vm_python);
    assert!(registered, "python-exec has no network: {log}");
    let (registered, log) = assemble_real(&crate::workers::web_fetch::WebFetchManifest, &[]);
    assert!(registered, "web-fetch on the host: {log}");
}

/// Issue 1128 as the operator meets it: no endpoint, so the tools are off, and
/// the log names the setting of each.
#[test]
fn the_search_tools_without_an_endpoint_are_off_and_the_log_says_why() {
    let tools: [(&dyn WorkerManifest, &str); 2] = [
        (&crate::workers::web_search::WebSearchManifest, "KASTELLAN_WEB_SEARCH_ENDPOINT"),
        (&crate::workers::web_research::WebResearchManifest, "KASTELLAN_WEB_RESEARCH_ENDPOINT"),
    ];
    for (manifest, key) in tools {
        let (registered, log) = assemble_real(manifest, &[]);
        assert!(!registered, "{}", manifest.name());
        assert!(log.contains("worker disabled; skipping") && log.contains(key), "{log}");
    }
}

/// Issue 1130 through the real manifest: the tool registers, and the log says
/// which setting was not used. Linux: the settings are read in micro-VM mode.
#[cfg(target_os = "linux")]
#[test]
fn an_idle_setting_that_cannot_be_read_is_a_warning_and_the_tool_registers() {
    let env = |idle: &'static str| {
        [
            ("KASTELLAN_PYTHON_EXEC_ENABLE", "1"),
            ("KASTELLAN_PYTHON_EXEC_USE_MICROVM", "1"),
            ("KASTELLAN_PYTHON_EXEC_IDLE_SECONDS", idle),
        ]
    };
    let python = &crate::workers::python_exec::PythonExecManifest;
    let (registered, log) = assemble_real(python, &env("5m"));
    assert!(registered, "a mistyped number does not cost the tool: {log}");
    assert!(log.contains("WARN") && log.contains("KASTELLAN_PYTHON_EXEC_IDLE_SECONDS"), "{log}");

    let (_registered, log) = assemble_real(python, &env("300"));
    assert!(!log.contains("WARN"), "{log}");
}
