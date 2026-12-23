use super::*;
use kastellan_worker_web_common::fetch::SearchOrigin;
use kastellan_worker_web_common::http::RawResponse;
use kastellan_worker_web_common::search_provider::DirectSearchProvider;
use kastellan_worker_web_common::testing::{al, json_resp, ok_resp, policy, redirect_to, FakeGet, KeyedFakeGet};
use crate::embed::FakeEmbedder;

fn endpoint() -> Url {
    Url::parse("https://searx.example.org/search").unwrap()
}

/// A direct search provider over the standard test endpoint/allowlist, fed
/// only the SEARCH response(s). Page fetches now stay on the separate fetch
/// transport passed to `research` (search and fetch no longer share one
/// transport, so each test splits its responses across the two).
fn direct(search_responses: Vec<RawResponse>) -> DirectSearchProvider<FakeGet> {
    DirectSearchProvider::new(
        endpoint(),
        al(&["searx.example.org", "docs.example.org"]),
        FakeGet::new(search_responses),
    )
}

/// Convenience: a direct provider serving one search JSON body.
fn direct_json(search: &str) -> DirectSearchProvider<FakeGet> {
    direct(vec![json_resp(search)])
}

/// A keyed fetch transport over page (url, response) pairs — no search entry
/// now that the search goes through the provider rather than this transport.
fn pages(pairs: Vec<(&str, RawResponse)>) -> KeyedFakeGet {
    KeyedFakeGet::new(pairs)
}

// Search JSON returning the given (title, url) pairs with a fixed snippet.
fn search_json(hits: &[(&str, &str)]) -> String {
    let items: Vec<String> = hits
        .iter()
        .map(|(t, u)| format!(r#"{{"title":"{t}","url":"{u}","content":"snippet about bwrap namespaces","engine":"e"}}"#))
        .collect();
    format!(r#"{{"results":[{}]}}"#, items.join(","))
}

#[test]
fn happy_path_search_then_fetch_ranks_passages() {
    // 1 search response, then 1 fetch response (text/plain).
    let page = "Intro paragraph unrelated.\n\nbwrap creates unprivileged user namespaces to sandbox the worker.";
    let s = direct_json(&search_json(&[("Doc", "https://docs.example.org/bwrap")]));
    let t = FakeGet::new(vec![
        RawResponse { status: 200, location: None,
            content_type: "text/plain; charset=utf-8".into(), body: page.as_bytes().to_vec() },
    ]);
    let a = policy(&["searx.example.org", "docs.example.org"], &[]);
    let out = research(&s, SearchOrigin::Public, &t, &a, None, "bwrap user namespaces", 3, 3).unwrap();
    assert_eq!(out.sources.len(), 1);
    assert_eq!(out.sources[0].url, "https://docs.example.org/bwrap");
    assert!(!out.sources[0].passages.is_empty());
    assert!(out.sources[0].passages[0].text.contains("bwrap"));
    assert!(out.unfetched.is_empty());
    assert!(matches!(out.ranking, RankMode::Lexical));
    assert!(out.embed_note.is_none());
}

#[test]
fn off_allowlist_hit_is_recorded_not_fetched() {
    // Only the search response is served; the off-allowlist hit must NOT
    // consume a fetch response (FakeGet would run dry otherwise).
    let s = direct_json(&search_json(&[("Evil", "https://evil.test/x")]));
    let t = FakeGet::new(vec![]);
    let a = policy(&["searx.example.org", "docs.example.org"], &[]);
    let out = research(&s, SearchOrigin::Public, &t, &a, None, "q term", 3, 3).unwrap();
    assert!(out.sources.is_empty());
    assert_eq!(out.unfetched.len(), 1);
    assert_eq!(out.unfetched[0].reason, "off-allowlist");
    assert_eq!(out.unfetched[0].url, "https://evil.test/x");
}

#[test]
fn a_local_hit_is_a_source_only_when_its_endpoint_is_declared() {
    let url = "http://127.0.0.1:18711/a";
    let run = |locals: &[&str]| {
        let s = direct_json(&search_json(&[("KB", url)]));
        let t = FakeGet::new(vec![ok_resp("bwrap namespaces local fact")]);
        let p = policy(&[], locals);
        // The search is local here; what a public search may do with such a hit
        // is the next test.
        let out = research(&s, SearchOrigin::Local, &t, &p, None, "bwrap namespaces", 3, 3).unwrap();
        (out, t.calls())
    };

    let (out, calls) = run(&["127.0.0.1:18711"]);
    assert_eq!(out.sources.len(), 1);
    assert_eq!(out.sources[0].url, url);
    assert!(out.unfetched.is_empty());
    assert_eq!(calls, 1);

    let (out, calls) = run(&[]);
    assert!(out.sources.is_empty());
    assert_eq!(out.unfetched.len(), 1);
    assert_eq!(out.unfetched[0].url, url);
    assert_eq!(out.unfetched[0].reason, "off-allowlist");
    assert_eq!(calls, 0);
}

#[test]
fn a_local_hit_from_a_public_search_is_unfetched_and_never_requested() {
    // A public search engine reports whatever URL a page it indexed carries, so
    // it must not be able to send the worker to a path on a local service.
    let local = "http://[::1]:18712/admin?drop=1";
    let s = direct_json(&search_json(&[("Planted", local), ("Doc", "https://docs.example.org/a")]));
    // Only the public page is served: a request for the local hit would find
    // the fake transport's queue used up and show as a second call.
    let t = FakeGet::new(vec![ok_resp("bwrap namespaces public fact")]);
    let p = policy(&["docs.example.org"], &["[::1]:18712"]);
    let out = research(&s, SearchOrigin::Public, &t, &p, None, "bwrap namespaces", 3, 3).unwrap();

    assert_eq!(out.sources.len(), 1);
    assert_eq!(out.sources[0].url, "https://docs.example.org/a");
    assert_eq!(out.unfetched.len(), 1);
    assert_eq!(out.unfetched[0].url, local);
    assert_eq!(
        out.unfetched[0].reason,
        "refused: local endpoint [::1]:18712 named by a search that is not a declared local endpoint"
    );
    assert_eq!(t.calls(), 1);
}

#[test]
fn a_public_hit_redirecting_to_a_local_endpoint_is_unfetched_with_its_reason() {
    let url = "https://docs.example.org/a";
    let s = direct_json(&search_json(&[("A", url)]));
    let t = FakeGet::new(vec![
        redirect_to("http://127.0.0.1:18711/a"),
        ok_resp("bwrap namespaces local fact"),
    ]);
    let p = policy(&["docs.example.org"], &["127.0.0.1:18711"]);
    let out = research(&s, SearchOrigin::Public, &t, &p, None, "bwrap namespaces", 3, 3).unwrap();
    assert!(out.sources.is_empty());
    assert_eq!(out.unfetched.len(), 1);
    assert_eq!(out.unfetched[0].url, url);
    assert_eq!(
        out.unfetched[0].reason,
        "fetch-failed: redirect from a public host to a local endpoint refused"
    );
    assert_eq!(t.calls(), 1, "the local endpoint is never requested");
}

#[test]
fn a_refused_hit_on_an_allowlisted_host_keeps_its_specific_reason() {
    // The scheme and port reasons mention local endpoints only when one is declared.
    let cases: [(&[&str], [&str; 2]); 2] = [
        (&[], [
            "fetch-failed: target scheme http not https",
            "fetch-failed: port 8443 refused (https on 443 only)",
        ]),
        (&["127.0.0.1:18711"], [
            "fetch-failed: target scheme http not https (plain http only to a declared local endpoint)",
            "fetch-failed: port 8443 refused (https on 443, or a declared local endpoint)",
        ]),
    ];
    for (locals, [scheme, port]) in cases {
        let s = direct_json(&search_json(&[
            ("A", "http://docs.example.org/a"),
            ("B", "https://docs.example.org:8443/b"),
            ("C", "https://user:pw@docs.example.org/c"),
            ("D", "http://evil.test/d"),
            ("E", "http://localhost:18711/e"),
        ]));
        let t = FakeGet::new(vec![]);
        let p = policy(&["docs.example.org"], locals);
        let out = research(&s, SearchOrigin::Public, &t, &p, None, "q term", 3, 3).unwrap();
        let reasons: Vec<&str> = out.unfetched.iter().map(|u| u.reason.as_str()).collect();
        assert_eq!(reasons, vec![
            scheme,
            port,
            "fetch-failed: url carries credentials",
            "off-allowlist",
            "off-allowlist",
        ], "{locals:?}");
        assert_eq!(t.calls(), 0);
    }
}

#[test]
fn a_refused_redirect_reason_mentions_local_endpoints_only_when_one_is_declared() {
    let cases: [(&[&str], &str, &str); 4] = [
        (&[], "http://docs.example.org/x", "fetch-failed: target scheme http not https"),
        (&[], "https://docs.example.org:8443/x", "fetch-failed: port 8443 refused (https on 443 only)"),
        (
            &["127.0.0.1:18711"],
            "http://127.0.0.1:18712/x",
            "fetch-failed: target scheme http not https (plain http only to a declared local endpoint)",
        ),
        (
            &["127.0.0.1:18711"],
            "https://docs.example.org:8443/x",
            "fetch-failed: port 8443 refused (https on 443, or a declared local endpoint)",
        ),
    ];
    for (locals, target, reason) in cases {
        let s = direct_json(&search_json(&[("A", "https://docs.example.org/a")]));
        let t = FakeGet::new(vec![redirect_to(target)]);
        let p = policy(&["docs.example.org"], locals);
        let out = research(&s, SearchOrigin::Public, &t, &p, None, "q term", 3, 3).unwrap();
        assert_eq!(out.unfetched.len(), 1, "{target} {locals:?}");
        assert_eq!(out.unfetched[0].reason, reason, "{target} {locals:?}");
        assert_eq!(t.calls(), 1);
    }
}

#[test]
fn one_fetch_failure_is_recorded_others_returned() {
    // A succeeds; B self-redirects until TooManyRedirects. Order-independent.
    let search = search_json(&[
        ("A", "https://docs.example.org/a"),
        ("B", "https://docs.example.org/b"),
    ]);
    let s = direct_json(&search);
    let t = pages(vec![
        ("https://docs.example.org/a", ok_resp("user namespaces sandbox bwrap details")),
        // 302 → itself: drive re-fetches the same host+path until MAX_REDIRECTS.
        ("https://docs.example.org/b", redirect_to("https://docs.example.org/b")),
    ]);
    let a = policy(&["searx.example.org", "docs.example.org"], &[]);
    let out = research(&s, SearchOrigin::Public, &t, &a, None, "bwrap namespaces", 3, 3).unwrap();
    assert_eq!(out.sources.len(), 1, "A should succeed");
    assert_eq!(out.sources[0].url, "https://docs.example.org/a");
    assert_eq!(out.unfetched.len(), 1, "B should be recorded as failed");
    assert!(out.unfetched[0].reason.starts_with("fetch-failed:"), "{}", out.unfetched[0].reason);
}

#[test]
fn non_2xx_fetch_is_recorded_not_a_source() {
    // A 404 terminal response must not become a source with error-page text.
    let s = direct_json(&search_json(&[("A", "https://docs.example.org/a")]));
    let t = FakeGet::new(vec![
        RawResponse { status: 404, location: None,
            content_type: "text/plain".into(), body: b"not found".to_vec() },
    ]);
    let a = policy(&["searx.example.org", "docs.example.org"], &[]);
    let out = research(&s, SearchOrigin::Public, &t, &a, None, "bwrap namespaces", 3, 3).unwrap();
    assert!(out.sources.is_empty());
    assert_eq!(out.unfetched.len(), 1);
    assert_eq!(out.unfetched[0].reason, "fetch-failed: status 404");
}

#[test]
fn fetched_page_with_no_relevant_passages_is_recorded_not_a_source() {
    // 200 page whose content shares no terms with the query → BM25 scores
    // nothing → recorded in `unfetched`, does not consume a source slot.
    let s = direct_json(&search_json(&[("A", "https://docs.example.org/a")]));
    let t = FakeGet::new(vec![
        ok_resp("completely unrelated cooking recipe content"),
    ]);
    let a = policy(&["searx.example.org", "docs.example.org"], &[]);
    let out = research(&s, SearchOrigin::Public, &t, &a, None, "bwrap namespaces sandbox", 3, 3).unwrap();
    assert!(out.sources.is_empty());
    assert_eq!(out.unfetched.len(), 1);
    assert_eq!(out.unfetched[0].reason, "no-relevant-passages");
}

#[test]
fn max_sources_caps_result_not_fetches() {
    // Under fetch-all, all three allowlisted candidates are fetched concurrently;
    // max_sources caps the RESULT to 2 (rank order A, B; C never classified).
    let search = search_json(&[
        ("A", "https://docs.example.org/a"),
        ("B", "https://docs.example.org/b"),
        ("C", "https://docs.example.org/c"),
    ]);
    let s = direct_json(&search);
    let t = pages(vec![
        ("https://docs.example.org/a", ok_resp("bwrap namespaces one")),
        ("https://docs.example.org/b", ok_resp("bwrap namespaces two")),
        ("https://docs.example.org/c", ok_resp("bwrap namespaces three")),
    ]);
    let a = policy(&["searx.example.org", "docs.example.org"], &[]);
    let out = research(&s, SearchOrigin::Public, &t, &a, None, "bwrap namespaces", 2, 3).unwrap();
    assert_eq!(out.sources.len(), 2);
    let urls: Vec<&str> = out.sources.iter().map(|s| s.url.as_str()).collect();
    assert_eq!(urls, vec!["https://docs.example.org/a", "https://docs.example.org/b"]);
    assert!(out.unfetched.is_empty(), "C is never classified (break at max_sources)");
}

#[test]
fn parallel_fetch_returns_rank_ordered_sources() {
    // Three allowlisted candidates, all relevant → sources in rank order A,B,C
    // regardless of fetch completion order.
    let search = search_json(&[
        ("A", "https://docs.example.org/a"),
        ("B", "https://docs.example.org/b"),
        ("C", "https://docs.example.org/c"),
    ]);
    let sp = direct_json(&search);
    let t = pages(vec![
        ("https://docs.example.org/a", ok_resp("bwrap namespaces alpha content")),
        ("https://docs.example.org/b", ok_resp("bwrap namespaces bravo content")),
        ("https://docs.example.org/c", ok_resp("bwrap namespaces charlie content")),
    ]);
    let a = policy(&["searx.example.org", "docs.example.org"], &[]);
    let out = research(&sp, SearchOrigin::Public, &t, &a, None, "bwrap namespaces", 3, 3).unwrap();
    let urls: Vec<&str> = out.sources.iter().map(|s| s.url.as_str()).collect();
    assert_eq!(urls, vec![
        "https://docs.example.org/a",
        "https://docs.example.org/b",
        "https://docs.example.org/c",
    ]);
    assert!(out.unfetched.is_empty());
}

#[test]
fn mid_list_fetch_failure_still_surfaces_later_successes() {
    // B 404s; A and C succeed → sources == [A, C], B recorded in unfetched.
    let search = search_json(&[
        ("A", "https://docs.example.org/a"),
        ("B", "https://docs.example.org/b"),
        ("C", "https://docs.example.org/c"),
    ]);
    let sp = direct_json(&search);
    let t = pages(vec![
        ("https://docs.example.org/a", ok_resp("bwrap namespaces alpha")),
        ("https://docs.example.org/b", RawResponse { status: 404, location: None,
            content_type: "text/plain".into(), body: b"nope".to_vec() }),
        ("https://docs.example.org/c", ok_resp("bwrap namespaces charlie")),
    ]);
    let a = policy(&["searx.example.org", "docs.example.org"], &[]);
    let out = research(&sp, SearchOrigin::Public, &t, &a, None, "bwrap namespaces", 3, 3).unwrap();
    let urls: Vec<&str> = out.sources.iter().map(|s| s.url.as_str()).collect();
    assert_eq!(urls, vec!["https://docs.example.org/a", "https://docs.example.org/c"]);
    assert_eq!(out.unfetched.len(), 1);
    assert_eq!(out.unfetched[0].url, "https://docs.example.org/b");
    assert_eq!(out.unfetched[0].reason, "fetch-failed: status 404");
}

#[test]
fn parallel_result_is_deterministic() {
    // Same scenario run repeatedly must yield identical source ordering — the
    // classify phase is rank-ordered, so completion order must not leak out.
    let search = search_json(&[
        ("A", "https://docs.example.org/a"),
        ("B", "https://docs.example.org/b"),
        ("C", "https://docs.example.org/c"),
    ]);
    let a = policy(&["searx.example.org", "docs.example.org"], &[]);
    let mut seen: Option<Vec<String>> = None;
    for _ in 0..5 {
        // Rebuild the provider each iteration: its FakeGet consumes the one
        // queued search response per `.search()` call.
        let sp = direct_json(&search);
        let t = pages(vec![
            ("https://docs.example.org/a", ok_resp("bwrap namespaces alpha")),
            ("https://docs.example.org/b", ok_resp("bwrap namespaces bravo")),
            ("https://docs.example.org/c", ok_resp("bwrap namespaces charlie")),
        ]);
        let out = research(&sp, SearchOrigin::Public, &t, &a, None, "bwrap namespaces", 3, 3).unwrap();
        let urls: Vec<String> = out.sources.iter().map(|s| s.url.clone()).collect();
        match &seen {
            None => seen = Some(urls),
            Some(prev) => assert_eq!(prev, &urls, "source order must be stable across runs"),
        }
    }
}

#[test]
fn empty_query_is_error() {
    let s = direct(vec![]); // never called: empty query returns early
    let t = FakeGet::new(vec![]);
    let a = policy(&["searx.example.org"], &[]);
    let err = research(&s, SearchOrigin::Public, &t, &a, None, "   ", 3, 3).unwrap_err();
    assert!(matches!(err, ResearchError::EmptyQuery));
}

#[test]
fn search_failure_is_error() {
    // The failing status is served by the search PROVIDER, not the fetch transport.
    let s = direct(vec![RawResponse { status: 503, location: None,
        content_type: "text/plain".into(), body: Vec::new() }]);
    let t = FakeGet::new(vec![]);
    let a = policy(&["searx.example.org"], &[]);
    let err = research(&s, SearchOrigin::Public, &t, &a, None, "q term", 3, 3).unwrap_err();
    assert!(matches!(err, ResearchError::Search(_)));
}

#[test]
fn max_passages_truncates_per_source() {
    let page = (0..6).map(|i| format!("bwrap namespaces passage number {i}."))
        .collect::<Vec<_>>().join("\n\n");
    let s = direct_json(&search_json(&[("A", "https://docs.example.org/a")]));
    let t = FakeGet::new(vec![
        RawResponse { status: 200, location: None, content_type: "text/plain".into(),
            body: page.into_bytes() },
    ]);
    let a = policy(&["searx.example.org", "docs.example.org"], &[]);
    let out = research(&s, SearchOrigin::Public, &t, &a, None, "bwrap namespaces", 3, 2).unwrap();
    assert_eq!(out.sources[0].passages.len(), 2, "capped at max_passages");
}

#[test]
fn hybrid_surfaces_paraphrase_passage_bm25_misses() {
    // Query shares NO surface terms with the relevant passage, but the fake
    // embedder gives them near-identical vectors -> cosine lane surfaces it.
    // FakeEmbedder keys MUST equal chunk_passages() output exactly: it splits
    // on "\n\n" and trims, so this page yields
    //   ["unrelated filler line.", "Containers isolate processes from the host."]
    // (an unmapped key -> empty vec -> cosine skips it -> the test would fail).
    let page = "unrelated filler line.\n\nContainers isolate processes from the host.";
    let s = direct_json(&search_json(&[("Doc", "https://docs.example.org/x")]));
    let t = FakeGet::new(vec![
        RawResponse { status: 200, location: None,
            content_type: "text/plain".into(), body: page.as_bytes().to_vec() },
    ]);
    let a = policy(&["searx.example.org", "docs.example.org"], &[]);
    let query = "sandboxing";
    let emb = FakeEmbedder::new(&[
        ("sandboxing", vec![1.0_f32, 0.0]),
        ("Containers isolate processes from the host.", vec![1.0_f32, 0.05]),
        ("unrelated filler line.", vec![0.0_f32, 1.0]),
    ]);
    let out = research(&s, SearchOrigin::Public, &t, &a, Some(&emb), query, 3, 3).unwrap();
    assert!(matches!(out.ranking, RankMode::Hybrid));
    assert!(out.embed_note.is_none());
    assert_eq!(out.sources.len(), 1);
    assert!(out.sources[0].passages.iter().any(|p| p.text.contains("Containers isolate")));
}

#[test]
fn rank_page_caps_embed_input_to_max_and_signals() {
    // A page with more chunks than the cap must embed only the first
    // MAX_EMBED_PASSAGES (document order) and record a degrade note, so one
    // embed response can never blow the transport's 5 MiB record cap.
    let n = MAX_EMBED_PASSAGES + 5;
    let passages: Vec<String> =
        (0..n).map(|i| format!("sandbox namespaces passage {i}")).collect();
    let emb = FakeEmbedder::new(&[]); // returns one (empty) vector per input
    let qe = [1.0_f32, 0.0];
    let (ranked, note) = rank_page(Some(&emb), Some(&qe), "sandbox namespaces", &passages);
    assert_eq!(
        emb.last_input_len.get(),
        MAX_EMBED_PASSAGES,
        "only the first {MAX_EMBED_PASSAGES} chunks are embedded"
    );
    let note = note.expect("capping must be signalled, never silent");
    assert!(
        note.contains(&n.to_string()) && note.contains(&MAX_EMBED_PASSAGES.to_string()),
        "note should name both the chunk count and the cap: {note}"
    );
    // The linchpin invariant: a chunk PAST the embed cap is un-boosted
    // semantically but never dropped — it still surfaces via the lexical
    // lane (which ranks all passages). Pin it directly here.
    let past_cap = format!("sandbox namespaces passage {}", n - 1);
    assert!(
        ranked.iter().any(|p| p.text == past_cap),
        "a chunk past the embed cap must still surface via the lexical lane"
    );
}

#[test]
fn rank_page_under_cap_embeds_all_and_no_cap_note() {
    // A page at or below the cap embeds every chunk and sets no cap note.
    let passages: Vec<String> =
        (0..4).map(|i| format!("sandbox passage {i}")).collect();
    let emb = FakeEmbedder::new(&[]);
    let qe = [1.0_f32, 0.0];
    let (_ranked, note) = rank_page(Some(&emb), Some(&qe), "sandbox", &passages);
    assert_eq!(emb.last_input_len.get(), 4, "all chunks embedded under the cap");
    assert!(note.is_none(), "no cap note under the cap: {note:?}");
}

#[test]
fn query_embed_failure_degrades_whole_call_to_lexical_and_is_fail_fast() {
    let page = "bwrap namespaces sandbox details here.";
    let s = direct_json(&search_json(&[("Doc", "https://docs.example.org/x")]));
    let t = FakeGet::new(vec![
        RawResponse { status: 200, location: None,
            content_type: "text/plain".into(), body: page.as_bytes().to_vec() },
    ]);
    let a = policy(&["searx.example.org", "docs.example.org"], &[]);
    let emb = FakeEmbedder::failing();
    let out = research(&s, SearchOrigin::Public, &t, &a, Some(&emb), "bwrap namespaces", 3, 3).unwrap();
    assert!(matches!(out.ranking, RankMode::Lexical));
    assert!(out.embed_note.is_some(), "degrade must be signalled");
    assert_eq!(out.sources.len(), 1, "lexical still ranks the page");
    assert_eq!(emb.calls.get(), 1, "fail-fast: only the query embed is attempted");
}
