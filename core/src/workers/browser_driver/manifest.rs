//! browser-driver's [`WorkerManifest`] impl, split out of `browser_driver.rs`
//! (movement only) so the parent stays under the size cap.

use super::*;

/// The script that builds the worker's venv: the fix a stale venv's refusal names.
const INSTALL_SCRIPT: &str = "scripts/workers/browser-driver/install.sh";

/// browser-driver's host-side manifest. Reads its operator allowlist from the
/// `tool_allowlists` table (keyed `"browser-driver"`) and injects it into the
/// worker policy; maps the resolver's skip reasons onto [`Resolution`].
pub struct BrowserDriverManifest;

impl WorkerManifest for BrowserDriverManifest {
    fn tool_doc(&self) -> Option<ToolDoc> {
        Some(ToolDoc {
            name: TOOL_NAME,
            method: "browser.render",
            summary: "Render a URL in a headless browser (executes JavaScript) and return \
                      the resulting page text. Use for pages that need JS; web.fetch is \
                      cheaper for static pages.",
            params: &[
                ToolParam { name: "url", description: "absolute https URL to render", required: true },
                ToolParam {
                    name: "timeout_ms",
                    description: "render timeout in ms (optional, clamped)",
                    required: false,
                },
                ToolParam {
                    name: "wait_until",
                    description: "load condition, e.g. \"networkidle\" (optional)",
                    required: false,
                },
            ],
        })
    }

    fn name(&self) -> &'static str {
        TOOL_NAME
    }

    fn allowlist(&self) -> Option<crate::worker_manifest::AllowlistDecl> {
        Some(crate::worker_manifest::AllowlistDecl {
            tool: TOOL_NAME,
            kind: kastellan_db::tool_allowlists::EntryKind::Domain,
        })
    }

    fn resolve(&self, ctx: &ResolveCtx<'_>) -> Resolution {
        // Firecracker micro-VM mode (Linux) short-circuits the ENTIRE host-side
        // resolution below — not just binary discovery, as in web-fetch. Host
        // mode resolves a venv, its interpreter prefix and out-of-prefix lib
        // dirs, and then fail-closes on the missing lockdown-exec shim; in VM
        // mode every one of those lives inside the rootfs image, so none of them
        // needs to exist on this host and requiring them would make a correctly
        // configured VM deployment `Misconfigured`.
        //
        // Both flags are read: `USE_MICROVM=1` on its own must never register a
        // tool the operator has not enabled, and with ENABLE off we fall through
        // to `resolve_env`, which reports the accurate `Disabled`.
        //
        // Linux-only — on macOS `USE_MICROVM` is never read, so the
        // `FirecrackerVm` variant is never referenced (issue #144).
        #[cfg(target_os = "linux")]
        {
            if ctx.flag_enabled(ENABLE_ENV) && ctx.flag_enabled(USE_MICROVM_ENV) {
                return Resolution::Register(browser_driver_firecracker_entry(
                    PathBuf::from(MICROVM_WORKER_BIN),
                    ctx.microvm_image_dir(),
                    &kastellan_db::tool_allowlists::allowlist_values(
                        &(ctx.allowlist)(TOOL_NAME),
                    ),
                ));
            }
        }

        match resolve_env(
            |k| (ctx.get_env)(k),
            |p| (ctx.is_dir)(p),
            |p| (ctx.exists)(p),
            |p| (ctx.canonicalize)(p),
            crate::workers::interpreter_deps::read_link_via_fs,
            crate::workers::interpreter_deps::resolve_deps_via_tool,
        ) {
            Ok(env) => {
                // The venv holds a copy of the worker (a non-editable install),
                // so a `git pull` changes nothing it runs: refuse one built from
                // other sources than its checkout holds now (issue 1087; #287 was
                // this, found by hand).
                if let Some(detail) =
                    crate::workers::venv_freshness::refusal(&env.venv_dir, INSTALL_SCRIPT, TOOL_NAME)
                {
                    return Resolution::Misconfigured { detail };
                }
                // Enforcement is kind-blind (see #541).
                let allowlist = kastellan_db::tool_allowlists::allowlist_values(
                    &(ctx.allowlist)(TOOL_NAME),
                );
                // Linux: browser-driver is a pure-Python venv worker bwrap
                // spawns directly, so it needs the lockdown-exec shim to apply
                // the worker-side seccomp (browser_client) + Landlock layers
                // (#281). Fail-closed if the shim is missing — never register
                // an unfilterable browser. macOS uses Seatbelt (applied from
                // the parent), so no shim.
                #[cfg(target_os = "linux")]
                {
                    match crate::worker_manifest::discover_binary(
                        ctx,
                        "KASTELLAN_LOCKDOWN_EXEC_BIN",
                        "kastellan-worker-lockdown-exec",
                    ) {
                        Some(shim) => {
                            Resolution::Register(browser_driver_entry(&env, &allowlist, Some(shim)))
                        }
                        None => Resolution::Misconfigured {
                            detail: "lockdown-exec shim not found (KASTELLAN_LOCKDOWN_EXEC_BIN unset/invalid and no exe-relative sibling); browser-driver requires it for worker-side seccomp on Linux".to_string(),
                        },
                    }
                }
                #[cfg(not(target_os = "linux"))]
                {
                    Resolution::Register(browser_driver_entry(&env, &allowlist, None))
                }
            }
            Err(ResolveSkipReason::Disabled) => Resolution::Disabled {
                detail: "KASTELLAN_BROWSER_DRIVER_ENABLE is not truthy (1|true|yes|on)".to_string(),
            },
            Err(ResolveSkipReason::VenvDirUnresolvable) => Resolution::Misconfigured {
                detail: "venv dir unresolvable (KASTELLAN_BROWSER_DRIVER_VENV_DIR \
                         and HOME both unset)"
                    .to_string(),
            },
            Err(ResolveSkipReason::ScriptShimMissing { path }) => Resolution::Misconfigured {
                detail: format!("venv shim missing: {}", path.display()),
            },
        }
    }
}
