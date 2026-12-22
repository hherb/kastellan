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
//! through a real egress-proxy sidecar (private netns on Linux). They need no
//! internet.
//!
//! `[SKIP]`s cleanly when PG, the supervisor, the worker binary, the proxy
//! binary (force-routed leg), or a working sandbox is missing — same posture as
//! `shell_exec_e2e.rs`. Under `KASTELLAN_SANDBOX_REQUIRE_E2E` a missing binary
//! is a failure.

#![cfg(any(target_os = "linux", target_os = "macos"))]

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kastellan_core::egress::net_worker::{pg_decision_sink, spawn_forced_net_worker, NetWorkerSpawn};
use kastellan_core::egress::spawn::Mitm;
use kastellan_core::scheduler::ToolEntry;
use kastellan_core::secrets::Vault;
use kastellan_core::tool_host::{dispatch, spawn_worker, SupervisedWorker, WorkerSpec};
use kastellan_core::workers::web_fetch::web_fetch_entry;
use kastellan_net_classify::local_endpoint::LocalEndpoints;
use kastellan_protocol::codes;
use kastellan_sandbox::Net;
use kastellan_tests_common::egress_forcing::short_scratch_root;
use kastellan_tests_common::sandbox::SANDBOX_KNOB;
use kastellan_tests_common::{
    backend, bring_up_pg_cluster, pg_bin_dir_or_skip, skip_if_no_supervisor,
    skip_if_sandbox_unavailable, unique_suffix, workspace_target_binary, PgCluster,
};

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

/// A workspace debug binary, or `[SKIP]` (a failure under the sandbox knob).
fn built_binary_or_skip(name: &str) -> Option<PathBuf> {
    let path = workspace_target_binary(name);
    if path.exists() {
        return Some(path);
    }
    SANDBOX_KNOB.report_unmet(
        SANDBOX_KNOB.action(),
        &format!("{name} binary not built; run cargo build --workspace"),
    )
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

/// The two egress shapes a host-mode web-fetch worker can be spawned in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Egress {
    /// Legacy path: the worker dials the address itself.
    Direct,
    /// Force-routed: no route but the egress proxy's UDS.
    ForceRouted,
}

/// A loopback origin answering every request with one fixed HTML page. Returns
/// its address and the request heads it has received.
fn serve_local_page() -> (SocketAddr, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind local origin");
    let addr = listener.local_addr().expect("local origin address");
    let seen = Arc::new(Mutex::new(Vec::new()));
    let heads = Arc::clone(&seen);
    // Detached: it blocks in `accept` until the test process exits.
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { return };
            let mut head = Vec::new();
            let mut buf = [0u8; 1024];
            while !head.windows(4).any(|w| w == b"\r\n\r\n") {
                match stream.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => head.extend_from_slice(&buf[..n]),
                }
            }
            heads.lock().unwrap().push(String::from_utf8_lossy(&head).into_owned());
            let body = format!(
                "<!DOCTYPE html><html><head><title>Local page</title></head><body>\
                 <article><h1>Local page</h1><p>This paragraph is served by a loopback \
                 origin and carries {LOCAL_MARKER} so the test can find it.</p>\
                 </article></body></html>"
            );
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n\
                 Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    (addr, seen)
}

/// The manifest entry for a worker with no https hosts and exactly `declared`
/// as its local endpoints.
fn local_entry(env: &TestEnv, declared: SocketAddr) -> ToolEntry {
    let raw = serde_json::json!([declared.to_string()]).to_string();
    let local = LocalEndpoints::parse(Some(&raw)).expect("a loopback ip:port parses");
    web_fetch_entry(env.worker_path.clone(), &env.allowlist, &local)
}

/// Spawn the entry's worker in the given egress shape. The force-routed arm
/// uses the production coupling with what `spawn_worker_maybe_forced` derives
/// for web-fetch: the sidecar allowlist is the policy's `Net::Allowlist`, the
/// sidecar intercepts TLS, and decisions go to `audit_log`.
fn spawn_in(
    egress: Egress,
    entry: &ToolEntry,
    proxy_bin: &std::path::Path,
    pool: &sqlx::PgPool,
) -> (SupervisedWorker, Option<PathBuf>) {
    let backend = backend();
    let worker_str = entry.binary.to_string_lossy().into_owned();
    let spec = WorkerSpec {
        policy: &entry.policy,
        program: &worker_str,
        args: &[],
        wall_clock_ms: entry.wall_clock_ms,
    };
    match egress {
        Egress::Direct => {
            let worker =
                spawn_worker(&*backend, &spec).expect("spawn web-fetch under sandbox");
            (worker, None)
        }
        Egress::ForceRouted => {
            let Net::Allowlist(allowlist) = &entry.policy.net else {
                panic!("web-fetch must ask for Net::Allowlist, got {:?}", entry.policy.net);
            };
            let params = NetWorkerSpawn {
                backend: backend.as_ref(),
                sidecar_backend: backend.as_ref(),
                proxy_bin,
                spec: &spec,
                allowlist,
                worker_name: "web-fetch",
                secret_fingerprints: &[],
                cert_pins_json: None,
                mitm: Mitm::Intercept { upstream_extra_ca: None },
            };
            // Short root: the sidecar's socket path must fit `sun_path`.
            let scratch_root = short_scratch_root(&format!("wfl-{}", unique_suffix()));
            let worker = spawn_forced_net_worker(
                &params,
                &scratch_root,
                pg_decision_sink(pool.clone(), tokio::runtime::Handle::current()),
            )
            .expect("force-routed web-fetch + sidecar spawn");
            (worker, Some(scratch_root))
        }
    }
}

/// Close the worker (and with it any sidecar), then remove the scratch root.
fn tear_down(worker: SupervisedWorker, scratch_root: Option<PathBuf>) {
    let _ = worker.close();
    if let Some(root) = scratch_root {
        let _ = std::fs::remove_dir_all(root);
    }
}

/// Wait for the sidecar's allow decision for `addr` to reach `audit_log`.
async fn assert_allowed_connect_audited(pool: &sqlx::PgPool, addr: SocketAddr) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let rows = kastellan_db::audit::fetch_since(pool, 0, 1000)
            .await
            .expect("fetch audit rows");
        let found = rows.iter().any(|r| {
            r.actor == "egress_proxy"
                && r.action == "egress.allowed"
                && r.payload["worker"] == "web-fetch"
                && r.payload["host"] == addr.ip().to_string()
                && r.payload["port"] == addr.port()
                // A failed upstream dial is also recorded as allowed.
                && r.payload["reason"] == "ok"
        });
        if found {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "no egress.allowed audit row for {addr}; got {:?}",
            rows.iter()
                .map(|r| (&r.actor, &r.action, &r.payload))
                .collect::<Vec<_>>()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// The preconditions both local-endpoint tests share: the usual ones plus the
/// egress-proxy binary for the force-routed leg.
fn local_ready_or_skip() -> Option<(TestEnv, PathBuf)> {
    let proxy = built_binary_or_skip("kastellan-worker-egress-proxy")?;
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

        for egress in [Egress::Direct, Egress::ForceRouted] {
            // A fresh origin per leg, so each leg's request is its own.
            let (addr, seen) = serve_local_page();
            let entry = local_entry(&env, addr);
            let (mut sworker, scratch_root) = spawn_in(egress, &entry, &proxy, &pool);
            let url = format!("http://{addr}/page");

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
            .unwrap_or_else(|e| panic!("{egress:?}: fetch of declared {url} failed: {e}"));

            assert_eq!(result["status"], 200, "{egress:?}: {result}");
            assert_eq!(result["final_url"], url.as_str(), "{egress:?}: {result}");
            let text = result["text"].as_str().unwrap_or("");
            assert!(
                text.contains(LOCAL_MARKER),
                "{egress:?}: the page's marker is missing from: {result}"
            );
            let heads = seen.lock().unwrap().clone();
            assert_eq!(heads.len(), 1, "{egress:?}: expected one request: {heads:?}");
            assert!(
                heads[0].starts_with("GET /page HTTP/1.1\r\n"),
                "{egress:?}: unexpected request: {:?}",
                heads[0]
            );

            // Both transports must name the port: a server builds redirects and
            // links from `Host`.
            let host = heads[0].lines().find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("host").then(|| value.trim())
            });
            assert_eq!(
                host,
                Some(addr.to_string().as_str()),
                "{egress:?}: wrong Host header in {:?}",
                heads[0]
            );

            if egress == Egress::ForceRouted {
                assert_allowed_connect_audited(&pool, addr).await;
            }
            tear_down(sworker, scratch_root);
            SANDBOX_KNOB.announce_demanded(&format!(
                "web.fetch round-tripped a declared local endpoint ({egress:?})"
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
        for egress in [Egress::Direct, Egress::ForceRouted] {
            let (declared, declared_seen) = serve_local_page();
            // Never served: any connection sits in the backlog, where the
            // non-blocking `accept` below finds it.
            let forbidden = TcpListener::bind("127.0.0.1:0").expect("bind undeclared port");
            forbidden.set_nonblocking(true).expect("non-blocking listener");
            let url = format!("http://{}/page", forbidden.local_addr().unwrap());

            let entry = local_entry(&env, declared);
            let (mut sworker, scratch_root) = spawn_in(egress, &entry, &proxy, &pool);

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
                declared_seen.lock().unwrap().is_empty(),
                "{egress:?}: a refused fetch must not reach the declared origin either"
            );
            SANDBOX_KNOB.announce_demanded(&format!(
                "web.fetch refused an undeclared local port ({egress:?})"
            ));
        }

        pool.close().await;
    });
}
