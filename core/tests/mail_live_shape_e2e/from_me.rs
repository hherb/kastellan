//! The leg of the live localmail shape gate for `from_me`
//! (`workers/mail/src/own.rs`): localmail says of every message whether the
//! user sent it, the mail worker passes the `true`s on, and its tool doc
//! promises the planner the filter `filters.from_me`. A flag that silently
//! stops is the fault it was added to end (a `sift` keeping the user's own
//! invoices as received ones), so what the worker rests on is pinned here:
//!
//! 1. a search hit and a listed message carry `from_me`, a JSON boolean;
//! 2. a message detail carries it too, with the value its hit had;
//! 3. `filters.from_me` keeps the one side asked for, and both sides exist in
//!    the archive, so neither check passes on an empty page;
//! 4. a value that is not a boolean is refused by name. Read as "true" or
//!    dropped, it would be a filter the planner never stated.
//!
//! A `#[path]` module of `mail_live_shape_e2e.rs` (which is over the size
//! cap), like `hit_fields.rs`; `curl` and `ok_json` are the gate's closures.
//! No message is printed: a failure names the message's id at most.

use serde_json::{json, Value};

use super::hit_fields::Reply;

pub fn check(curl: &dyn Fn(&str, &str, Option<&str>) -> Reply, ok_json: &dyn Fn(&str, Reply) -> Value, fields: &[&str]) {
    let search = |body: Value| curl("POST", "/v1/search", Some(&body.to_string()));
    let flag = |what: &str, row: &Value| -> bool {
        row["from_me"].as_bool().unwrap_or_else(|| {
            panic!("a {what}'s `from_me` must be true or false (`own::settle` refuses the call); id {}", row["message_id"])
        })
    };

    // 1. The listing, which names no fields.
    let listed = ok_json("/v1/messages", curl("GET", "/v1/messages?limit=20", None));
    let rows = listed["messages"].as_array().filter(|r| !r.is_empty()).expect("no listed message to check");
    for row in rows {
        flag("listed message", row);
    }

    // 3 (and 1 for hits). Each side of the filter, in the worker's projection.
    for wanted in [true, false] {
        let what = format!("/v1/search with filters.from_me {wanted}");
        let page = ok_json(&what, search(json!({"filters": {"from_me": wanted}, "limit": 20, "fields": fields})));
        let hits = page["results"].as_array().filter(|h| !h.is_empty());
        let hits = hits.unwrap_or_else(|| panic!("{what} found nothing, so the filter could not be checked"));
        for hit in hits {
            assert_eq!(flag("search hit", hit), wanted, "{what} returned message {}", hit["message_id"]);
        }
        // 2. The detail agrees with the hit.
        let id = hits[0]["message_id"].as_str().expect("pinned above: a hit's message_id is a string");
        let detail = ok_json("/v1/messages/{id}", curl("GET", &format!("/v1/messages/{id}"), None));
        assert_eq!(detail["from_me"].as_bool(), Some(wanted), "message {id}: its detail's `from_me` is not its hit's");
    }

    // 4. Not a boolean.
    let (status, _, body) = search(json!({"filters": {"from_me": "true"}, "limit": 1}));
    assert_eq!(status, 400, "a `from_me` that is not a boolean must be refused");
    assert!(body.is_some_and(|b| b.to_string().contains("from_me")), "the refusal must name `from_me`");
}
