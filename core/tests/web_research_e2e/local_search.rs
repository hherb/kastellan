//! `a_local_search_and_its_pages_round_trip_without_a_row`: the hermetic half of
//! `web_research_e2e` that needs a loopback origin. See the parent file's module
//! doc for what it proves; the origin and spawn helpers are `web_local/mod.rs`.

use std::net::{SocketAddr, TcpListener};

use kastellan_core::secrets::Vault;
use kastellan_core::tool_host::dispatch;
use kastellan_core::workers::web_research::web_research_entry;
use kastellan_tests_common::egress_proxy_bin_or_skip;
use kastellan_tests_common::sandbox::SANDBOX_KNOB;

use super::web_local::{
    assert_allowed_connect_audited, serve_or_skip, spawn_in, tear_down, Egress, Origin, Reply,
    BOTH_EGRESS,
};
use super::{dispatch_runtime, probe_and_pool, ready_or_skip};

/// Text only the local page carries; the research result must hand it back.
const LOCAL_MARKER: &str = "kastellan-local-research-marker-4c1e";

/// One loopback origin on `[::1]` that is both halves of a local web: `/search`
/// answers in SearXNG's JSON form with two hits — a page on this same origin,
/// and `undeclared`, a local port nobody declared — and every other path is the
/// page. `None` (after a `[SKIP]`) on a host without IPv6 loopback.
fn serve_search_and_page(undeclared: SocketAddr) -> Option<Origin> {
    serve_or_skip("[::1]:0", move |own, target| {
        if target.starts_with("/search") {
            return Reply::json(
                serde_json::json!({"results": [
                    {
                        "url": format!("http://{own}/harbour.html"),
                        "title": "Harbour ledger",
                        "content": "The harbour ledger for the quarter.",
                        "engine": "local",
                    },
                    {
                        "url": format!("http://{undeclared}/x"),
                        "title": "Somewhere else",
                        "content": "A harbour ledger on a port nobody declared.",
                        "engine": "local",
                    },
                ]})
                .to_string(),
            );
        }
        Reply::html(format!(
            "<!DOCTYPE html><html><head><title>Harbour ledger</title></head><body>\
             <article><h1>Harbour ledger</h1><p>The harbour ledger for the quarter is \
             kept by a loopback origin and carries {LOCAL_MARKER} so the test can \
             find it among the passages.</p></article></body></html>"
        ))
    })
}

#[test]
fn a_local_search_and_its_pages_round_trip_without_a_row() {
    let Some(proxy) = egress_proxy_bin_or_skip() else {
        return;
    };
    // The endpoint is filled in per leg; the content allowlist stays empty —
    // that is the claim under test.
    let Some(env) = ready_or_skip("", &[]) else {
        return;
    };
    dispatch_runtime().block_on(async {
        let pool = probe_and_pool(&env.cluster.conn_spec).await;

        for egress in BOTH_EGRESS {
            // Never served: any connection sits in the backlog, where the
            // non-blocking `accept` below finds it.
            let forbidden = TcpListener::bind("127.0.0.1:0").expect("bind undeclared port");
            forbidden.set_nonblocking(true).expect("non-blocking listener");
            let undeclared = forbidden.local_addr().expect("undeclared address");
            let Some(origin) = serve_search_and_page(undeclared) else {
                return;
            };
            let leg = format!("{egress:?} to {}", origin.addr);

            let entry = web_research_entry(
                env.worker_path.clone(),
                &origin.url("/search"),
                &env.allowlist,
                &origin.declared(),
            );
            let (mut sworker, scratch_root) =
                spawn_in(egress, "web-research", &entry, &proxy, &pool);

            let result = dispatch(
                &pool,
                &Vault::new(),
                None, // guard tier: not exercised by this suite
                &mut sworker,
                "web-research",
                "web.research",
                serde_json::json!({"query": "harbour ledger quarter"}),
            )
            .await
            .unwrap_or_else(|e| panic!("{leg}: research over a local search failed: {e}"));

            // The page on the declared origin became a source, marker and all.
            let page_url = origin.url("/harbour.html");
            let sources = result["sources"].as_array().expect("sources array");
            assert_eq!(sources.len(), 1, "{leg}: expected exactly one source: {result}");
            assert_eq!(sources[0]["url"], page_url.as_str(), "{leg}: {result}");
            let passages = sources[0]["passages"].as_array().expect("passages array");
            assert!(
                passages
                    .iter()
                    .any(|p| p["text"].as_str().unwrap_or("").contains(LOCAL_MARKER)),
                "{leg}: the page's marker is in no passage: {result}"
            );

            // The hit on the undeclared port is reported, not followed.
            let unfetched = result["unfetched"].as_array().expect("unfetched array");
            assert_eq!(unfetched.len(), 1, "{leg}: expected one unfetched hit: {result}");
            assert_eq!(
                unfetched[0]["url"],
                format!("http://{undeclared}/x").as_str(),
                "{leg}: {result}"
            );
            assert_eq!(unfetched[0]["reason"], "off-allowlist", "{leg}: {result}");
            match forbidden.accept() {
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {}
                other => panic!("{leg}: the undeclared port was connected to: {other:?}"),
            }

            // One search, one page, in that order, and nothing else.
            let heads = origin.heads();
            assert_eq!(heads.len(), 2, "{leg}: expected a search and a page: {heads:?}");
            assert!(
                heads[0].starts_with("GET /search?"),
                "{leg}: the first request is not the search: {:?}",
                heads[0]
            );
            assert!(
                heads[1].starts_with("GET /harbour.html HTTP/1.1\r\n"),
                "{leg}: the second request is not the page: {:?}",
                heads[1]
            );

            if egress == Egress::ForceRouted {
                assert_allowed_connect_audited(&pool, "web-research", origin.addr).await;
            }
            tear_down(sworker, scratch_root);
            SANDBOX_KNOB.announce_demanded(&format!(
                "web.research searched and read one declared local endpoint, no allowlist row \
                 ({leg})"
            ));
        }

        pool.close().await;
    });
}
