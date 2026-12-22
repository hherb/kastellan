# kbench plan 1: spikes and local endpoints for `web.fetch`

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Answer the two questions the benchmark's later plans depend on (can a second Kastellan instance and a
second localmail be stood up cheaply), and let `web.fetch` and `web.research` read an operator-allowlisted loopback
`http` endpoint.

**Architecture:** Two throwaway spikes end in one committed note of findings. The product change adds one
operator-set environment key naming literal loopback `ip:port` endpoints. The core turns each into a `Net::Allowlist`
entry for the egress proxy (whose `decide` already dials an allowlisted literal address) and passes the key to the
worker, whose per-hop URL check gains a second accepted shape beside "`https`, allowlisted host, port 443".

**Tech Stack:** Rust (workspace crates `kastellan-net-classify`, `kastellan-worker-web-common`,
`kastellan-worker-web-fetch`, `kastellan-worker-web-research`, `kastellan-core`); bash and `uv` for the spikes.

**Spec:** `docs/superpowers/specs/2026-12-22-model-benchmark-design.md` (§6, §10 steps 0 and 1, §12, §13).

**This is plan 1 of 5.** The spec's §10 has five steps with different subsystems. Plans 2 to 5 (generator and mail;
web surface; knowledge and plans; full size and reporting) are each written when the one before it has landed,
because plan 2's instance handling depends on what Task 1 finds.

## Global Constraints

- AGPL-compatible dependencies only. This plan adds no third-party dependency.
- Linux and macOS are both first-class: every sandbox-policy input changed here is built and tested for both
  backends. No `cfg(target_os)` branch without its counterpart.
- No "spawn unsandboxed" path, and no weakening of `kastellan_net_classify::is_denied_range` or of
  `egress-proxy`'s `decide`. Neither function's behaviour changes in this plan.
- A hostname is never a local endpoint. Only a literal loopback IP with an explicit non-zero port qualifies.
- `https` on port 443 to an allowlisted host stays the only shape accepted for everything that is not a declared
  local endpoint.
- Clippy is enforced: `cargo clippy --workspace --all-targets -- -D warnings` stays clean.
- A new `[SKIP]` line is built with `skip_line`, a new evidence line with `e2e_line` (CLAUDE.md).
- The spikes must not write to the live Postgres cluster, the live localmail database, or
  `~/.config/kastellan/`. Stopping the live `kastellan.target` needs the operator's go-ahead at the time.
- Commits end with the attribution line the session gives. No push without the operator asking.

## Review Focus

1. **A redirect from a local endpoint to a public host, or from a public host to a local endpoint.** Expected: each
   hop is judged on its own shape; `http` to anything but a declared local endpoint is refused. (Task 4)
2. **A local endpoint written as a hostname, `localhost`, a private non-loopback address, port 0 or no port.**
   Expected: the daemon refuses the whole key at start with a message naming the bad entry; nothing is silently
   dropped or widened. (Tasks 3, 5 and 6)
3. **A URL naming the declared address on a different port, or `https` to the declared address.** Expected:
   refused. (Task 4)
4. **A URL with userinfo, or an IPv4-mapped IPv6 form of the loopback address (`[::ffff:127.0.0.1]`).** Expected:
   userinfo refused; the mapped form is refused in both places. (Tasks 3 and 4)
5. **The key unset or empty.** Expected: behaviour byte-identical to today, including every existing test. (Tasks
   4 to 6)

---

### Task 1: Spike A, a second Kastellan instance by hand

Throwaway. No tests, no product code. The deliverable is the findings note.

**Files:**
- Create: `docs/devel/notes/2026-12-22-kbench-spikes.md`

**Interfaces:**
- Produces: a note with a section "A second instance" that answers each question below with the command run and
  what it printed. Plan 2 is written from it.

- [ ] **Step 1: Ask the operator** before stopping the live target, and record the running model and the sha256 of
  `~/.config/kastellan/kastellan.env.local` so the restore can be verified.

- [ ] **Step 2: Bring up an instance under `~/.local/share/kastellan-bench/`** with its own Postgres cluster
  (`KASTELLAN_DATA_DIR`), `KASTELLAN_STATE_DIR`, a copy of the prompts (`KASTELLAN_PROMPTS_DIR`), and an env file
  outside `~/.config/kastellan/`. Run the `kastellan` binary directly, not through the supervisor (unit names are
  constants in `supervisor/src/specs.rs`). Look at `core/tests/supervisor_e2e.rs` and
  `tests-common`'s `bring_up_pg_cluster` for how tests make a cluster.

- [ ] **Step 3: Answer, in the note:**
  - Does the daemon start with the live target stopped? With it running?
  - Which paths, sockets or ports are fixed and collide (the guard's `127.0.0.1:8081`, broker and proxy UDS paths,
    sandbox scratch, the audit mirror)?
  - Does `kastellan-cli ask` with `KASTELLAN_DATA_DIR` set reach the bench instance and only it?
  - Does the guard have to be started for it, and can it share the live guard process?
  - What `kastellan-cli memory l1 add` and `tools allowlist add` do against the bench cluster.
  - How long a clean bring-up and tear-down take.
  - One `ask` of a no-tool question ("What is 17 times 23?") completes.

- [ ] **Step 4: Tear down, restart the live target, verify** the model in `/proc/<MainPID>/environ` and the env
  file hash match Step 1, and `NRestarts=0`.

- [ ] **Step 5: Write the verdict** at the top of the section: "isolated instance is cheap" with the exact launch
  recipe, or "it is not, because …" with what the spec's §12 fallback would need.

- [ ] **Step 6: Commit**

```bash
git add docs/devel/notes/2026-12-22-kbench-spikes.md
git commit -m "docs: kbench spike A — a second instance by hand"
```

### Task 2: Spike B, a second localmail holding an imported mbox

Throwaway, same note.

**Files:**
- Modify: `docs/devel/notes/2026-12-22-kbench-spikes.md` (add section "A second localmail")

**Interfaces:**
- Produces: the exact commands and config for a bench localmail, and the measured import and indexing times.

- [ ] **Step 1: Write a 50-message mbox by hand-rolled script** in the scratch directory: two files (inbox, sent),
  at least three messages with a text PDF attachment, two messages that are the same document forwarded, dates
  spread over 60 days. Standard library `mailbox` module.

- [ ] **Step 2: Stand up a second localmail** from `~/src/localmail` with `--config` pointing at a bench config:
  its own database (a new database name on a Postgres that is not the live localmail's data, or the bench cluster
  from Task 1), its own attachments root, its own port and token file. Do not touch
  `~/.config/localmail/config.toml` or the live database on port 5532.

- [ ] **Step 3: Import and index:** `localmail import <file> --account <archive account> --kind mbox` for each
  file, then extraction and embedding (`extract-backfill`, `embed-backfill`), watching `search-status`.

- [ ] **Step 4: Query through Kastellan's mail worker**, not curl: point `KASTELLAN_MAIL_ENDPOINT` and
  `KASTELLAN_MAIL_TOKEN_FILE` at the bench localmail and run `core`'s `mail_live_shape_e2e` against it, or drive
  the worker binary over stdio with `mail.search`, `mail.get_message`, `mail.get_attachment_text`.

- [ ] **Step 5: Answer, in the note:**
  - Does the bench localmail report `api_minor` ≥ 6 (the mail worker refuses less)?
  - How is an archive account created without an IMAP login?
  - Is the received date taken from the mbox `From ` line, and in which zone?
  - Do forwarded duplicates stay two messages?
  - Does attachment text come back for a hand-written text PDF, and what does a minimal valid one need?
  - Does search need the embedding model, which one, and does it contend with the planner model for the GPU?
  - Import, extraction and embedding time for 50 messages, and the estimate for 5 000.
  - Whether anything needed a change to localmail. If so, stop and raise it with the operator.

- [ ] **Step 6: Tear down the bench localmail, commit the note.**

```bash
git add docs/devel/notes/2026-12-22-kbench-spikes.md
git commit -m "docs: kbench spike B — a second localmail from an mbox"
```

### Task 3: `LocalEndpoints`, the one parser for the new key

**Files:**
- Create: `net-classify/src/local_endpoint.rs`
- Modify: `net-classify/src/lib.rs` (add `pub mod local_endpoint;`)

**Interfaces:**
- Produces:

```rust
pub const LOCAL_ENDPOINTS_ENV: &str = "KASTELLAN_WEB_LOCAL_ENDPOINTS";

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LocalEndpoints(Vec<std::net::SocketAddr>);

#[derive(Debug, PartialEq, Eq)]
pub enum LocalEndpointError {
    NotJsonArray(String),
    NotLiteral(String),      // a hostname, `localhost`, or anything that is not ip:port
    NotLoopback(String),     // a literal address outside loopback
    BadPort(String),         // missing, zero, or not a u16
}

impl LocalEndpoints {
    /// `raw` is a JSON array of strings: `["127.0.0.1:18711", "[::1]:18712"]`.
    /// `None`, `""` and `"[]"` all give the empty set. One bad entry fails the whole key.
    pub fn parse(raw: Option<&str>) -> Result<Self, LocalEndpointError>;
    pub fn is_empty(&self) -> bool;
    pub fn contains(&self, ip: std::net::IpAddr, port: u16) -> bool;
    /// `["127.0.0.1:18711", "[::1]:18712"]`: the form `Net::Allowlist` and the proxy's
    /// `HostAllowlist::from_endpoints` take.
    pub fn net_entries(&self) -> Vec<String>;
    /// The same list as the JSON the worker's env carries.
    pub fn to_env_json(&self) -> String;
}
```

- [ ] **Step 1: Write the failing tests** in `local_endpoint.rs`:

```rust
#[test]
fn unset_blank_and_empty_array_are_the_empty_set() {
    for raw in [None, Some(""), Some("  "), Some("[]")] {
        assert!(LocalEndpoints::parse(raw).unwrap().is_empty(), "{raw:?}");
    }
}

#[test]
fn literal_loopback_v4_and_v6_with_a_port_are_accepted() {
    let l = LocalEndpoints::parse(Some(r#"["127.0.0.1:18711","[::1]:18712","127.8.9.10:9000"]"#)).unwrap();
    assert!(l.contains("127.0.0.1".parse().unwrap(), 18711));
    assert!(l.contains("::1".parse().unwrap(), 18712));
    assert!(!l.contains("127.0.0.1".parse().unwrap(), 18712), "the port is part of the grant");
    assert_eq!(l.net_entries(), ["127.0.0.1:18711", "[::1]:18712", "127.8.9.10:9000"]);
    assert_eq!(LocalEndpoints::parse(Some(&l.to_env_json())).unwrap(), l, "round-trips");
}

#[test]
fn every_other_shape_fails_the_whole_key_and_names_the_entry() {
    use LocalEndpointError::*;
    let cases: &[(&str, fn(&LocalEndpointError) -> bool)] = &[
        (r#"["localhost:8080"]"#, |e| matches!(e, NotLiteral(s) if s == "localhost:8080")),
        (r#"["kb.lan:8080"]"#, |e| matches!(e, NotLiteral(_))),
        (r#"["http://127.0.0.1:8080"]"#, |e| matches!(e, NotLiteral(_))),
        (r#"["127.0.0.1:8080/x"]"#, |e| matches!(e, NotLiteral(_))),
        (r#"["10.0.0.3:8443"]"#, |e| matches!(e, NotLoopback(s) if s == "10.0.0.3:8443")),
        (r#"["192.168.1.5:80"]"#, |e| matches!(e, NotLoopback(_))),
        (r#"["[::ffff:127.0.0.1]:8080"]"#, |e| matches!(e, NotLoopback(_))),
        (r#"["127.0.0.1"]"#, |e| matches!(e, BadPort(_))),
        (r#"["127.0.0.1:0"]"#, |e| matches!(e, BadPort(_))),
        (r#"["127.0.0.1:70000"]"#, |e| matches!(e, BadPort(_))),
        (r#"["127.0.0.1:18711","kb.lan:1"]"#, |e| matches!(e, NotLiteral(_))),
        (r#"127.0.0.1:18711"#, |e| matches!(e, NotJsonArray(_))),
        (r#"[18711]"#, |e| matches!(e, NotJsonArray(_))),
    ];
    for (raw, want) in cases {
        let e = LocalEndpoints::parse(Some(raw)).unwrap_err();
        assert!(want(&e), "{raw}: {e:?}");
    }
}
```

The IPv4-mapped form is refused outright: `Ipv6Addr::is_loopback` is false for it, and declaring it would be a
second spelling of one grant.

- [ ] **Step 2: Run to see them fail**

Run: `cargo test -p kastellan-net-classify local_endpoint`
Expected: does not compile, `LocalEndpoints` not found.

- [ ] **Step 3: Implement** the type as declared. `serde_json` is the only parsing dependency; if `net-classify`
  does not have it, add `serde_json` from the workspace (already used across the tree). `Display` for the error
  names the entry and says "a local endpoint is a literal loopback address with a port, like 127.0.0.1:18711".

- [ ] **Step 4: Run to see them pass**

Run: `cargo test -p kastellan-net-classify`
Expected: all pass, including the existing `is_denied_range` tests unchanged.

- [ ] **Step 5: Commit**

```bash
git add net-classify
git commit -m "feat(net-classify): LocalEndpoints, literal loopback ip:port grants"
```

### Task 4: one URL rule for every hop, in `web-common`

**Files:**
- Modify: `workers/web-common/Cargo.toml` (add `kastellan-net-classify = { path = "../../net-classify", version = "0.2.0" }`)
- Modify: `workers/web-common/src/fetch.rs`
- Modify: `workers/web-common/src/testing.rs` (a helper `local(&["127.0.0.1:18711"]) -> LocalEndpoints`)

**Interfaces:**
- Consumes: `kastellan_net_classify::local_endpoint::LocalEndpoints` (Task 3).
- Produces, in `kastellan_worker_web_common::fetch`:

```rust
/// What a fetch may reach: allowlisted hosts over https:443, plus declared local endpoints over http.
pub struct FetchPolicy {
    pub allowlist: HostAllowlist,
    pub local: LocalEndpoints,
}

/// Why one URL is refused. `check_hop` is the single rule; `drive` applies it to every hop.
pub enum HopDenied {
    NonHttps(String),
    HostMissing,
    HostDenied(String),
    PortDenied(u16),
    Userinfo,
}

pub fn check_hop(policy: &FetchPolicy, url: &Url) -> Result<(), HopDenied>;

pub fn drive<T: HttpGet>(transport: &T, policy: &FetchPolicy, start: Url) -> Result<FetchOutcome, FetchError>;
```

`FetchError` gains `Userinfo`; its other variants keep their names. The rule, in order:
1. A URL with a username or password is `Userinfo`.
2. No host is `HostMissing`.
3. Scheme `http`, host a literal IP, and `policy.local.contains(ip, port)` (port from the URL, default 80): allowed.
4. Scheme not `https`: `NonHttps`.
5. Host not on `policy.allowlist`: `HostDenied`.
6. Port not 443: `PortDenied`.

So `https` to a declared local address falls through to rule 5 and is refused unless the operator also allowlisted
that host, exactly as today.

- [ ] **Step 1: Write the failing tests** in `fetch.rs`'s test module (keep every existing test, changing only the
  call shape to pass a `FetchPolicy` with `LocalEndpoints::default()`):

```rust
fn policy(hosts: &[&str], locals: &[&str]) -> FetchPolicy {
    FetchPolicy { allowlist: al(hosts), local: local(locals) }
}
fn hop(p: &FetchPolicy, u: &str) -> Result<(), HopDenied> { check_hop(p, &Url::parse(u).unwrap()) }

#[test]
fn a_declared_local_endpoint_is_reachable_over_http_only_on_its_port() {
    let p = policy(&["example.com"], &["127.0.0.1:18711"]);
    assert!(hop(&p, "http://127.0.0.1:18711/wiki/A").is_ok());
    assert!(matches!(hop(&p, "http://127.0.0.1:18712/"), Err(HopDenied::NonHttps(_))));
    assert!(matches!(hop(&p, "http://127.0.0.1/"), Err(HopDenied::NonHttps(_))));
    assert!(matches!(hop(&p, "https://127.0.0.1:18711/"), Err(HopDenied::HostDenied(_))));
    assert!(matches!(hop(&p, "http://localhost:18711/"), Err(HopDenied::NonHttps(_))));
    assert!(matches!(hop(&p, "http://[::ffff:127.0.0.1]:18711/"), Err(HopDenied::NonHttps(_))));
    assert!(matches!(hop(&p, "http://user:pw@127.0.0.1:18711/"), Err(HopDenied::Userinfo)));
}

#[test]
fn with_no_local_endpoints_the_rule_is_todays() {
    let p = policy(&["example.com"], &[]);
    assert!(hop(&p, "https://example.com/").is_ok());
    assert!(matches!(hop(&p, "http://example.com/"), Err(HopDenied::NonHttps(_))));
    assert!(matches!(hop(&p, "http://127.0.0.1:18711/"), Err(HopDenied::NonHttps(_))));
    assert!(matches!(hop(&p, "https://example.com:8443/"), Err(HopDenied::PortDenied(8443))));
    assert!(matches!(hop(&p, "https://other.org/"), Err(HopDenied::HostDenied(_))));
}

#[test]
fn a_redirect_is_judged_hop_by_hop_across_the_local_boundary() {
    let p = policy(&["example.com"], &["127.0.0.1:18711"]);
    // local -> allowlisted public https: followed
    let t = FakeGet::new(vec![redirect_to("https://example.com/x"), ok_resp("pub")]);
    assert_eq!(drive(&t, &p, Url::parse("http://127.0.0.1:18711/a").unwrap()).ok().unwrap().body, b"pub");
    // public -> declared local: followed (the operator declared it)
    let t = FakeGet::new(vec![redirect_to("http://127.0.0.1:18711/b"), ok_resp("loc")]);
    assert_eq!(drive(&t, &p, Url::parse("https://example.com/").unwrap()).ok().unwrap().body, b"loc");
    // local -> undeclared local port: refused, and the transport is not called for it
    let t = FakeGet::new(vec![redirect_to("http://127.0.0.1:5432/")]);
    assert!(matches!(drive(&t, &p, Url::parse("http://127.0.0.1:18711/a").unwrap()), Err(FetchError::NonHttps(_))));
    assert_eq!(t.calls(), 1);
    // local -> public http: refused
    let t = FakeGet::new(vec![redirect_to("http://example.com/")]);
    assert!(matches!(drive(&t, &p, Url::parse("http://127.0.0.1:18711/a").unwrap()), Err(FetchError::NonHttps(_))));
}
```

If `FakeGet` has no call counter, add `pub fn calls(&self) -> usize` to it in `testing.rs`.

- [ ] **Step 2: Run to see them fail**

Run: `cargo test -p kastellan-worker-web-common fetch`
Expected: does not compile, `FetchPolicy` not found.

- [ ] **Step 3: Implement** `FetchPolicy`, `HopDenied`, `check_hop`, and change `drive` to call `check_hop` at the
  top of each hop, mapping `HopDenied` onto the matching `FetchError` variant (`HostMissing` → `BadUrl("url has no
  host")`, as today). Keep `HTTPS_PORT` and `MAX_REDIRECTS`.

- [ ] **Step 4: Run to see them pass**

Run: `cargo test -p kastellan-worker-web-common`
Expected: all pass. The workspace does not build yet (callers of `drive`); Tasks 5 and 6 fix them.

- [ ] **Step 5: Commit**

```bash
git add workers/web-common
git commit -m "feat(web-common): one per-hop URL rule; declared local endpoints over http"
```

### Task 5: `web.fetch` and `web.research` use the rule

**Files:**
- Modify: `workers/web-fetch/src/handler.rs`
- Modify: `workers/web-research/src/research.rs`, `workers/web-research/src/handler.rs`

**Interfaces:**
- Consumes: `FetchPolicy`, `check_hop`, `HopDenied`, `drive` (Task 4); `LocalEndpoints::parse`,
  `LOCAL_ENDPOINTS_ENV` (Task 3).
- Produces: both workers read `KASTELLAN_WEB_LOCAL_ENDPOINTS` in `from_env` and refuse to start on a parse error
  (`anyhow` error naming the entry). No change to either tool's JSON-RPC params or result.

- [ ] **Step 1: Write the failing tests.** In `web-fetch/src/handler.rs`, beside `non_https_is_policy_denied`:

```rust
#[test]
fn a_declared_local_endpoint_is_fetched_over_http() {
    let t = FakeGet::new(vec![html_resp("<html><title>KB</title><body><p>fact 42</p></body></html>")]);
    let mut h = WebFetchHandler::with_parts(policy(&[], &["127.0.0.1:18711"]), t);
    let v = h.call("web.fetch", json!({"url": "http://127.0.0.1:18711/a"})).unwrap();
    assert_eq!(v["final_url"], "http://127.0.0.1:18711/a");
    assert!(v["text"].as_str().unwrap().contains("fact 42"));
}

#[test]
fn an_undeclared_local_address_is_policy_denied_before_any_request() {
    let t = FakeGet::new(vec![]);
    let mut h = WebFetchHandler::with_parts(policy(&[], &["127.0.0.1:18711"]), t);
    for url in ["http://127.0.0.1:5432/", "http://localhost:18711/", "http://10.0.0.3:8443/"] {
        let e = h.call("web.fetch", json!({"url": url})).unwrap_err();
        assert_eq!(e.code, codes::POLICY_DENIED, "{url}");
    }
}
```

  In `web-research/src/research.rs`, beside the existing allowlist test: a search hit at
  `http://127.0.0.1:18711/a` is fetched and appears in `sources` when the endpoint is declared, and appears in
  `unfetched` when it is not. Use the module's existing `direct_json` / `search_json` helpers.

- [ ] **Step 2: Run to see them fail**

Run: `cargo test -p kastellan-worker-web-fetch -p kastellan-worker-web-research`
Expected: does not compile.

- [ ] **Step 3: Implement.**
  - `web-fetch`: `WebFetchHandler` holds a `FetchPolicy` in place of the `HostAllowlist`; `check_url` becomes
    `Url::parse` then `check_hop`, and `CheckError` is replaced by mapping `HopDenied` to the same codes as now
    (`Userinfo` → `POLICY_DENIED`, "url carries credentials"). The two "https on 443 only" messages become "https on
    443, or a declared local endpoint".
  - `web-research`: `hit_allowed` becomes `check_hop(policy, &url).is_ok()`; `fetch_and_chunk` and its callers take
    `&FetchPolicy`; `short_fetch_reason` gains the `Userinfo` arm.

- [ ] **Step 4: Run to see them pass**

Run: `cargo test -p kastellan-worker-web-fetch -p kastellan-worker-web-research && cargo build --workspace`
Expected: all pass; the workspace builds.

- [ ] **Step 5: Commit**

```bash
git add workers/web-fetch workers/web-research
git commit -m "feat(web-fetch, web-research): read declared local endpoints"
```

### Task 6: the core declares the endpoints to the sandbox and the worker

**Files:**
- Modify: `core/src/workers/web_fetch.rs` (`web_fetch_entry`, `web_fetch_firecracker_entry`, `WebFetchManifest::resolve`, the tool doc)
- Modify: `core/src/workers/web_research.rs` (the content-host half of its union allowlist, both entries, `resolve`)
- Modify: `core/src/workers/endpoint_guard.rs` only if `screen_net_allowlist` flags a literal `ip:port` entry

**Interfaces:**
- Consumes: `LocalEndpoints` (Task 3).
- Produces:
  - `web_fetch_entry(binary: PathBuf, allowlist: &[String], local: &LocalEndpoints) -> ToolEntry` and the same
    added parameter on `web_fetch_firecracker_entry`, `web_research_entry` and its Firecracker and broker variants.
  - `Net::Allowlist` = `allowlist_to_net_entries(allowlist)` followed by `local.net_entries()`.
  - The policy env gains `(LOCAL_ENDPOINTS_ENV, local.to_env_json())` only when `local` is non-empty.
  - `resolve` reads the key through `ctx.get_env`. On a parse error the tool resolves as **not registered**, with
    the reason carrying the error text, the same way a missing binary is reported. It never registers with the
    key ignored.
  - `allowlist_to_net_entries` is unchanged; `browser-driver` does not get local endpoints.

- [ ] **Step 1: Write the failing tests** in `web_fetch.rs`'s test module:

```rust
#[test]
fn local_endpoints_reach_the_net_policy_and_the_worker_env_verbatim() {
    let local = LocalEndpoints::parse(Some(r#"["127.0.0.1:18711"]"#)).unwrap();
    let e = web_fetch_entry(PathBuf::from("/bin/w"), &["en.wikipedia.org".into()], &local);
    assert_eq!(e.policy.net, Net::Allowlist(vec!["en.wikipedia.org:443".into(), "127.0.0.1:18711".into()]));
    assert!(e.policy.env.contains(&("KASTELLAN_WEB_LOCAL_ENDPOINTS".into(), r#"["127.0.0.1:18711"]"#.into())));
}

#[test]
fn with_no_local_endpoints_the_entry_is_byte_identical_to_before() {
    let e = web_fetch_entry(PathBuf::from("/bin/w"), &["en.wikipedia.org".into()], &LocalEndpoints::default());
    assert_eq!(e.policy.net, Net::Allowlist(vec!["en.wikipedia.org:443".into()]));
    assert!(e.policy.env.iter().all(|(k, _)| k != "KASTELLAN_WEB_LOCAL_ENDPOINTS"));
}

#[test]
fn a_malformed_key_leaves_the_tool_unregistered_and_says_why() {
    // resolve() with get_env returning Some(r#"["kb.lan:8080"]"#) for LOCAL_ENDPOINTS_ENV:
    // the Resolution is the not-registered variant and its reason contains "kb.lan:8080".
}
```

  Write the third test against whatever `Resolution` variant a missing binary produces today; assert on the variant
  and on the reason text. Mirror all three in `web_research.rs`. Add one test that
  `endpoint_guard::screen_net_allowlist` does not flag `127.0.0.1:18711` as malformed or dead.

- [ ] **Step 2: Run to see them fail**

Run: `cargo test -p kastellan-core --lib workers::web_fetch workers::web_research`
Expected: does not compile.

- [ ] **Step 3: Implement** as the Interfaces block says. Update `web.fetch`'s `ToolDoc`: summary "Fetch one known
  URL and return its readable extracted text", param "absolute https URL, or an http URL at a local endpoint the
  operator has declared". Fix every other caller of the changed entry functions (tests, `registry_build`, the e2e
  suites) by passing `&LocalEndpoints::default()`.

- [ ] **Step 4: Run to see them pass**

Run: `cargo test -p kastellan-core --lib workers:: && cargo clippy --workspace --all-targets -- -D warnings`
Expected: all pass; clippy clean.

- [ ] **Step 5: Commit**

```bash
git add core
git commit -m "feat(core): declared local endpoints reach the web workers' sandbox policy"
```

### Task 6b: the planner is told about declared local endpoints

**Why:** the planner-facing `allowed:` line of a domain tool is built from `tool_allowlists` rows only. With a
local endpoint declared and no rows (the benchmark instance's exact state), the planner reads "no host is
currently permitted — this tool can currently reach nothing" about a tool that works, and with rows it reads
"only these hosts are reachable" about a set that leaves the local endpoint out. Both are false statements of a
real restriction, the failure class of issue #533.

**Files:**
- Modify: `core/src/prompt_assembly/allowed_values.rs`, `core/src/prompt_assembly/allowed_values/tests.rs`
- Modify: `core/src/registry_build.rs`, `core/src/registry_build/tests.rs`

**Interfaces:**
- Consumes: `LocalEndpoints::parse`, `net_entries()`, `LOCAL_ENDPOINTS_ENV` (Task 3); the env pair Task 6 puts in
  `entry.policy.env`.
- Produces:
  - `AdvertisedTool::and_local_endpoints(self, local: &[String]) -> Self`, a builder called after
    `with_allowlist` / `with_opaque_allowlist`. `local` holds `ip:port` strings as `net_entries()` gives them
    (`127.0.0.1:18711`, `[::1]:18712`). An empty slice returns `self` unchanged, byte for byte. It is never
    called on a `without_allowlist` tool (debug-assert that `allowed` is `Some`; in release leave such a tool
    unchanged).
  - In `assemble_registry`, the local set of a registering tool is read back from **the entry's own policy env**
    (`entry.policy.env`, key `LOCAL_ENDPOINTS_ENV`, parsed with `LocalEndpoints::parse`), not from `ctx.get_env`:
    the line then describes what this worker was actually given, and a manifest that does not pass the key on
    can never be advertised as having local endpoints. A value that fails to parse (it cannot, since
    `to_env_json` wrote it) is logged with `tracing::error!` and treated as none.
  - When the set is non-empty, one `tracing::info!` per tool naming the tool and the endpoints, next to
    "registering tool".

**Exact wording.** `LOCAL_LEAD` is one const:

```
reachable over plain http (not https) at exactly these local addresses
```

Each address is rendered as a URL prefix, escaped and backtick-quoted like every other advertised value:
`` `http://127.0.0.1:18711` ``, `` `http://[::1]:18712` ``. They go through `select_advertised` (sorted, both
caps), with the same "showing N of M permitted values; " prefix on the local part when a cap withholds one.

| rows of the declared kind | local endpoints | line |
| --- | --- | --- |
| some | none | unchanged |
| none | none | unchanged ("no host is currently permitted — this tool can currently reach nothing, …") |
| some | some | `<the unchanged line>; also <LOCAL_LEAD>: <addresses>` |
| none | some | `no public host is currently permitted; <LOCAL_LEAD>: <addresses>` |
| opaque (rows of another kind) | some | `<the unchanged opaque line>; also <LOCAL_LEAD>: <addresses>` |

The fourth row must not contain "reach nothing" or "calls will fail".

- [ ] **Step 1: Write the failing tests.**

  In `allowed_values/tests.rs`:

```rust
fn web_doc() -> ToolDoc { /* any compiled-in ToolDoc the module's other tests use */ }

#[test]
fn no_local_endpoints_leaves_every_line_byte_identical() {
    for entries in [v(&[]), v(&["en.wikipedia.org"])] {
        let plain = AdvertisedTool::with_allowlist(web_doc(), EntryKind::Domain, &entries);
        let same = AdvertisedTool::with_allowlist(web_doc(), EntryKind::Domain, &entries).and_local_endpoints(&[]);
        assert_eq!(plain.allowed(), same.allowed());
    }
    let opaque = AdvertisedTool::with_opaque_allowlist(web_doc(), 2);
    let same = AdvertisedTool::with_opaque_allowlist(web_doc(), 2).and_local_endpoints(&[]);
    assert_eq!(opaque.allowed(), same.allowed());
}

#[test]
fn a_local_endpoint_with_no_rows_is_not_described_as_reaching_nothing() {
    let t = AdvertisedTool::with_allowlist(web_doc(), EntryKind::Domain, &[]).and_local_endpoints(&v(&["127.0.0.1:18711"]));
    assert_eq!(
        t.allowed().unwrap(),
        "no public host is currently permitted; reachable over plain http (not https) at exactly these local \
         addresses: `http://127.0.0.1:18711`"
    );
}

#[test]
fn local_endpoints_follow_the_host_list() {
    let plain = AdvertisedTool::with_allowlist(web_doc(), EntryKind::Domain, &v(&["en.wikipedia.org"]));
    let t = AdvertisedTool::with_allowlist(web_doc(), EntryKind::Domain, &v(&["en.wikipedia.org"]))
        .and_local_endpoints(&v(&["[::1]:18712", "127.0.0.1:18711"]));
    assert_eq!(
        t.allowed().unwrap(),
        format!(
            "{}; also reachable over plain http (not https) at exactly these local addresses: \
             `http://127.0.0.1:18711`, `http://[::1]:18712`",
            plain.allowed().unwrap()
        )
    );
}

#[test]
fn local_endpoints_follow_an_opaque_allowlist() {
    let t = AdvertisedTool::with_opaque_allowlist(web_doc(), 2).and_local_endpoints(&v(&["127.0.0.1:18711"]));
    let line = t.allowed().unwrap();
    assert!(line.starts_with("2 permitted values are configured"), "{line}");
    assert!(line.ends_with("; also reachable over plain http (not https) at exactly these local addresses: `http://127.0.0.1:18711`"), "{line}");
}

#[test]
fn more_local_endpoints_than_the_cap_says_so() {
    let many: Vec<String> = (0..ADVERTISED_ALLOWLIST_MAX + 1).map(|i| format!("127.0.0.1:{}", 20000 + i)).collect();
    let t = AdvertisedTool::with_allowlist(web_doc(), EntryKind::Domain, &[]).and_local_endpoints(&many);
    assert!(t.allowed().unwrap().contains(&format!("showing {} of {} permitted values", ADVERTISED_ALLOWLIST_MAX, ADVERTISED_ALLOWLIST_MAX + 1)));
}
```

  In `registry_build/tests.rs`, using the module's existing fake manifest and `test_ctx` (give the fake manifest a
  way to register an entry whose `policy.env` carries the pair and whose `Net::Allowlist` carries the entry, the
  way Task 6's real manifests do):
  - `a_declared_local_endpoint_is_advertised_from_the_entrys_own_env`: zero rows, the entry's env carries
    `["127.0.0.1:18711"]`; the tool's advertised line equals the fourth table row.
  - `a_local_endpoint_only_in_the_daemon_env_is_not_advertised`: `ctx.get_env` returns the key but the entry's env
    does not carry it; the line is the unchanged zero-rows line.
  - `web_fetch_with_a_declared_endpoint_advertises_it_end_to_end`: the real `WebFetchManifest` through
    `assemble_registry` with the key set in `ctx.get_env` and one `en.wikipedia.org` domain row; the `web.fetch`
    doc's line contains both `` `en.wikipedia.org` `` and `` `http://127.0.0.1:18711` ``. Mirror it for
    `web.research`.

- [ ] **Step 2: Run to see them fail**

Run: `cargo test -p kastellan-core --lib prompt_assembly::allowed_values registry_build`
Expected: does not compile (`and_local_endpoints` missing).

- [ ] **Step 3: Implement** as the Interfaces block and the table say. Update the module doc of
  `allowed_values.rs` (the list of constructors that put values on the line now has a fourth member, and it
  escapes) and the comment above the zero-rows branch of `render_allowed_values` (a domain tool at zero rows can
  still have local endpoints; the caller composes that).

- [ ] **Step 4: Run to see them pass**

Run: `cargo test -p kastellan-core --lib && cargo clippy --workspace --all-targets -- -D warnings`
Expected: all pass; clippy clean.

- [ ] **Step 5: Commit**

```bash
git add core
git commit -m "feat(core): the planner is told about declared local endpoints"
```

#### Task 6b, revision 1 (after review): the wording and the all-rows-dead case

This revision **replaces** the "Produces" builder, the wording table and the affected tests above. Everything
else in the task stands.

**Why.** (1) The first wording appended "; also reachable …" to a line that begins "only these hosts are
reachable", so the sentence claimed exclusivity and then retracted it; the opaque line's "a value that is not
among them is refused" was likewise false for the local addresses. (2) `endpoint_guard::partition_dead_rows`
passes every row through when all of them are dead, on the premise that a `NetScreen::Warn` never covers every
row. Declared local endpoints are live net entries, so that premise fails: force-routed, the only row
`localhost`, plus a local endpoint, advertised `localhost` as reachable.

**Interfaces (replacing `and_local_endpoints` and the `no_host_rows` flag, which are removed):**
- `AdvertisedTool::with_allowlist_and_local_endpoints(doc: ToolDoc, kind: EntryKind, entries: &[String], local: &[String]) -> Self`
- `AdvertisedTool::with_opaque_allowlist_and_local_endpoints(doc: ToolDoc, configured: usize, local: &[String]) -> Self`
- With `local` empty each returns exactly what `with_allowlist` / `with_opaque_allowlist` returns (delegate to
  them). Local endpoints exist only for `EntryKind::Domain`: `debug_assert!` that, and for any other kind ignore
  `local` and return the plain line.
- The line is composed from its parts at render time. No rendered string is extended, inspected or matched.
- `partition_dead_rows(rows, dead_net_entries, other_live_entries: bool)`: when `other_live_entries` is true the
  "every row withheld ⇒ withhold nothing" degrade does not apply (the rows really are all dead; `live` is empty
  and `withheld` is all of them). When false, behaviour is exactly as today. `assemble_registry` passes
  `!local_endpoints.is_empty()`. Update the function's doc comment: the proper-subset premise holds for the
  row-derived entries only when no other live entry exists.

**Exact wording.** Parts:

```
HOSTS  = over https, these hosts{T} (an entry starting with '.' covers that domain and all its subdomains; the leading dot is not part of a hostname you send): {hosts}
LOCAL  = over plain http (not https), these local addresses{T}: {addresses}
{T}    = "" when nothing is withheld by a cap, else " (showing N of M)"
```

Inside HOSTS, when a cap withholds a host, the parenthesis reads
`(showing N of M; an entry starting with '.' covers …)` — one parenthesis, not two.

| rows of the declared kind | local | line |
| --- | --- | --- |
| any | none | unchanged, byte for byte (the existing constructors) |
| some | some | `only these are reachable: {HOSTS}; and {LOCAL}` |
| none | some | `no public host is currently permitted; only these are reachable: {LOCAL}` |
| opaque (`configured` rows of another kind) | some | `{configured} permitted values are configured but none is stored in a form this build can describe, so none can be listed here; they are still enforced — ask an operator to correct the rows. Besides those, only these are reachable: {LOCAL}` |
| some, but every one too long to show (not reachable for domain rows; fail safe) | some | `{M} permitted values are configured but each is too long to show here; they are still enforced — ask an operator to shorten them. Besides those, only these are reachable: {LOCAL}` |

No line with a local endpoint contains "reach nothing", "calls will fail", "only these hosts are reachable" or
"a value that is not among them is refused".

**Tests (replacing the five `allowed_values` tests; keep their names where the case is the same):**

```rust
const HOSTS_GLOSS: &str = "(an entry starting with '.' covers that domain and all its subdomains; the leading dot is not part of a hostname you send)";

#[test]
fn no_local_endpoints_leaves_every_line_byte_identical() {
    for entries in [v(&[]), v(&["en.wikipedia.org"])] {
        let plain = AdvertisedTool::with_allowlist(web_doc(), EntryKind::Domain, &entries);
        let same = AdvertisedTool::with_allowlist_and_local_endpoints(web_doc(), EntryKind::Domain, &entries, &[]);
        assert_eq!(plain.allowed(), same.allowed());
    }
    let opaque = AdvertisedTool::with_opaque_allowlist(web_doc(), 2);
    let same = AdvertisedTool::with_opaque_allowlist_and_local_endpoints(web_doc(), 2, &[]);
    assert_eq!(opaque.allowed(), same.allowed());
}

#[test]
fn a_local_endpoint_with_no_rows_is_not_described_as_reaching_nothing() {
    let t = AdvertisedTool::with_allowlist_and_local_endpoints(web_doc(), EntryKind::Domain, &[], &v(&["127.0.0.1:18711"]));
    assert_eq!(
        t.allowed().unwrap(),
        "no public host is currently permitted; only these are reachable: over plain http (not https), these \
         local addresses: `http://127.0.0.1:18711`"
    );
}

#[test]
fn hosts_and_local_endpoints_are_one_exclusive_list() {
    let t = AdvertisedTool::with_allowlist_and_local_endpoints(
        web_doc(), EntryKind::Domain, &v(&["en.wikipedia.org"]), &v(&["[::1]:18712", "127.0.0.1:18711"]));
    assert_eq!(
        t.allowed().unwrap(),
        format!(
            "only these are reachable: over https, these hosts {HOSTS_GLOSS}: `en.wikipedia.org`; and over plain \
             http (not https), these local addresses: `http://127.0.0.1:18711`, `http://[::1]:18712`"
        )
    );
}

#[test]
fn an_opaque_allowlist_with_local_endpoints_does_not_say_everything_else_is_refused() {
    let t = AdvertisedTool::with_opaque_allowlist_and_local_endpoints(web_doc(), 2, &v(&["127.0.0.1:18711"]));
    assert_eq!(
        t.allowed().unwrap(),
        "2 permitted values are configured but none is stored in a form this build can describe, so none can be \
         listed here; they are still enforced — ask an operator to correct the rows. Besides those, only these \
         are reachable: over plain http (not https), these local addresses: `http://127.0.0.1:18711`"
    );
}

#[test]
fn a_cap_on_either_list_is_stated_inside_that_list() {
    let hosts: Vec<String> = (0..ADVERTISED_ALLOWLIST_MAX + 1).map(|i| format!("h{i:02}.example.org")).collect();
    let locals: Vec<String> = (0..ADVERTISED_ALLOWLIST_MAX + 1).map(|i| format!("127.0.0.1:{}", 20000 + i)).collect();
    let n = ADVERTISED_ALLOWLIST_MAX;
    let line = AdvertisedTool::with_allowlist_and_local_endpoints(web_doc(), EntryKind::Domain, &hosts, &locals)
        .allowed().unwrap().to_string();
    assert!(line.starts_with(&format!("only these are reachable: over https, these hosts (showing {n} of {}; an entry starting with '.'", n + 1)), "{line}");
    assert!(line.contains(&format!("; and over plain http (not https), these local addresses (showing {n} of {}): `http://127.0.0.1:", n + 1)), "{line}");
    assert!(!line.contains("permitted values"), "{line}");
}

#[test]
fn no_line_with_a_local_endpoint_keeps_a_claim_the_endpoint_makes_false() {
    let l = v(&["127.0.0.1:18711"]);
    for line in [
        AdvertisedTool::with_allowlist_and_local_endpoints(web_doc(), EntryKind::Domain, &[], &l),
        AdvertisedTool::with_allowlist_and_local_endpoints(web_doc(), EntryKind::Domain, &v(&["a.example"]), &l),
        AdvertisedTool::with_opaque_allowlist_and_local_endpoints(web_doc(), 3, &l),
    ].iter().map(|t| t.allowed().unwrap().to_string()) {
        for stale in ["reach nothing", "calls will fail", "only these hosts are reachable", "not among them is refused"] {
            assert!(!line.contains(stale), "{stale:?} in {line}");
        }
    }
}
```

In `endpoint_guard.rs`'s tests: `every_row_dead_beside_another_live_entry_withholds_every_row`
(`partition_dead_rows(&["localhost"], &["localhost:443"], true)` gives `(vec![], vec!["localhost"])`), and the
three existing `partition_dead_rows` tests pass `false` with unchanged expectations.

In `registry_build/tests.rs`: update the existing 6b tests to the new strings, and add
`a_dead_only_row_beside_a_local_endpoint_is_not_advertised`: force-routed ctx, one domain row `localhost`, the
entry's net list `["localhost:443", "127.0.0.1:18711"]` and its env carrying the pair; the tool registers, and its
line equals the "none | some" row (no `localhost` in it).

Run: `cargo test -p kastellan-core --lib && cargo clippy --workspace --all-targets -- -D warnings`

Commit: `fix(core): local endpoints and hosts are one exclusive list; an all-dead row set is not advertised`

### Task 7: a real round-trip, under the real sandbox and the real proxy

**Files:**
- Modify: `core/tests/web_fetch_e2e.rs`

**Interfaces:**
- Consumes: `web_fetch_entry(.., &LocalEndpoints)` (Task 6); the file's existing `ready_or_skip`, `dispatch_runtime`
  and skip helpers; the force-routing set-up in `core/tests/egress_force_routing_e2e.rs`.
- Produces: two tests that run on Linux and macOS without the internet.

- [ ] **Step 1: Write the tests.**

  `declared_local_endpoint_round_trips`: bind a `std::net::TcpListener` on `127.0.0.1:0`, serve one fixed HTML page
  from a thread, declare that address, dispatch `web.fetch` for it through `tool_host::dispatch`, and assert the
  page's marker text is in `text` and `final_url` is the `http://127.0.0.1:<port>/…` URL.

  `undeclared_local_port_is_refused`: bind a second listener that panics if it is ever connected to, declare only
  the first, fetch the second's URL, assert `POLICY_DENIED`.

  Run each in both modes the file can reach: the legacy direct path, and force-routed through the egress proxy
  (private netns on Linux). In the force-routed mode also assert an `audit_log` row for the allowed CONNECT to
  `127.0.0.1:<port>`. Use `skip_line` for a missing precondition and announce a met one with `e2e_line` under the
  sandbox knob, as the neighbouring tests do.

- [ ] **Step 2: Run to see them fail or skip honestly**

Run: `KASTELLAN_PG_REQUIRE_E2E=1 KASTELLAN_SANDBOX_REQUIRE_E2E=1 cargo test -p kastellan-core --test web_fetch_e2e -- --nocapture`
Expected before Task 6 is in the build: compile error. After: both pass with `[E2E]` lines and no `[SKIP]`.

- [ ] **Step 3: If the force-routed leg fails**, the cause is in how the proxy tunnels plain `http` after CONNECT
  or how the netns reaches host loopback. Do not relax `decide`. The search worker already reaches a literal
  loopback endpoint this way (`core/src/workers/web_search.rs`, "a literal loopback endpoint stays reachable");
  make `web.fetch` take the same path, and stop to report if that is not possible without a policy change.

- [ ] **Step 4: Run the gate profiles that cover the touched suites**

Run: `bash scripts/run-e2e-gate.sh --list`, then the profile that contains `web_fetch_e2e` (add the two tests to
its floor if the profile pins exact counts), and `cargo test --workspace`.
Expected: the profile's verdict passes; workspace tests pass with counts reconciled against HANDOVER's baseline
plus the tests this plan adds.

- [ ] **Step 5: Commit**

```bash
git add core/tests/web_fetch_e2e.rs scripts
git commit -m "test(core): web.fetch round-trips a declared local endpoint, both egress modes"
```

### Task 7c: a public page cannot redirect the tool to a local endpoint

**Why:** `drive` judges every redirect hop on its own shape, so an allowlisted website (or an open redirector on
one) can answer with a 3xx to `http://127.0.0.1:18711/<any path and query>` and the worker follows it with no
planner decision. A declared local endpoint should be reachable only when the request was aimed at it: by the URL
the caller passed, or by a redirect from a local endpoint. This supersedes Review Focus 1's "each hop is judged on
its own shape" for the public → local direction only.

**Files:**
- Modify: `workers/web-common/src/fetch.rs` (and `testing.rs` only if a helper is missing)
- Modify: `workers/web-fetch/src/handler.rs`, `workers/web-research/src/research.rs`

**Interfaces:**
- `pub enum HopKind { Public, Local }` (`Debug, Clone, Copy, PartialEq, Eq`).
- `check_hop(policy: &FetchPolicy, url: &Url) -> Result<HopKind, HopDenied>`: `Local` exactly when the hop is
  accepted by the local-endpoint rule (scheme `http`, literal-IP host, declared `ip:port`); `Public` for an accepted
  `https` hop. The order of refusals and every `HopDenied` case are unchanged.
- `FetchError::LocalFromPublic(String)` carrying the refused target as `host:port`. `drive` returns it when a
  redirect's target is `Local` and the hop that issued the redirect was `Public`. It is checked after `check_hop`
  accepts the target, and before any request to the target.
- Allowed, unchanged: the first URL being local; local → local; local → public (an `https` allowlisted host);
  public → public.
- `web.fetch`: `FetchError::LocalFromPublic` → `POLICY_DENIED`, message
  `redirect from a public host to a local endpoint refused`.
- `web.research`: `short_fetch_reason` gains the arm, text `redirect from a public host to a local endpoint refused`
  (so the source is reported `fetch-failed: redirect from a public host to a local endpoint refused`). `hit_allowed`
  keeps `check_hop(..).is_ok()`.

- [ ] **Step 1: Write the failing tests** in `fetch.rs`'s test module, with the existing `FakeGet`, `policy`,
  `redirect_to` and response helpers:

```rust
#[test]
fn check_hop_says_which_kind_of_hop_it_accepted() {
    let p = policy(&["example.org"], &["127.0.0.1:18711"]);
    assert_eq!(check_hop(&p, &Url::parse("https://example.org/a").unwrap()).ok(), Some(HopKind::Public));
    assert_eq!(check_hop(&p, &Url::parse("http://127.0.0.1:18711/a").unwrap()).ok(), Some(HopKind::Local));
}

#[test]
fn a_public_page_cannot_redirect_to_a_local_endpoint() {
    let p = policy(&["example.org"], &["127.0.0.1:18711"]);
    let t = FakeGet::new(vec![redirect_to("http://127.0.0.1:18711/admin?x=1")]);
    let e = drive(&t, &p, Url::parse("https://example.org/a").unwrap()).unwrap_err();
    assert!(matches!(e, FetchError::LocalFromPublic(ref target) if target == "127.0.0.1:18711"));
    assert_eq!(t.calls(), 1, "the local endpoint is never requested");
}

#[test]
fn a_local_endpoint_may_redirect_to_itself_and_to_a_public_host() {
    let p = policy(&["example.org"], &["127.0.0.1:18711"]);
    // local → local → public, three requests, final page served
    let t = FakeGet::new(vec![
        redirect_to("http://127.0.0.1:18711/b"),
        redirect_to("https://example.org/c"),
        /* a 200 text response, with the module's existing helper */
    ]);
    let page = drive(&t, &p, Url::parse("http://127.0.0.1:18711/a").unwrap()).unwrap();
    assert_eq!(t.calls(), 3);
    /* assert the final URL is https://example.org/c, using whatever field drive's Ok value carries */
}

#[test]
fn a_public_chain_that_reaches_local_only_at_the_third_hop_is_still_refused() {
    let p = policy(&["example.org"], &["127.0.0.1:18711"]);
    let t = FakeGet::new(vec![redirect_to("https://example.org/b"), redirect_to("http://127.0.0.1:18711/x")]);
    let e = drive(&t, &p, Url::parse("https://example.org/a").unwrap()).unwrap_err();
    assert!(matches!(e, FetchError::LocalFromPublic(_)));
    assert_eq!(t.calls(), 2);
}
```

  The two `/* … */` placeholders are for helper names only: fill them with the module's existing 200-response
  helper and the real field name; the assertions described are required.

  In `web-fetch/src/handler.rs`: `a_public_redirect_to_a_local_endpoint_is_policy_denied` (code `POLICY_DENIED`,
  message exactly as above, `t.calls() == 1`). In `web-research/src/research.rs`:
  `a_public_hit_redirecting_to_a_local_endpoint_is_unfetched_with_its_reason` (the hit is in `unfetched` with
  reason `fetch-failed: redirect from a public host to a local endpoint refused`, and is not in `sources`).

- [ ] **Step 2: Run to see them fail**

Run: `cargo test -p kastellan-worker-web-common --all-features fetch`
Expected: does not compile (`HopKind`, `LocalFromPublic` missing).

- [ ] **Step 3: Implement** as the Interfaces block says. Update `drive`'s and `check_hop`'s doc comments: each hop
  is judged on its own shape, and in addition a `Local` hop is accepted only as the first hop or after a `Local`
  hop.

- [ ] **Step 4: Run to see them pass**

Run: `cargo test -p kastellan-worker-web-common --all-features && cargo test -p kastellan-worker-web-fetch -p kastellan-worker-web-research && cargo build --workspace --all-targets && cargo clippy --workspace --all-targets -- -D warnings`
Expected: all pass; clippy clean. Then rebuild is already done by the workspace build; run
`KASTELLAN_PG_REQUIRE_E2E=1 KASTELLAN_SANDBOX_REQUIRE_E2E=1 cargo test -p kastellan-core --test web_fetch_e2e -- --nocapture`
and confirm the four `[E2E] sandboxed: web.fetch …` leg lines still print, 0 `[SKIP]`, 3 passed.

- [ ] **Step 5: Commit**

```bash
git add workers/web-common workers/web-fetch workers/web-research
git commit -m "fix(web-common): a public page cannot redirect the tool to a local endpoint"
```

### Task 8: say what changed

**Files:**
- Modify: `docs/threat-model.md` (the `web-fetch` self-enforced allowlist paragraph near line 182, and slice #1's carve-out sentence)
- Modify: the operator manual page that lists the web workers' environment keys (find it with `grep -rn KASTELLAN_WEB_SEARCH_ENDPOINT docs --include=*.html --include=*.md -l`, excluding `archive/`)
- Modify: `llm-router`-style env table if the web keys have one in `README.md`
- Modify: `docs/devel/handovers/HANDOVER.md`, `docs/devel/ROADMAP.md`

- [ ] **Step 1: Threat model.** State: `web.fetch` and `web.research` accept plain `http` only to an endpoint the
  operator declared in `KASTELLAN_WEB_LOCAL_ENDPOINTS` as a literal loopback `ip:port`; hostnames, `localhost`,
  non-loopback private addresses and undeclared ports stay refused; the planner cannot set the key; fetched text is
  screened by the guard like any page; every request is audited at the proxy. Name the residual risk: a declared
  local service is trusted as much as an allowlisted website, so the operator should declare only read-only
  services, and never a port that serves anything with authority (Postgres, the guard, localmail's admin).

- [ ] **Step 2: Operator manual.** The key, its form, one example (`["127.0.0.1:18711"]`), that the daemon must be
  restarted, and that a malformed value leaves `web.fetch` unregistered with the reason in the boot log.

- [ ] **Step 3: Handover and roadmap**, per the checklist at the bottom of HANDOVER.md: the PR, the spike verdicts
  in one line each, plan 2 as the next TODO, and the live DGX configuration step (allowlist Wikipedia, PubMed and
  Europe PMC; enable python-exec) as owed and needing the operator.

- [ ] **Step 4: Commit**

```bash
git add docs README.md
git commit -m "docs: declared local endpoints for the web workers; kbench spikes; handover"
```

---

## What this plan deliberately leaves out

- `https` to a private address, private ranges beyond loopback, and a database-backed allowlist kind for local
  endpoints (spec §6). The key's entry form, `ip:port`, extends to them without changing shape.
- Any search over the local server: the existing `KASTELLAN_WEB_SEARCH_ENDPOINT` already accepts a loopback `http`
  endpoint. Plan 3 builds the server.
- The live DGX configuration change. It is listed in Task 8 as owed and is done with the operator, not by this plan.
