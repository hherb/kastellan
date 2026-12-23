//! Shared by `web_fetch_e2e` and `web_research_e2e`: what a test of a
//! **declared local endpoint** needs, whichever web worker it drives.
//!
//! * [`serve`] / [`serve_or_skip`] — a loopback origin on the host, IPv4 or
//!   IPv6, answering from a closure and recording the request heads it saw.
//! * [`Egress`] / [`spawn_in`] / [`tear_down`] — the two shapes a host-mode web
//!   worker is spawned in (it dials the address itself, or it is force-routed
//!   through a real egress-proxy sidecar), so one test body can run in both.
//! * [`assert_allowed_connect_audited`] — the proof, on the force-routed leg,
//!   that the connection really went through the proxy.
//!
//! Included with `#[path]` from each suite, so each compiles its own copy and
//! neither uses every item — hence the `dead_code` allowance.

#![allow(dead_code)]

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpListener};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kastellan_core::egress::net_worker::{pg_decision_sink, spawn_forced_net_worker, NetWorkerSpawn};
use kastellan_core::egress::spawn::Mitm;
use kastellan_core::scheduler::ToolEntry;
use kastellan_core::tool_host::{spawn_worker, SupervisedWorker, WorkerSpec};
use kastellan_net_classify::local_endpoint::LocalEndpoints;
use kastellan_sandbox::Net;
use kastellan_tests_common::egress_forcing::short_scratch_root;
use kastellan_tests_common::sandbox::SANDBOX_KNOB;
use kastellan_tests_common::{backend, unique_suffix, workspace_target_binary};

/// The two loopback addresses a local endpoint can be declared on. Port 0 asks
/// the kernel for a free port, so parallel tests never collide.
pub const LOOPBACK_BINDS: [&str; 2] = ["127.0.0.1:0", "[::1]:0"];

/// The two egress shapes a host-mode web worker can be spawned in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Egress {
    /// Legacy path: the worker dials the address itself.
    Direct,
    /// Force-routed: no route but the egress proxy's UDS.
    ForceRouted,
}

/// Both shapes, in the order every local-endpoint test runs them.
pub const BOTH_EGRESS: [Egress; 2] = [Egress::Direct, Egress::ForceRouted];

/// One answer from a test origin. The status is always 200.
pub struct Reply {
    pub content_type: &'static str,
    pub body: String,
}

impl Reply {
    pub fn html(body: String) -> Self {
        Self { content_type: "text/html; charset=utf-8", body }
    }

    pub fn json(body: String) -> Self {
        Self { content_type: "application/json", body }
    }
}

/// A running loopback origin: where it listens, and every request head it has
/// received so far (in arrival order).
pub struct Origin {
    pub addr: SocketAddr,
    pub seen: Arc<Mutex<Vec<String>>>,
}

impl Origin {
    /// `http://<addr><path>`, with an IPv6 address in brackets.
    pub fn url(&self, path: &str) -> String {
        format!("http://{}{path}", self.addr)
    }

    /// The request heads received so far.
    pub fn heads(&self) -> Vec<String> {
        self.seen.lock().unwrap().clone()
    }

    /// A [`LocalEndpoints`] declaring exactly this origin.
    pub fn declared(&self) -> LocalEndpoints {
        let raw = serde_json::json!([self.addr.to_string()]).to_string();
        LocalEndpoints::parse(Some(&raw)).expect("a loopback ip:port parses")
    }
}

/// The request target of an HTTP/1.1 request head: `/page` in
/// `GET /page HTTP/1.1`. Empty for a head that is not a request line.
pub fn request_target(head: &str) -> &str {
    head.split_whitespace().nth(1).unwrap_or("")
}

/// Start a loopback origin on `bind` (`127.0.0.1:0` or `[::1]:0`). Every request
/// is answered by `respond(own address, request target)`.
///
/// `Err` when the address cannot be bound — a host without IPv6 loopback, say.
pub fn serve<F>(bind: &str, respond: F) -> std::io::Result<Origin>
where
    F: Fn(SocketAddr, &str) -> Reply + Send + 'static,
{
    let listener = TcpListener::bind(bind)?;
    let addr = listener.local_addr()?;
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
            let head = String::from_utf8_lossy(&head).into_owned();
            let reply = respond(addr, request_target(&head));
            heads.lock().unwrap().push(head);
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: {}\r\nContent-Length: {}\r\n\
                 Connection: close\r\n\r\n{}",
                reply.content_type,
                reply.body.len(),
                reply.body
            );
        }
    });
    Ok(Origin { addr, seen })
}

/// [`serve`], or one `[SKIP]` line when `bind` cannot be bound on this host. A
/// failure under the sandbox knob: a demanded run must not lose a leg silently.
pub fn serve_or_skip<F>(bind: &str, respond: F) -> Option<Origin>
where
    F: Fn(SocketAddr, &str) -> Reply + Send + 'static,
{
    match serve(bind, respond) {
        Ok(origin) => Some(origin),
        Err(e) => SANDBOX_KNOB.report_unmet(
            SANDBOX_KNOB.action(),
            &format!("cannot bind a loopback origin on {bind}: {e}"),
        ),
    }
}

/// A workspace debug binary, or `[SKIP]` (a failure under the sandbox knob).
pub fn built_binary_or_skip(name: &str) -> Option<PathBuf> {
    let path = workspace_target_binary(name);
    if path.exists() {
        return Some(path);
    }
    SANDBOX_KNOB.report_unmet(
        SANDBOX_KNOB.action(),
        &format!("{name} binary not built; run cargo build --workspace"),
    )
}

/// Spawn the entry's worker in the given egress shape. `worker_name` is the
/// name the sidecar's audit rows carry (`web-fetch`, `web-research`).
///
/// The force-routed arm uses the production coupling with what
/// `spawn_worker_maybe_forced` derives for a web worker: the sidecar allowlist
/// is the policy's `Net::Allowlist`, the sidecar intercepts TLS, and decisions
/// go to `audit_log`. Returns the scratch root to remove, if one was made.
pub fn spawn_in(
    egress: Egress,
    worker_name: &str,
    entry: &ToolEntry,
    proxy_bin: &Path,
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
            let worker = spawn_worker(&*backend, &spec)
                .unwrap_or_else(|e| panic!("spawn {worker_name} under sandbox: {e}"));
            (worker, None)
        }
        Egress::ForceRouted => {
            let Net::Allowlist(allowlist) = &entry.policy.net else {
                panic!("{worker_name} must ask for Net::Allowlist, got {:?}", entry.policy.net);
            };
            let params = NetWorkerSpawn {
                backend: backend.as_ref(),
                sidecar_backend: backend.as_ref(),
                proxy_bin,
                spec: &spec,
                allowlist,
                worker_name,
                secret_fingerprints: &[],
                cert_pins_json: None,
                mitm: Mitm::Intercept { upstream_extra_ca: None },
            };
            // Short root: the sidecar's socket path must fit `sun_path`.
            let scratch_root = short_scratch_root(&format!("wl-{}", unique_suffix()));
            let worker = spawn_forced_net_worker(
                &params,
                &scratch_root,
                pg_decision_sink(pool.clone(), tokio::runtime::Handle::current()),
            )
            .unwrap_or_else(|e| panic!("force-routed {worker_name} + sidecar spawn: {e}"));
            (worker, Some(scratch_root))
        }
    }
}

/// Close the worker (and with it any sidecar), then remove the scratch root.
pub fn tear_down(worker: SupervisedWorker, scratch_root: Option<PathBuf>) {
    let _ = worker.close();
    if let Some(root) = scratch_root {
        let _ = std::fs::remove_dir_all(root);
    }
}

/// Wait for the sidecar's allow decision for `worker_name` dialling `addr` to
/// reach `audit_log`. The proxy records an IPv6 host as the bare address
/// (`::1`), without the brackets a URL or a `CONNECT` line writes it in.
pub async fn assert_allowed_connect_audited(
    pool: &sqlx::PgPool,
    worker_name: &str,
    addr: SocketAddr,
) {
    let host = addr.ip().to_string();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let rows = kastellan_db::audit::fetch_since(pool, 0, 1000)
            .await
            .expect("fetch audit rows");
        let found = rows.iter().any(|r| {
            r.actor == "egress_proxy"
                && r.action == "egress.allowed"
                && r.payload["worker"] == worker_name
                && r.payload["host"] == host.as_str()
                && r.payload["port"] == addr.port()
                // A failed upstream dial is also recorded as allowed.
                && r.payload["reason"] == "ok"
        });
        if found {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "no egress.allowed audit row for {worker_name} → {addr}; got {:?}",
            rows.iter()
                .map(|r| (&r.actor, &r.action, &r.payload))
                .collect::<Vec<_>>()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}
