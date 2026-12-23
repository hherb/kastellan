use super::*;
use kastellan_worker_web_common::http::RawResponse;
use kastellan_worker_web_common::search_provider::DirectSearchProvider;
use kastellan_worker_web_common::testing::{al, json_resp, policy, stub_broker, FakeGet};

/// Build a handler with a direct search provider over `search_responses` and a
/// fetch transport over `page_responses`. Search and fetch no longer share one
/// transport, so callers split their responses across the two.
fn handler_parts(
    search_responses: Vec<RawResponse>,
    page_responses: Vec<RawResponse>,
) -> WebResearchHandler<FakeGet> {
    WebResearchHandler::with_parts(
        Box::new(DirectSearchProvider::new(
            Url::parse("https://searx.example.org/search").unwrap(),
            al(&["searx.example.org", "docs.example.org"]),
            FakeGet::new(search_responses),
        )),
        SearchOrigin::Public,
        policy(&["searx.example.org", "docs.example.org"], &[]),
        FakeGet::new(page_responses),
    )
}

/// Legacy single-list helper: `responses[0]` is the SEARCH response, the rest
/// are page fetches (an empty list — for query-validation tests that never
/// search — yields empty queues for both).
fn handler(mut responses: Vec<RawResponse>) -> WebResearchHandler<FakeGet> {
    let pages = if responses.is_empty() { Vec::new() } else { responses.split_off(1) };
    handler_parts(responses, pages)
}

fn search_json(title: &str, url: &str) -> String {
    format!(r#"{{"results":[{{"title":"{title}","url":"{url}","content":"c","engine":"e"}}]}}"#)
}

#[test]
fn unknown_method_is_method_not_found() {
    let mut h = handler(vec![]);
    let err = h.call("nope", json!({})).unwrap_err();
    assert_eq!(err.code, codes::METHOD_NOT_FOUND);
}

#[test]
fn missing_query_is_invalid_params() {
    let mut h = handler(vec![]);
    let err = h.call("web.research", json!({})).unwrap_err();
    assert_eq!(err.code, codes::INVALID_PARAMS);
}

#[test]
fn empty_query_is_invalid_params() {
    let mut h = handler(vec![]);
    let err = h.call("web.research", json!({"query": "  "})).unwrap_err();
    assert_eq!(err.code, codes::INVALID_PARAMS);
}

#[test]
fn happy_path_returns_sources_and_passages() {
    let page = "bwrap creates user namespaces for sandboxing workers.";
    let mut h = handler(vec![
        json_resp(&search_json("Doc", "https://docs.example.org/bwrap")),
        RawResponse { status: 200, location: None, content_type: "text/plain".into(),
            body: page.as_bytes().to_vec() },
    ]);
    let out = h.call("web.research", json!({"query": "bwrap user namespaces"})).unwrap();
    assert_eq!(out["query"], "bwrap user namespaces");
    assert_eq!(out["sources_fetched"], 1);
    assert_eq!(out["sources"][0]["url"], "https://docs.example.org/bwrap");
    assert_eq!(out["sources"][0]["fetched"], true);
    assert!(out["passage_count"].as_u64().unwrap() >= 1);
    assert!(out["sources"][0]["passages"][0]["text"].as_str().unwrap().contains("bwrap"));
}

#[test]
fn search_failure_maps_to_operation_failed() {
    let mut h = handler(vec![RawResponse { status: 500, location: None,
        content_type: "text/plain".into(), body: Vec::new() }]);
    let err = h.call("web.research", json!({"query": "q term"})).unwrap_err();
    assert_eq!(err.code, codes::OPERATION_FAILED);
}

#[test]
fn off_allowlist_hit_shows_in_unfetched() {
    let mut h = handler(vec![
        json_resp(&search_json("Evil", "https://evil.test/x")),
    ]);
    let out = h.call("web.research", json!({"query": "q term"})).unwrap();
    assert_eq!(out["sources_fetched"], 0);
    assert_eq!(out["unfetched"][0]["reason"], "off-allowlist");
}

fn handler_with_embedder(
    mut responses: Vec<RawResponse>,
    embedder: Option<Box<dyn crate::embed::Embedder>>,
) -> WebResearchHandler<FakeGet> {
    let pages = if responses.is_empty() { Vec::new() } else { responses.split_off(1) };
    let mut h = handler_parts(responses, pages);
    h.embedder = embedder;
    h
}

#[test]
fn lexical_result_reports_ranking_lexical() {
    let page = "bwrap creates user namespaces.";
    let mut h = handler(vec![
        json_resp(&search_json("Doc", "https://docs.example.org/bwrap")),
        RawResponse { status: 200, location: None, content_type: "text/plain".into(),
            body: page.as_bytes().to_vec() },
    ]);
    let out = h.call("web.research", json!({"query": "bwrap user namespaces"})).unwrap();
    assert_eq!(out["ranking"], "lexical");
    assert!(out.get("embed_note").is_none() || out["embed_note"].is_null());
}

#[test]
fn hybrid_result_reports_ranking_hybrid() {
    use crate::embed::FakeEmbedder;
    let page = "bwrap creates user namespaces.";
    let emb = FakeEmbedder::new(&[
        ("bwrap user namespaces", vec![1.0_f32, 0.0]),
        ("bwrap creates user namespaces.", vec![1.0_f32, 0.0]),
    ]);
    let mut h = handler_with_embedder(
        vec![
            json_resp(&search_json("Doc", "https://docs.example.org/bwrap")),
            RawResponse { status: 200, location: None, content_type: "text/plain".into(),
                body: page.as_bytes().to_vec() },
        ],
        Some(Box::new(emb)),
    );
    let out = h.call("web.research", json!({"query": "bwrap user namespaces"})).unwrap();
    assert_eq!(out["ranking"], "hybrid");
}

#[test]
fn degraded_result_carries_embed_note() {
    use crate::embed::FakeEmbedder;
    let page = "bwrap creates user namespaces.";
    let mut h = handler_with_embedder(
        vec![
            json_resp(&search_json("Doc", "https://docs.example.org/bwrap")),
            RawResponse { status: 200, location: None, content_type: "text/plain".into(),
                body: page.as_bytes().to_vec() },
        ],
        Some(Box::new(FakeEmbedder::failing())),
    );
    let out = h.call("web.research", json!({"query": "bwrap user namespaces"})).unwrap();
    assert_eq!(out["ranking"], "lexical");
    assert!(out["embed_note"].as_str().unwrap().contains("embed"));
}

#[test]
fn brokered_search_feeds_research_pipeline() {
    // With a brokered provider the worker searches via the broker UDS (zero
    // search egress) then fetches the returned content page over the normal
    // fetch transport — the whole pipeline runs unchanged behind the seam.
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("search.sock");
    let broker = stub_broker(
        sock.clone(),
        r#"{"jsonrpc":"2.0","id":1,"result":{"results":[{"title":"Doc","url":"https://docs.example.org/bwrap","snippet":"c","engine":"e"}]}}"#.to_string(),
    );
    let page = "bwrap creates user namespaces for sandboxing workers.";
    let mut h = WebResearchHandler::with_parts(
        Box::new(BrokeredSearchProvider::new(sock)),
        BROKERED_SEARCH_ORIGIN,
        policy(&["searx.example.org", "docs.example.org"], &[]),
        FakeGet::new(vec![RawResponse {
            status: 200,
            location: None,
            content_type: "text/plain".into(),
            body: page.as_bytes().to_vec(),
        }]),
    );
    let out = h.call("web.research", json!({"query": "bwrap user namespaces"})).unwrap();
    assert_eq!(out["sources_fetched"], 1);
    assert_eq!(out["sources"][0]["url"], "https://docs.example.org/bwrap");
    broker.join().unwrap();
}

#[test]
fn a_brokered_search_is_public() {
    // The broker's endpoint is out of the worker's sight, so a hit of its
    // that names a declared local endpoint is listed and not fetched.
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("search.sock");
    let broker = stub_broker(
        sock.clone(),
        r#"{"jsonrpc":"2.0","id":1,"result":{"results":[{"title":"KB","url":"http://[::1]:18712/a","snippet":"c","engine":"e"}]}}"#.to_string(),
    );
    let pages = FakeGet::new(vec![]);
    let mut h = WebResearchHandler::with_parts(
        Box::new(BrokeredSearchProvider::new(sock)),
        BROKERED_SEARCH_ORIGIN,
        policy(&[], &["[::1]:18712"]),
        pages,
    );
    let out = h.call("web.research", json!({"query": "bwrap user namespaces"})).unwrap();
    assert_eq!(out["sources_fetched"], 0);
    assert_eq!(out["unfetched"][0]["url"], "http://[::1]:18712/a");
    assert_eq!(
        out["unfetched"][0]["reason"],
        "refused: local endpoint [::1]:18712 named by a search that is not a declared local endpoint"
    );
    assert_eq!(h.transport.calls(), 0);
    broker.join().unwrap();
}

#[test]
fn a_declared_local_search_endpoint_needs_no_allowlist_row() {
    // The operator named this exact address and port as a service the agent may
    // read. Asking for a `tool_allowlists` row as well would leave the tool
    // registered, advertised and refusing every call until one exists.
    let p = policy(&[], &["[::1]:18712"]);
    let found = direct_search("http://[::1]:18712/search", "[]", &p).expect("declared endpoint");
    assert_eq!(found.url.as_str(), "http://[::1]:18712/search");
    assert_eq!(found.origin, SearchOrigin::Local);
    // The provider checks the endpoint's host against its own list at every
    // search; that list holds this one host and nothing else.
    assert!(found.allowlist.is_allowed("[::1]"));
    assert!(!found.allowlist.is_allowed("docs.example.org"));
}

#[test]
fn an_undeclared_loopback_search_endpoint_still_needs_its_row() {
    let nothing_declared = policy(&[], &[]);
    let err = direct_search("http://[::1]:18712/search", "[]", &nothing_declared)
        .err()
        .expect("no row and no declaration");
    assert!(err.to_string().contains("[::1]"), "{err}");

    // With its row it is accepted as before, and it is not a local search: a
    // loopback SearXNG the operator did not declare searches the public web.
    let with_row = policy(&["[::1]"], &[]);
    let found = direct_search("http://[::1]:18712/search", r#"["[::1]"]"#, &with_row).expect("row");
    assert_eq!(found.origin, SearchOrigin::Public);
    assert!(found.allowlist.is_allowed("[::1]"));
}

#[test]
fn a_public_search_endpoint_is_judged_as_before() {
    let p = policy(&["searx.example.org"], &["[::1]:18712"]);
    let found = direct_search("https://searx.example.org/search", r#"["searx.example.org"]"#, &p)
        .expect("allowlisted host");
    assert_eq!(found.origin, SearchOrigin::Public);
    assert!(found.allowlist.is_allowed("searx.example.org"));

    let err = direct_search("https://other.example.org/search", r#"["searx.example.org"]"#, &p)
        .err()
        .expect("host off the allowlist");
    assert!(err.to_string().contains("other.example.org"), "{err}");
    // Plain http to a routable host stays refused, declared endpoints or not.
    assert!(direct_search("http://searx.example.org/search", r#"["searx.example.org"]"#, &p).is_err());
}
