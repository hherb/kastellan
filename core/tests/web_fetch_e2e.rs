//! End-to-end: agent core spawns the `web-fetch` worker under the platform
//! sandbox and round-trips a `web.fetch` call through `tool_host::dispatch`.
//!
//! Hermetic test (`host_outside_allowlist_is_denied`): a non-allowlisted URL
//! is refused by the worker's own allowlist check before any network egress,
//! so it needs no server — it verifies the worker runs under the real
//! net-enabled sandbox and the wire contract holds.
//!
//! Ignored test (`real_fetch_extracts_readable_text`): a real HTTPS GET against
//! an allowlisted public host. Run manually with `--ignored`; it also validates
//! that DNS + TLS work inside the `--unshare-all` (Linux) / Seatbelt (macOS)
//! jail, which the hermetic test cannot.
//!
//! Declared local endpoints (`declared_local_endpoint_round_trips`,
//! `undeclared_local_port_is_refused`): hermetic round trips against a loopback
//! listener on the host, each run twice — the direct path, and force-routed
//! through a real egress-proxy sidecar (private netns on Linux). The round trip
//! runs both ways for `127.0.0.1` **and** for `[::1]`, because an IPv6 literal
//! is written with brackets in a URL and without them in an address, and every
//! layer between the two has to agree. They need no internet. The origin and
//! the spawn helpers live in `web_local/mod.rs`, shared with `web_research_e2e`.
//! `web_fetch_e2e/plaintext_leak.rs` sends a vault secret to such an endpoint and
//! proves that the sidecar stops it.
//!
//! `[SKIP]`s cleanly when PG, the supervisor, the worker binary, the proxy
//! binary (force-routed leg), or a working sandbox is missing — same posture as
//! `shell_exec_e2e.rs`. Under `KASTELLAN_SANDBOX_REQUIRE_E2E` a missing binary
//! is a failure; `bash scripts/run-e2e-gate.sh egress` runs this suite with
//! that knob and the Postgres one set.

#![cfg(any(target_os = "linux", target_os = "macos"))]

use std::net::{SocketAddr, TcpListener};
use std::path::PathBuf;

use kastellan_core::scheduler::ToolEntry;
use kastellan_core::secrets::Vault;
use kastellan_core::tool_host::{dispatch, spawn_worker, WorkerSpec};
use kastellan_core::workers::web_fetch::web_fetch_entry;
use kastellan_net_classify::local_endpoint::LocalEndpoints;
use kastellan_protocol::codes;
use kastellan_tests_common::sandbox::SANDBOX_KNOB;
use kastellan_tests_common::{
    backend, bring_up_pg_cluster, built_binary_or_skip, egress_proxy_bin_or_skip,
    pg_bin_dir_or_skip, skip_if_no_supervisor, skip_if_sandbox_unavailable, unique_suffix,
    PgCluster,
};

#[path = "web_local/mod.rs"]
mod web_local;
use web_local::{
    assert_allowed_connect_audited, serve_or_skip, spawn_in, tear_down, Origin, Reply,
    BOTH_EGRESS, LOOPBACK_BINDS,
};

#[path = "web_fetch_e2e/plaintext_leak.rs"]
mod plaintext_leak;

async fn probe_and_pool(conn_spec: &kastellan_db::conn::ConnectSpec) -> sqlx::PgPool {
    kastellan_db::probe::run(
        conn_spec,
        "core",
        "startup",
        serde_json::json!({"version": "test", "purpose": "web-fetch-e2e"}),
    )
    .await
    .expect("probe run");
    kastellan_db::pool::connect_runtime_pool(conn_spec)
        .await
        .expect("connect runtime pool")
}

fn dispatch_runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .expect("build multi-threaded tokio runtime")
}

struct TestEnv {
    cluster: PgCluster,
    worker_path: PathBuf,
    allowlist: Vec<String>,
}

fn ready_or_skip(allowlist: &[&str]) -> Option<TestEnv> {
    if skip_if_no_supervisor() {
        return None;
    }
    if skip_if_sandbox_unavailable() {
        return None;
    }
    let bin_dir = pg_bin_dir_or_skip()?;
    let worker_path = built_binary_or_skip("kastellan-worker-web-fetch")?;

    let suffix = unique_suffix();
    let cluster = bring_up_pg_cluster(
        &bin_dir,
        "wf-d",
        "wf-l",
        &format!("kastellan-supervisor-test-pg-webfetch-{suffix}"),
    );

    Some(TestEnv {
        cluster,
        worker_path,
        allowlist: allowlist.iter().map(|s| s.to_string()).collect(),
    })
}

#[test]
fn host_outside_allowlist_is_denied() {
    // Allowlist a host we will NOT request, so the request is denied before
    // any egress — hermetic, no server required.
    let env = match ready_or_skip(&["en.wikipedia.org"]) {
        Some(e) => e,
        None => return,
    };
    dispatch_runtime().block_on(async {
        let pool = probe_and_pool(&env.cluster.conn_spec).await;
        let policy = web_fetch_entry(
            env.worker_path.clone(),
            &env.allowlist,
            &LocalEndpoints::default(),
        )
        .policy;
        let backend = backend();
        let worker_str = env.worker_path.to_string_lossy().into_owned();
        let spec = WorkerSpec {
            policy: &policy,
            program: &worker_str,
            args: &[],
            wall_clock_ms: None,
        };
        let mut sworker = spawn_worker(&*backend, &spec).expect("spawn web-fetch under sandbox");

        let err = dispatch(
            &pool,
            &Vault::new(),
            None, // guard tier: not exercised by this suite
            &mut sworker,
            "web-fetch",
            "web.fetch",
            serde_json::json!({"url": "https://not-allowlisted.example/"}),
        )
        .await
        .expect_err("non-allowlisted host must be denied");

        let msg = format!("{err}");
        assert!(
            msg.contains(&format!("{}", codes::POLICY_DENIED)),
            "expected POLICY_DENIED ({}), got: {msg}",
            codes::POLICY_DENIED
        );

        let _ = sworker.close();
        pool.close().await;
    });
}

#[test]
#[ignore = "hits the real network; validates DNS+TLS inside the sandbox jail"]
fn real_fetch_extracts_readable_text() {
    let env = match ready_or_skip(&["example.com"]) {
        Some(e) => e,
        None => return,
    };
    dispatch_runtime().block_on(async {
        let pool = probe_and_pool(&env.cluster.conn_spec).await;
        let policy = web_fetch_entry(
            env.worker_path.clone(),
            &env.allowlist,
            &LocalEndpoints::default(),
        )
        .policy;
        let backend = backend();
        let worker_str = env.worker_path.to_string_lossy().into_owned();
        let spec = WorkerSpec {
            policy: &policy,
            program: &worker_str,
            args: &[],
            wall_clock_ms: None,
        };
        let mut sworker = spawn_worker(&*backend, &spec).expect("spawn web-fetch under sandbox");

        let result = dispatch(
            &pool,
            &Vault::new(),
            None, // guard tier: not exercised by this suite
            &mut sworker,
            "web-fetch",
            "web.fetch",
            serde_json::json!({"url": "https://example.com/"}),
        )
        .await
        .expect("web.fetch round trip (network + DNS in jail)");

        assert_eq!(result["status"], 200);
        let text = result["text"].as_str().unwrap_or("");
        assert!(
            text.to_lowercase().contains("example"),
            "expected readable text to mention 'example', got: {text}"
        );

        let _ = sworker.close();
        pool.close().await;
    });
}

/// Live spot-check for issue #142: a real HuggingFace model file carrying
/// ChatML control tokens (`<|im_start|>`) must NOT be injection-blocked
/// when fetched through `web-fetch`, because the dispatch chokepoint uses
/// the Relaxed guard profile for that worker. Confirms the committed
/// fixtures in `injection_guard_fixtures.rs` match real-world content.
/// Run manually with `--ignored`.
#[test]
#[ignore = "hits the real network; validates the Relaxed profile against a real model card"]
fn real_modelcard_with_chat_template_is_not_blocked() {
    let env = match ready_or_skip(&["huggingface.co"]) {
        Some(e) => e,
        None => return,
    };
    dispatch_runtime().block_on(async {
        let pool = probe_and_pool(&env.cluster.conn_spec).await;
        let policy = web_fetch_entry(
            env.worker_path.clone(),
            &env.allowlist,
            &LocalEndpoints::default(),
        )
        .policy;
        let backend = backend();
        let worker_str = env.worker_path.to_string_lossy().into_owned();
        let spec = WorkerSpec {
            policy: &policy,
            program: &worker_str,
            args: &[],
            wall_clock_ms: None,
        };
        let mut sworker = spawn_worker(&*backend, &spec).expect("spawn web-fetch under sandbox");

        // A raw tokenizer config reliably contains `<|im_start|>`.
        let result = dispatch(
            &pool,
            &Vault::new(),
            None, // guard tier: not exercised by this suite
            &mut sworker,
            "web-fetch",
            "web.fetch",
            serde_json::json!({
                "url": "https://huggingface.co/Qwen/Qwen2.5-0.5B-Instruct/raw/main/tokenizer_config.json"
            }),
        )
        .await
        .expect("web.fetch round trip (network + DNS in jail)");

        // Relaxed profile: the result is the real body, NOT the redacted
        // injection placeholder.
        assert!(
            result.get("injection_blocked").is_none(),
            "Relaxed profile must not block a real model card; got: {result}"
        );
        let text = result["text"].as_str().unwrap_or("");
        assert!(
            text.contains("<|im_start|>"),
            "expected the fetched config to carry the ChatML token, got: {text}"
        );

        let _ = sworker.close();
        pool.close().await;
    });
}

/// Text the local origin serves and the fetch must hand back.
const LOCAL_MARKER: &str = "kastellan-local-endpoint-marker-7f3a";

/// A loopback origin on `bind` answering every request with one fixed HTML
/// page, or `None` (after a `[SKIP]`) when this host cannot bind that address.
fn serve_local_page(bind: &str) -> Option<Origin> {
    serve_or_skip(bind, |_addr, _target| {
        Reply::html(format!(
            "<!DOCTYPE html><html><head><title>Local page</title></head><body>\
             <article><h1>Local page</h1><p>This paragraph is served by a loopback \
             origin and carries {LOCAL_MARKER} so the test can find it.</p>\
             </article></body></html>"
        ))
    })
}

/// The manifest entry for a worker with no https hosts and exactly `declared`
/// as its local endpoints.
fn local_entry(env: &TestEnv, declared: &Origin) -> ToolEntry {
    web_fetch_entry(env.worker_path.clone(), &env.allowlist, &declared.declared())
}

/// The preconditions both local-endpoint tests share: the usual ones plus the
/// egress-proxy binary for the force-routed leg.
fn local_ready_or_skip() -> Option<(TestEnv, PathBuf)> {
    let proxy = egress_proxy_bin_or_skip()?;
    // No https hosts: a declared local endpoint must be enough on its own.
    let env = ready_or_skip(&[])?;
    Some((env, proxy))
}

#[test]
fn declared_local_endpoint_round_trips() {
    let Some((env, proxy)) = local_ready_or_skip() else {
        return;
    };
    dispatch_runtime().block_on(async {
        let pool = probe_and_pool(&env.cluster.conn_spec).await;

        for (bind, egress) in LOOPBACK_BINDS
            .into_iter()
            .flat_map(|bind| BOTH_EGRESS.map(|egress| (bind, egress)))
        {
            // A fresh origin per leg, so each leg's request is its own.
            let Some(origin) = serve_local_page(bind) else {
                continue;
            };
            let addr: SocketAddr = origin.addr;
            let leg = format!("{egress:?} to {addr}");
            let entry = local_entry(&env, &origin);
            let (mut sworker, scratch_root) = spawn_in(egress, "web-fetch", &entry, &proxy, &pool);
            let url = origin.url("/page");

            let result = dispatch(
                &pool,
                &Vault::new(),
                None, // guard tier: not exercised by this suite
                &mut sworker,
                "web-fetch",
                "web.fetch",
                serde_json::json!({"url": url}),
            )
            .await
            .unwrap_or_else(|e| panic!("{leg}: fetch of declared {url} failed: {e}"));

            assert_eq!(result["status"], 200, "{leg}: {result}");
            assert_eq!(result["final_url"], url.as_str(), "{leg}: {result}");
            let text = result["text"].as_str().unwrap_or("");
            assert!(
                text.contains(LOCAL_MARKER),
                "{leg}: the page's marker is missing from: {result}"
            );
            let heads = origin.heads();
            assert_eq!(heads.len(), 1, "{leg}: expected one request: {heads:?}");
            assert!(
                heads[0].starts_with("GET /page HTTP/1.1\r\n"),
                "{leg}: unexpected request: {:?}",
                heads[0]
            );

            // Both transports must name the port: a server builds redirects and
            // links from `Host`. For `[::1]` the brackets belong to the header too.
            let host = heads[0].lines().find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("host").then(|| value.trim())
            });
            assert_eq!(
                host,
                Some(addr.to_string().as_str()),
                "{leg}: wrong Host header in {:?}",
                heads[0]
            );

            if egress == web_local::Egress::ForceRouted {
                assert_allowed_connect_audited(&pool, "web-fetch", addr).await;
            }
            tear_down(sworker, scratch_root);
            SANDBOX_KNOB.announce_demanded(&format!(
                "web.fetch round-tripped a declared local endpoint ({leg})"
            ));
        }

        pool.close().await;
    });
}

#[test]
fn undeclared_local_port_is_refused() {
    let Some((env, proxy)) = local_ready_or_skip() else {
        return;
    };
    dispatch_runtime().block_on(async {
        let pool = probe_and_pool(&env.cluster.conn_spec).await;

        // The worker's own rule refuses first, so the force-routed leg never reaches the
        // proxy; the proxy's port scoping of a literal is proven by the unit test
        // `decide_blocks_literal_ip_on_wrong_port` (workers/egress-proxy/src/proxy/tests.rs).
        for egress in BOTH_EGRESS {
            let Some(declared) = serve_local_page("127.0.0.1:0") else {
                continue;
            };
            // Never served: any connection sits in the backlog, where the
            // non-blocking `accept` below finds it.
            let forbidden = TcpListener::bind("127.0.0.1:0").expect("bind undeclared port");
            forbidden.set_nonblocking(true).expect("non-blocking listener");
            let url = format!("http://{}/page", forbidden.local_addr().unwrap());

            let entry = local_entry(&env, &declared);
            let (mut sworker, scratch_root) = spawn_in(egress, "web-fetch", &entry, &proxy, &pool);

            let err = dispatch(
                &pool,
                &Vault::new(),
                None, // guard tier: not exercised by this suite
                &mut sworker,
                "web-fetch",
                "web.fetch",
                serde_json::json!({"url": url}),
            )
            .await
            .expect_err("an undeclared local port must be refused");

            let msg = format!("{err}");
            assert!(
                msg.contains(&format!("{}", codes::POLICY_DENIED)),
                "{egress:?}: expected POLICY_DENIED ({}), got: {msg}",
                codes::POLICY_DENIED
            );
            tear_down(sworker, scratch_root);

            match forbidden.accept() {
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                other => panic!("{egress:?}: the undeclared port was connected to: {other:?}"),
            }
            assert!(
                declared.heads().is_empty(),
                "{egress:?}: a refused fetch must not reach the declared origin either"
            );
            SANDBOX_KNOB.announce_demanded(&format!(
                "web.fetch refused an undeclared local port ({egress:?})"
            ));
        }

        pool.close().await;
    });
}
