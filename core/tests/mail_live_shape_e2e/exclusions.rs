//! The leg of the live localmail shape gate for the filters that leave mail
//! out (`filters.not_from` and the like, localmail `api_minor` 10), which
//! `mail.search`'s tool doc offers the planner. The worker sends them as
//! written, so what it promises rests on the service alone:
//!
//! 1. `not_from` leaves out the sender it names, as one text and as a list;
//! 2. all five are accepted beside a query with `OR`, which is how the planner
//!    is told to search (`-from:x` in the query is refused beside an `OR`),
//!    and exclusions that name nothing leave the mail in.
//!
//! A `#[path]` module of `mail_live_shape_e2e.rs` (which is over the size
//! cap), like `hit_fields.rs`; `curl` and `ok_json` are the gate's closures.
//! No failure prints an address: the gate's log is kept on disk.

use serde_json::{json, Value};

use super::hit_fields::Reply;

pub fn check(curl: &dyn Fn(&str, &str, Option<&str>) -> Reply, ok_json: &dyn Fn(&str, Reply) -> Value, fields: &[&str]) {
    let search = |what: &str, query: &str, filters: Value| -> Vec<Value> {
        let body = json!({"query": query, "filters": filters, "sort": "date", "limit": 20, "fields": fields});
        let page = ok_json(what, curl("POST", "/v1/search", Some(&body.to_string())));
        page["results"].as_array().unwrap_or_else(|| panic!("{what}: no `results` array")).clone()
    };

    // 1. Asked together with `from`, so an ignored `not_from` shows as the
    //    hits that `from` alone finds.
    let received = search("/v1/search (received)", "", json!({"from_me": false}));
    let sender = received.iter().find_map(|h| h["from"]["address"].as_str().filter(|a| !a.trim().is_empty()));
    let sender = sender.expect("no received mail names its sender's address");
    assert!(!search("/v1/search with filters.from", "", json!({"from": sender})).is_empty(), "`from` finds its own sender");
    for not_from in [json!(sender), json!(["no-such-sender.invalid", sender])] {
        let left = search("/v1/search with filters.not_from", "", json!({"from": sender, "not_from": not_from}));
        assert!(left.is_empty(), "`not_from` must leave out the sender it names; {} hits stayed", left.len());
    }

    // 2. `ok_json` fails on anything but a 200.
    let others = json!({
        "not_from": "no-such-sender.invalid", "not_to": "no-such-recipient.invalid", "not_subject": "no-such-subject-zq",
        "not_attachment_name": "no-such-file-zq", "not_lang": "zu",
    });
    let hits = search("/v1/search with every not_ filter beside OR", "invoice OR bill", others);
    assert!(!hits.is_empty(), "exclusions that name nothing must leave the search as it was");
}
