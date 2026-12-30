use super::*;

// --- mail.search: POSTs the query, never sets `smart` ---
struct SearchFake;
impl HttpGet for SearchFake {
    fn get(&self, _: &Url) -> Result<RawResponse, String> { unreachable!() }
    fn transport_kind(&self) -> &'static str { "fake" }
    fn post_authed(&self, url: &Url, bearer: &str, ct: &str, body: &[u8], _m: usize) -> Result<RawResponse, String> {
        assert_eq!(bearer, "tok");
        assert_eq!(ct, "application/json");
        assert!(url.path().ends_with("/v1/search"), "path {}", url.path());
        let s = String::from_utf8_lossy(body);
        assert!(s.contains("qantas"), "body missing query: {s}");
        assert!(!s.contains("smart"), "body must not carry smart: {s}");
        // Real localmail keys results under "results" (not "hits").
        Ok(json_resp(br#"{"results":[],"next_cursor":null}"#))
    }
}

#[test]
fn search_posts_query_without_smart() {
    let mut h = MailHandler::with_client(client_with(Box::new(SearchFake)));
    let out = h.call("mail.search", serde_json::json!({"query": "qantas"})).unwrap();
    assert!(out["results"].is_array());
}

/// Echoes the sort back into the POST body so the test can read what was
/// sent, which is the half `SearchFake` cannot show.
struct SortEchoFake;
impl HttpGet for SortEchoFake {
    fn get(&self, _: &Url) -> Result<RawResponse, String> { unreachable!() }
    fn transport_kind(&self) -> &'static str { "fake" }
    fn post_authed(&self, _: &Url, _: &str, _: &str, body: &[u8], _m: usize) -> Result<RawResponse, String> {
        let sent: serde_json::Value = serde_json::from_slice(body).unwrap();
        Ok(json_resp(
            serde_json::to_vec(&serde_json::json!({"results": [], "sent_sort": sent["sort"]}))
                .unwrap()
                .as_slice(),
        ))
    }
}

/// #559: a planner that names no sort still gets a request whose ordering
/// this worker knows, rather than one that inherits localmail's default.
#[test]
fn search_sends_an_explicit_sort_when_the_planner_omits_it() {
    let mut h = MailHandler::with_client(client_with(Box::new(SortEchoFake)));
    let out = h.call("mail.search", serde_json::json!({"query": "q"})).unwrap();
    assert_eq!(out["sent_sort"], serde_json::json!(sort::DEFAULT_SORT));
}

#[test]
fn search_forwards_an_explicit_sort_unchanged() {
    let mut h = MailHandler::with_client(client_with(Box::new(SortEchoFake)));
    let out = h.call("mail.search", serde_json::json!({"query": "q", "sort": "date"})).unwrap();
    assert_eq!(out["sent_sort"], serde_json::json!("date"));
}

/// The defect #559 actually fixes: the ordering has to be readable in the
/// output, because that is where this planner has been shown to act on
/// advice (`ids::explain`) and not act on it (the parameter docs).
#[test]
fn search_annotates_the_response_with_the_ordering_it_requested() {
    let mut h = MailHandler::with_client(client_with(Box::new(SortEchoFake)));
    let out = h.call("mail.search", serde_json::json!({"query": "q"})).unwrap();
    let note = out[sort::ORDERING_KEY].as_str().expect("no ordering note");
    assert!(note.contains("NOT date order"), "{note}");

    let out = h.call("mail.search", serde_json::json!({"query": "q", "sort": "date"})).unwrap();
    let note = out[sort::ORDERING_KEY].as_str().expect("no ordering note");
    assert!(note.contains("newest first"), "{note}");
}

/// A localmail problem+json refusal, reproduced from the wire.
struct Problem400;
impl HttpGet for Problem400 {
    fn get(&self, _: &Url) -> Result<RawResponse, String> { unreachable!() }
    fn transport_kind(&self) -> &'static str { "fake" }
    fn post_authed(&self, _: &Url, _: &str, _: &str, _: &[u8], _m: usize) -> Result<RawResponse, String> {
        Ok(RawResponse {
            status: 400,
            location: None,
            content_type: "application/problem+json".into(),
            body: br#"{"type": "/problems/validation-failed", "title": "Validation failed", "status": 400, "detail": "cursor: this cursor continues a date-sorted search; pass sort='date' or omit sort (got 'rank')"}"#.to_vec(),
        })
    }
}

/// The end of the chain the `problem` module exists for: a refusal must
/// reach the planner as localmail's sentence, not as an envelope that
/// spends the budget on `type`/`title`/`status` and truncates the advice.
#[test]
fn an_upstream_problem_json_surfaces_its_detail_not_the_envelope() {
    let mut h = MailHandler::with_client(client_with(Box::new(Problem400)));
    let err = h
        .call("mail.search", serde_json::json!({"query": "q", "sort": "rank", "cursor": "K|abc"}))
        .unwrap_err();
    assert_eq!(err.code, codes::OPERATION_FAILED);
    assert!(err.message.contains("pass sort='date'"), "{}", err.message);
    assert!(
        !err.message.contains("validation-failed"),
        "the envelope must not reach the planner: {}",
        err.message
    );
    // The whole sentence has to fit, tail included — that is the guarantee.
    let seen: String =
        err.message.chars().take(kastellan_protocol::STEP_ERR_DETAIL_MAX).collect();
    assert!(seen.contains("(got 'rank')"), "clamped to: {seen:?}");
}

/// #561: paging without a named sort must send **no** `sort` field, so the
/// cursor's own ordering stands. A defaulted `rank` here contradicts a date
/// cursor and localmail silently restarts at page one.
#[test]
fn search_sends_no_sort_when_paging_without_one() {
    let mut h = MailHandler::with_client(client_with(Box::new(SortEchoFake)));
    let out = h
        .call("mail.search", serde_json::json!({"query": "q", "cursor": "K|abc"}))
        .unwrap();
    assert_eq!(out["sent_sort"], serde_json::Value::Null, "sort must be absent while paging");
    let note = out[sort::ORDERING_KEY].as_str().expect("no ordering note");
    assert!(note.contains("cannot tell which"), "{note}");
}

/// A sort the planner named explicitly is still sent while paging — this
/// worker does not adjudicate the mismatch (that needs the cursor format,
/// which belongs to localmail).
#[test]
fn search_still_sends_an_explicit_sort_while_paging() {
    let mut h = MailHandler::with_client(client_with(Box::new(SortEchoFake)));
    let out = h
        .call(
            "mail.search",
            serde_json::json!({"query": "q", "cursor": "K|abc", "sort": "date"}),
        )
        .unwrap();
    assert_eq!(out["sent_sort"], serde_json::json!("date"));
}

// --- mail.search: the id filters the planner actually writes ---

/// Echoes the whole POST body back so a test can read what was sent.
pub(super) struct BodyEchoFake;
impl HttpGet for BodyEchoFake {
    fn get(&self, _: &Url) -> Result<RawResponse, String> { unreachable!() }
    fn transport_kind(&self) -> &'static str { "fake" }
    fn post_authed(&self, _: &Url, _: &str, _: &str, body: &[u8], _m: usize) -> Result<RawResponse, String> {
        let sent: serde_json::Value = serde_json::from_slice(body).unwrap();
        Ok(json_resp(
            serde_json::to_vec(&serde_json::json!({"results": [], "sent": sent}))
                .unwrap()
                .as_slice(),
        ))
    }
}

/// Live task 161 wrote this twice and was refused twice: `account_ids` where
/// `mail.list_messages` takes it. It is now folded into `filters`, as the
/// strings localmail's model requires.
#[test]
fn search_accepts_top_level_account_ids_and_sends_them_as_filter_strings() {
    let mut h = MailHandler::with_client(client_with(Box::new(BodyEchoFake)));
    let out = h
        .call("mail.search", serde_json::json!({"query": "flight", "account_ids": [1]}))
        .unwrap();
    assert_eq!(out["sent"]["filters"]["account_ids"], serde_json::json!(["1"]));
}

/// The other half of task 161: nested, but numeric — which localmail
/// answered with a raw 422 validation envelope.
#[test]
fn search_coerces_numeric_ids_inside_filters_to_strings() {
    let mut h = MailHandler::with_client(client_with(Box::new(BodyEchoFake)));
    let out = h
        .call(
            "mail.search",
            serde_json::json!({"query": "flight", "filters": {"account_ids": [1], "has_attachment": true}}),
        )
        .unwrap();
    assert_eq!(out["sent"]["filters"]["account_ids"], serde_json::json!(["1"]));
    assert_eq!(out["sent"]["filters"]["has_attachment"], serde_json::json!(true));
}

/// The filters the tool doc offers for leaving mail out reach localmail as
/// written, one text and a list alike: the worker owns the two id filters and
/// no other key.
#[test]
fn search_sends_the_exclusions_as_written() {
    let filters = serde_json::json!({
        "not_from": ["noreply@", "newsletter"], "not_subject": "digest",
        "not_to": "list@", "not_attachment_name": "logo", "not_lang": "de",
    });
    let mut h = MailHandler::with_client(client_with(Box::new(BodyEchoFake)));
    let out = h.call("mail.search", serde_json::json!({"query": "invoice OR bill", "filters": filters})).unwrap();
    assert_eq!(out["sent"]["filters"], filters);
}

#[test]
fn search_without_id_filters_sends_no_filters_key() {
    let mut h = MailHandler::with_client(client_with(Box::new(BodyEchoFake)));
    let out = h.call("mail.search", serde_json::json!({"query": "flight"})).unwrap();
    assert!(out["sent"].get("filters").is_none(), "sent: {}", out["sent"]);
}

// --- mail.search: a filter-only search (#698) ---

/// The live failure (DGX audit row 3777, 2026-09-05): every message with an
/// attachment, as `filters` and no `query`. It was refused with `missing field
/// query` and cost a plan iteration. It must now reach localmail as a textless
/// search with the ordering localmail serves such a query with.
#[test]
fn a_filter_only_search_needs_no_query_and_is_sent_date_ordered() {
    let mut h = MailHandler::with_client(client_with(Box::new(BodyEchoFake)));
    let out = h
        .call("mail.search", serde_json::json!({"filters": {"has_attachment": true}}))
        .unwrap();
    assert_eq!(out["sent"]["query"], serde_json::json!(""));
    assert_eq!(out["sent"]["sort"], serde_json::json!("date"));
    assert_eq!(out["sent"]["filters"]["has_attachment"], serde_json::json!(true));
    let note = out[crate::sort::ORDERING_KEY].as_str().unwrap();
    assert!(note.contains("date order"), "{note}");
}

/// A planner that writes `"query": null` for "no text" means the same thing.
#[test]
fn a_null_query_is_a_filter_only_search() {
    let mut h = MailHandler::with_client(client_with(Box::new(BodyEchoFake)));
    let out = h
        .call("mail.search", serde_json::json!({"query": null, "account_ids": [1]}))
        .unwrap();
    assert_eq!(out["sent"]["query"], serde_json::json!(""));
    assert_eq!(out["sent"]["sort"], serde_json::json!("date"));
}

/// Whitespace is no text to localmail either, and a defaulted `rank` would be
/// refused there.
#[test]
fn a_whitespace_query_is_sent_date_ordered() {
    let mut h = MailHandler::with_client(client_with(Box::new(BodyEchoFake)));
    let out = h.call("mail.search", serde_json::json!({"query": "  "})).unwrap();
    assert_eq!(out["sent"]["sort"], serde_json::json!("date"));
}

/// The fix must not move the default for a query that has text.
#[test]
fn a_query_with_text_still_defaults_to_rank() {
    let mut h = MailHandler::with_client(client_with(Box::new(BodyEchoFake)));
    let out = h.call("mail.search", serde_json::json!({"query": "flight"})).unwrap();
    assert_eq!(out["sent"]["sort"], serde_json::json!("rank"));
}

/// Slice E (#760): every search asks for compact hits — on the first page and
/// on a continuation alike, since localmail projects per request.
#[test]
fn every_search_asks_for_compact_hits() {
    for params in [
        serde_json::json!({"query": "q"}),
        serde_json::json!({"query": "q", "cursor": "abc"}),
        serde_json::json!({"filters": {"has_attachment": true}}),
    ] {
        let mut h = MailHandler::with_client(client_with(Box::new(BodyEchoFake)));
        let out = h.call("mail.search", params.clone()).unwrap();
        assert_eq!(out["sent"]["fields"], serde_json::json!(search_params::HIT_FIELDS), "{params}");
        assert_eq!(out["sent"]["snippet_chars"], search_params::SNIPPET_CHARS, "{params}");
    }
}

/// Serves one hit in the shape real localmail gives for `attachments` and
/// `date_local` (measured on the DGX, 2026-11-01).
struct AttachmentHitFake;
impl HttpGet for AttachmentHitFake {
    fn get(&self, _: &Url) -> Result<RawResponse, String> { unreachable!() }
    fn transport_kind(&self) -> &'static str { "fake" }
    fn post_authed(&self, _: &Url, _: &str, _: &str, _: &[u8], _m: usize) -> Result<RawResponse, String> {
        Ok(json_resp(br#"{"results":[{"message_id":"4242","from_me":false,"date":"2023-07-11T23:58:24+00:00",
            "date_local":"2023-07-12T09:58:24+10:00","has_attachments":true,
            "attachments":[{"filename":"Fee Proposal 230712.pdf","sha256":"209afeee","content_type":"application/pdf","size":247579}]}],
            "next_cursor":null}"#))
    }
}

/// #947: the planner sees each hit's attachment names and the sender's local
/// date, not the raw objects — the handler runs `hits::shape` on every search.
#[test]
fn search_hits_reach_the_planner_with_attachment_names_and_local_date() {
    let mut h = MailHandler::with_client(client_with(Box::new(AttachmentHitFake)));
    let out = h.call("mail.search", serde_json::json!({"query": "230712"})).unwrap();
    let hit = &out["results"][0];
    assert_eq!(hit["attachments"], serde_json::json!(["Fee Proposal 230712.pdf"]));
    assert_eq!(hit["date"], serde_json::json!("2023-07-12T09:58:24+10:00"));
    assert!(hit.get("date_local").is_none(), "{hit}");
    assert!(out[sort::ORDERING_KEY].is_string(), "the ordering note still rides along");
}

/// #768: a blank `sort` is no sort, decided while the params are read — the
/// way a blank `query` is — rather than surviving as `Some("")` for
/// `sort::plan_sort` to reinterpret. Whitespace is blank too: `" "` used to
/// reach localmail as a sort key. (Otherwise the value stays a pass-through,
/// trimmed: localmail owns the vocabulary.)
#[test]
fn a_blank_sort_parses_as_no_sort() {
    let parse = |params: serde_json::Value| match Request::parse(Tool::Search, params).unwrap() {
        Request::Search(s) => s.sort,
        other => panic!("not a search: {other:?}"),
    };
    assert_eq!(parse(serde_json::json!({"query": "q", "sort": ""})), None);
    assert_eq!(parse(serde_json::json!({"query": "q", "sort": " \t"})), None, "whitespace is blank too");
    assert_eq!(parse(serde_json::json!({"query": "q", "sort": " date "})), Some("date".to_string()));
    assert_eq!(parse(serde_json::json!({"query": "q", "sort": "date"})), Some("date".to_string()));
    assert_eq!(parse(serde_json::json!({"query": "q"})), None);
}

/// #768: `Search.filters` is the normalised object by type, not by comment —
/// the only way to hold one is through `search_params::normalize_filters`.
#[test]
fn parsed_filters_are_the_normalised_object() {
    let req = Request::parse(Tool::Search, serde_json::json!({"query": "q", "account_ids": [3]})).unwrap();
    let Request::Search(s) = req else { panic!("not a search") };
    let filters: search_params::NormalizedFilters = s.filters.expect("the folded id filter");
    assert_eq!(filters.into_value(), serde_json::json!({"account_ids": ["3"]}));
}
