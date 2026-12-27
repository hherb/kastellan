//! Assembly tests for what the daemon's environment adds to a tool beside its
//! `tool_allowlists` rows (issue 1124): a network entry no row produced, an
//! extra trust anchor that no spawn could use, a value that is not text, and
//! what the `registry.loaded` row says of all that.
//!
//! A file of its own because `tests.rs` is long past the line cap; the fakes
//! are its parent's.

use super::*;

/// A web-research-shaped tool: its search endpoint comes from the daemon's
/// environment (a live literal address), its one row is a `localhost` name,
/// which is dead when the tool is force-routed. No local endpoint is declared.
///
/// The planner must not be told that `localhost` is reachable. Before issue
/// 1124's item 5 it was: "another live entry" was passed in by the caller, who
/// counted declared local endpoints only.
#[test]
fn a_dead_only_row_beside_an_endpoint_from_the_environment_is_not_advertised() {
    let allowlist = |_t: &str| domain_rows(&["localhost"]);
    let ctx = forced_ctx(&allowlist);
    let m = FakeManifest {
        name: "researchy",
        outcome: FakeOutcome::RegisterWithNet(vec![
            "10.0.0.5:8888".to_string(), // the search endpoint, from the environment
            "localhost:443".to_string(), // the row
        ]),
        allowlist: Some(AllowlistDecl { tool: "researchy", kind: EntryKind::Domain }),
        advertise_doc: true,
    };
    let (reg, loaded, docs) = assemble_registry(&[&m], &ctx);

    assert!(reg.lookup("researchy").is_some(), "the endpoint keeps the tool alive");
    let line = docs[0].allowed().expect("declared => advertised");
    assert!(!line.contains("localhost"), "a dead row must not be advertised: {line}");
    assert_eq!(loaded[0].allowlist_len, 1, "withholding is advertisement-only");
}

// ---- issue 1124, item 4: an extra trust anchor no spawn of the tool could use ----

/// The daemon env key of the operator's extra trust anchors.
const EXTRA_CA_ENV: &str = "KASTELLAN_EGRESS_UPSTREAM_EXTRA_CA";
/// An anchor for whatever serves on `127.0.0.1` (a self-signed localmail).
const CA_ON_LOOPBACK_V4: &str = r#"{"127.0.0.1":"/etc/kastellan/localmail-ca.pem"}"#;

/// A context whose daemon env holds exactly these keys.
fn ctx_with_env<'a>(
    env: &'a dyn Fn(&str) -> Option<String>,
    allowlist: &'a dyn Fn(&str) -> Vec<kastellan_db::tool_allowlists::AllowlistRow>,
) -> ResolveCtx<'a> {
    ResolveCtx { get_env: env, ..test_ctx(allowlist) }
}

/// A web-fetch-shaped tool: one public host from a row, and the local
/// endpoints of `local` (the env JSON) declared beside it.
fn fetchy(local: &'static str) -> FakeManifest {
    FakeManifest {
        name: "fetchy",
        outcome: FakeOutcome::RegisterWithLocalEndpoints { local, content: &["example.org:443"] },
        allowlist: Some(AllowlistDecl { tool: "fetchy", kind: EntryKind::Domain }),
        advertise_doc: true,
    }
}

/// The case the issue names: a local endpoint on the address an extra anchor
/// is keyed on, in a tool that also reaches a public host. The spawn's own
/// rule refuses that mix every time (an anchor is trusted for every host its
/// sidecar can reach), so the tool must not be registered, advertised or
/// recorded as loaded: the planner would otherwise be shown a tool whose every
/// call fails.
#[test]
fn a_tool_whose_every_spawn_the_extra_ca_rule_refuses_is_not_registered() {
    let allowlist = |_t: &str| domain_rows(&["example.org"]);
    let env = |k: &str| match k {
        "KASTELLAN_EGRESS_FORCE_ROUTING" => Some("1".to_string()),
        EXTRA_CA_ENV => Some(CA_ON_LOOPBACK_V4.to_string()),
        _ => None,
    };
    let m = fetchy(ONE_LOCAL);
    let (reg, loaded, docs) = assemble_registry(&[&m], &ctx_with_env(&env, &allowlist));

    assert!(reg.lookup("fetchy").is_none(), "every spawn would be refused");
    assert!(loaded.is_empty(), "no record for a tool that is not registered");
    assert!(docs.is_empty(), "and the planner is not told of it");
}

/// The remedy the refusal gives: the same tool with its local endpoint on the
/// other loopback address registers, because the anchor's origin is then not
/// among its hosts at all.
#[test]
fn the_same_tool_with_its_local_endpoint_on_another_address_registers() {
    let allowlist = |_t: &str| domain_rows(&["example.org"]);
    let env = |k: &str| match k {
        "KASTELLAN_EGRESS_FORCE_ROUTING" => Some("1".to_string()),
        EXTRA_CA_ENV => Some(CA_ON_LOOPBACK_V4.to_string()),
        _ => None,
    };
    let m = fetchy(r#"["[::1]:18711"]"#);
    let (reg, loaded, _docs) = assemble_registry(&[&m], &ctx_with_env(&env, &allowlist));

    assert!(reg.lookup("fetchy").is_some());
    assert_eq!(loaded.len(), 1);
}

/// Without force-routing no sidecar exists, so no anchor is selected and no
/// spawn is refused for it: the registry must not refuse what would run.
#[test]
fn an_extra_ca_refuses_nothing_when_the_tool_is_not_force_routed() {
    let allowlist = |_t: &str| domain_rows(&["example.org"]);
    let env = |k: &str| (k == EXTRA_CA_ENV).then(|| CA_ON_LOOPBACK_V4.to_string());
    let m = fetchy(ONE_LOCAL);
    let (reg, _loaded, _docs) = assemble_registry(&[&m], &ctx_with_env(&env, &allowlist));

    assert!(reg.lookup("fetchy").is_some());
}

/// A tool whose only host is the anchor's origin is the shape the rule allows
/// (it is how the mail worker reaches a self-signed localmail), so it
/// registers.
#[test]
fn a_tool_that_reaches_only_the_extra_cas_origin_registers() {
    let allowlist = |_t: &str| Vec::new();
    let env = |k: &str| match k {
        "KASTELLAN_EGRESS_FORCE_ROUTING" => Some("1".to_string()),
        EXTRA_CA_ENV => Some(CA_ON_LOOPBACK_V4.to_string()),
        _ => None,
    };
    let m = FakeManifest {
        name: "maily",
        outcome: FakeOutcome::RegisterWithNet(vec!["127.0.0.1:8443".to_string()]),
        allowlist: None,
        advertise_doc: true,
    };
    let (reg, _loaded, _docs) = assemble_registry(&[&m], &ctx_with_env(&env, &allowlist));

    assert!(reg.lookup("maily").is_some());
}

/// The two real tools the issue names, through `assemble_registry`: one public
/// host from a row, one local endpoint declared on `local`'s address, an extra
/// anchor for `127.0.0.1`, force-routing on. Returns whether the tool
/// registered.
fn real_web_tool_registers(manifest: &dyn WorkerManifest, local: &'static str) -> bool {
    let exe_dir = PathBuf::from("/install/bin");
    let allowlist = |_t: &str| domain_rows(&["en.wikipedia.org"]);
    let get_env = move |k: &str| match k {
        "KASTELLAN_EGRESS_FORCE_ROUTING" => Some("1".to_string()),
        EXTRA_CA_ENV => Some(CA_ON_LOOPBACK_V4.to_string()),
        LOCAL_ENDPOINTS_ENV => Some(local.to_string()),
        // web-research registers only with a search endpoint (issue 1128).
        "KASTELLAN_WEB_RESEARCH_ENDPOINT" => Some("https://en.wikipedia.org/search".to_string()),
        _ => None,
    };
    let ctx = ResolveCtx {
        get_env: &get_env,
        exists: &|_p: &Path| true,
        exe_dir: Some(exe_dir.as_path()),
        ..test_ctx(&allowlist)
    };
    let (reg, _loaded, _docs) = assemble_registry(&[manifest], &ctx);
    reg.lookup(manifest.name()).is_some()
}

#[test]
fn web_fetch_and_web_research_are_refused_on_the_anchors_address_and_register_off_it() {
    let tools: [&dyn WorkerManifest; 2] = [
        &crate::workers::web_fetch::WebFetchManifest,
        &crate::workers::web_research::WebResearchManifest,
    ];
    for tool in tools {
        assert!(
            !real_web_tool_registers(tool, ONE_LOCAL),
            "{}: a local endpoint on 127.0.0.1 beside an anchor for 127.0.0.1",
            tool.name()
        );
        assert!(
            real_web_tool_registers(tool, r#"["[::1]:18711"]"#),
            "{}: the same endpoint on [::1]",
            tool.name()
        );
    }
}

// ---- issue 1124, item 6: a value in the daemon's environment that is not text ----

/// A tool that reads one setting while it resolves, as every real manifest
/// does, and registers whatever it read.
struct ReadsKey {
    name: &'static str,
    key: &'static str,
}

impl WorkerManifest for ReadsKey {
    fn name(&self) -> &'static str {
        self.name
    }
    fn tool_doc(&self) -> Option<crate::worker_manifest::ToolDoc> {
        Some(crate::worker_manifest::ToolDoc {
            name: self.name,
            method: "fake.run",
            summary: "A fake tool.",
            params: &[],
        })
    }
    fn resolve(&self, ctx: &ResolveCtx<'_>) -> Resolution {
        // A value that is not text reaches a manifest as "unset": that is the
        // fault. This tool then registers with its default.
        let _unset = (ctx.get_env)(self.key);
        Resolution::Register(crate::workers::shell_exec::shell_exec_entry(
            PathBuf::from(format!("/fake/{}", self.name)),
            &[],
        ))
    }
}

/// Two tools, each reading its own setting; the value of one is not text.
/// That tool decided what it is from a setting it could not read, so it is
/// not registered. The other is untouched: the refusal is per tool, by the
/// keys that tool's registration read.
#[test]
fn a_tool_that_read_a_value_that_is_not_text_is_not_registered() {
    let allowlist = |_t: &str| Vec::new();
    let ctx = test_ctx(&allowlist); // every key reads as unset, as a non-text value does
    let reads_bad = ReadsKey { name: "reads-bad", key: "KASTELLAN_FAKE_BAD" };
    let reads_good = ReadsKey { name: "reads-good", key: "KASTELLAN_FAKE_GOOD" };
    let not_text = |k: &str| k == "KASTELLAN_FAKE_BAD";

    let (reg, loaded, docs) =
        assemble_registry_checking_env(&[&reads_bad, &reads_good], &ctx, &not_text);

    assert!(reg.lookup("reads-bad").is_none(), "decided from a value it could not read");
    assert!(reg.lookup("reads-good").is_some(), "another tool's key is not this tool's fault");
    let names: Vec<&str> = loaded.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, ["reads-good"], "the row records what registered");
    assert_eq!(docs.len(), 1, "and the planner is shown only that");
}

/// The screens read the environment too. `KASTELLAN_EGRESS_FORCE_ROUTING`
/// with a value that is not text reads as "off", and the dead-entry screen
/// would then pass a tool it should refuse; so a tool is refused for a key
/// the screens read exactly as for one its manifest read.
#[test]
fn a_value_that_is_not_text_under_a_key_the_screens_read_refuses_the_tool() {
    let allowlist = |_t: &str| Vec::new();
    let ctx = test_ctx(&allowlist);
    let m = FakeManifest {
        name: "plain",
        outcome: FakeOutcome::Register,
        allowlist: None,
        advertise_doc: true,
    };
    let not_text = |k: &str| k == "KASTELLAN_EGRESS_FORCE_ROUTING";

    let (reg, loaded, _docs) = assemble_registry_checking_env(&[&m], &ctx, &not_text);

    assert!(reg.lookup("plain").is_none());
    assert!(loaded.is_empty());
}

/// A key nobody read refuses nobody, and `assemble_registry` (no check) is
/// the same function with a check that never fires.
#[test]
fn a_value_that_is_not_text_under_a_key_no_tool_read_refuses_nothing() {
    let allowlist = |_t: &str| Vec::new();
    let ctx = test_ctx(&allowlist);
    let m = ReadsKey { name: "reads-good", key: "KASTELLAN_FAKE_GOOD" };
    let not_text = |k: &str| k == "KASTELLAN_SOMETHING_ELSE";

    let (reg, _loaded, _docs) = assemble_registry_checking_env(&[&m], &ctx, &not_text);
    assert!(reg.lookup("reads-good").is_some());

    let (reg, _loaded, _docs) = assemble_registry(&[&m], &ctx);
    assert!(reg.lookup("reads-good").is_some());
}

/// Reading a key is what makes a tool answerable for its value, so WHEN the
/// extra-CA screen reads its key is behaviour: only for a tool with a net
/// allowlist, and only when force-routing is on. Read any earlier, a value
/// that is not text would cost the operator every tool, `shell-exec` too.
#[test]
fn the_extra_ca_key_is_read_only_for_a_tool_it_could_concern() {
    let allowlist = |_t: &str| Vec::new();
    let forced = |k: &str| (k == "KASTELLAN_EGRESS_FORCE_ROUTING").then(|| "1".to_string());
    let not_forced = |_k: &str| None;
    let not_text = |k: &str| k == EXTRA_CA_ENV;
    let dials = || FakeOutcome::RegisterWithNet(vec!["example.org:443".to_string()]);
    type Env<'a> = &'a dyn Fn(&str) -> Option<String>;
    let cases: [(&str, FakeOutcome, Env, bool); 3] = [
        ("force-routed, dials a host", dials(), &forced, false),
        ("force-routing on, dials nothing", FakeOutcome::Register, &forced, true),
        ("dials a host, force-routing off", dials(), &not_forced, true),
    ];
    for (what, outcome, env, registers) in cases {
        let m = FakeManifest { name: "t", outcome, allowlist: None, advertise_doc: true };
        let ctx = ctx_with_env(env, &allowlist);
        let (reg, _loaded, _docs) = assemble_registry_checking_env(&[&m], &ctx, &not_text);
        assert_eq!(reg.lookup("t").is_some(), registers, "{what}");
    }
}

/// Everything `f` logs, as text. Scoped to this thread, so tests running
/// beside it are not caught in it.
///
/// ⚠️ **The second subscriber is load-bearing.** `tracing` decides once per
/// callsite, for the whole process, whether anyone wants its events, and keeps
/// the answer. While exactly one subscriber is registered it takes a shortcut
/// (`tracing-core`, `callsite.rs`, `Rebuilder::JustOne`): it asks the
/// subscriber of the thread that reaches the callsite first. When that thread
/// is another test's, which has none, the answer kept is "never", and the line
/// is lost for this thread too: the log came back empty, now and then. With
/// two registered, every subscriber is asked. So `_second` does nothing except
/// exist for as long as the scoped one does.
pub(super) fn logged(f: impl FnOnce()) -> String {
    #[derive(Clone, Default)]
    struct Sink(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);
    impl std::io::Write for Sink {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().expect("sink mutex").extend_from_slice(bytes);
            Ok(bytes.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let sink = Sink::default();
    let writer = sink.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_writer(move || writer.clone())
        .with_ansi(false)
        .finish();
    let _second = tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default());
    tracing::subscriber::with_default(subscriber, f);
    let bytes = sink.0.lock().expect("sink mutex").clone();
    String::from_utf8(bytes).expect("the log is text")
}

/// [`logged`] hears a line even when a thread without its subscriber reached
/// the line's callsite first, which is what every other registry test running
/// beside it is. Run alone this failed every time before the fix; in a full
/// run it failed now and then, as the two tests below did (seen once, in the
/// sweep of issue 1126: an empty log).
#[test]
fn logged_hears_a_line_another_thread_reached_first() {
    fn say() {
        tracing::error!("said for the test of `logged`");
    }
    let log = logged(|| {
        std::thread::spawn(say).join().expect("the other thread");
        say();
    });

    assert!(log.contains("said for the test of `logged`"), "the log: {log:?}");
}

/// A refusal is worth what the operator reads of it. The words are tested
/// beside the functions that write them; this is that the assembly hands those
/// functions the tool's own endpoints and logs their answer.
#[test]
fn the_extra_ca_refusal_reaches_the_log_with_the_endpoint_at_fault() {
    let allowlist = |_t: &str| domain_rows(&["example.org"]);
    let env = |k: &str| match k {
        "KASTELLAN_EGRESS_FORCE_ROUTING" => Some("1".to_string()),
        EXTRA_CA_ENV => Some(CA_ON_LOOPBACK_V4.to_string()),
        _ => None,
    };
    let log = logged(|| {
        assemble_registry(&[&fetchy(ONE_LOCAL)], &ctx_with_env(&env, &allowlist));
    });

    for needle in ["ERROR", "worker misconfigured; skipping", "fetchy", LOCAL_ENDPOINTS_ENV, "[::1]:<port>"] {
        assert!(log.contains(needle), "{needle:?} missing from: {log}");
    }
}

/// The value that is not text is what the operator must hear about, whatever
/// the manifest answered: "disabled" may be the wrong reading of that very key.
#[test]
fn a_tool_that_answers_disabled_after_reading_a_value_that_is_not_text_is_an_error() {
    let allowlist = |_t: &str| Vec::new();
    let ctx = test_ctx(&allowlist);
    let not_text = |k: &str| k == "KASTELLAN_FAKE_SWITCH";
    let m = SwitchedOff { key: "KASTELLAN_FAKE_SWITCH" };
    let log = logged(|| {
        assemble_registry_checking_env(&[&m], &ctx, &not_text);
    });

    assert!(log.contains("ERROR") && log.contains("KASTELLAN_FAKE_SWITCH"), "{log}");
    assert!(!log.contains("worker disabled"), "that answer came from the wrong reading: {log}");
}

/// A tool that is off unless its key is set.
struct SwitchedOff {
    key: &'static str,
}
impl WorkerManifest for SwitchedOff {
    fn name(&self) -> &'static str {
        "switched-off"
    }
    fn tool_doc(&self) -> Option<crate::worker_manifest::ToolDoc> {
        None
    }
    fn resolve(&self, ctx: &ResolveCtx<'_>) -> Resolution {
        assert_eq!((ctx.get_env)(self.key), None, "a value that is not text reads as unset");
        Resolution::Disabled { detail: "its switch is not set".into() }
    }
}

// ---- issue 1124, item 7: what the `registry.loaded` row says a tool may dial ----

/// A row and a declared local endpoint: the record names every entry the
/// sandbox enforces, in the order it enforces them, and says which of them are
/// local endpoints (reached over plain http). Before, the row gave the hash of
/// the `tool_allowlists` rows and nothing of what the environment added.
#[test]
fn the_loaded_record_names_the_enforced_entries_and_the_local_endpoints() {
    let allowlist = |_t: &str| domain_rows(&["example.org"]);
    let ctx = test_ctx(&allowlist);
    let (_reg, loaded, _docs) = assemble_registry(&[&fetchy(ONE_LOCAL)], &ctx);

    let net = loaded[0].net.as_ref().expect("an allowlist tool records its net");
    let enforced = vec!["example.org:443".to_string(), "127.0.0.1:18711".to_string()];
    assert_eq!(net.entries.as_ref(), Some(&enforced));
    assert_eq!(net.local_endpoints, ["127.0.0.1:18711"]);
    assert_eq!(net.len, 2);
    assert_eq!(net.sha256, sha256_argv0_list(&enforced), "the hash is of the enforced list");

    // And the row itself carries it, where an auditor reads it.
    let payload = build_registry_loaded_payload(&loaded);
    assert_eq!(
        payload["tools"][0]["net"],
        serde_json::json!({
            "len": 2,
            "sha256": sha256_argv0_list(&enforced),
            "entries": ["example.org:443", "127.0.0.1:18711"],
            "local_endpoints": ["127.0.0.1:18711"],
        })
    );
    assert!(payload.get("net_lists_dropped").is_none(), "nothing was dropped: {payload}");
}

/// An endpoint that comes from the environment and is no local endpoint (a
/// search endpoint) is among the entries too: the record is of what is
/// enforced, whoever granted it.
#[test]
fn the_loaded_record_names_an_entry_the_environment_added() {
    let allowlist = |_t: &str| domain_rows(&["example.org"]);
    let ctx = test_ctx(&allowlist);
    let m = FakeManifest {
        name: "researchy",
        outcome: FakeOutcome::RegisterWithNet(vec![
            "10.0.0.5:8888".to_string(),
            "example.org:443".to_string(),
        ]),
        allowlist: Some(AllowlistDecl { tool: "researchy", kind: EntryKind::Domain }),
        advertise_doc: true,
    };
    let (_reg, loaded, _docs) = assemble_registry(&[&m], &ctx);

    let net = loaded[0].net.as_ref().expect("an allowlist tool records its net");
    assert_eq!(
        net.entries.as_deref(),
        Some(&["10.0.0.5:8888".to_string(), "example.org:443".to_string()][..])
    );
    assert!(net.local_endpoints.is_empty());
    assert_eq!(loaded[0].allowlist_len, 1, "the rows are counted as before");
}

/// A tool that dials nothing itself records what it recorded before, key for
/// key: the row of a host that declares nothing does not change.
#[test]
fn a_tool_without_network_entries_records_the_four_keys_it_always_did() {
    let allowlist = |_t: &str| argv0_rows(&["ls"]);
    let ctx = test_ctx(&allowlist);
    let m = FakeManifest {
        name: "plain",
        outcome: FakeOutcome::Register,
        allowlist: None,
        advertise_doc: true,
    };
    let (_reg, loaded, _docs) = assemble_registry(&[&m], &ctx);
    assert!(loaded[0].net.is_none());

    let payload = build_registry_loaded_payload(&loaded);
    let keys: Vec<&str> =
        payload["tools"][0].as_object().expect("an object").keys().map(String::as_str).collect();
    assert_eq!(keys, ["allowlist_len", "allowlist_sha256", "binary", "name"]);
    // An empty allowlist (a tool that reaches the world through a broker only)
    // is the same: no entry, nothing to say.
    let broker_only = FakeManifest {
        name: "brokered",
        outcome: FakeOutcome::RegisterWithNet(Vec::new()),
        allowlist: None,
        advertise_doc: true,
    };
    let (_reg, loaded, _docs) = assemble_registry(&[&broker_only], &ctx);
    assert!(loaded[0].net.is_none());
}
