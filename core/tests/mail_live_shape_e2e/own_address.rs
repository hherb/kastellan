//! The leg of the live localmail shape gate for the `from_me` mark
//! (`workers/mail/src/own.rs`): the mail worker marks a message the user sent
//! by comparing its sender's address with the address of the account it is
//! in. That rests on four facts about the service, and a mark that silently
//! stops is exactly the fault the key was added to end (a `sift` keeping the
//! user's own invoices as received ones), so each is pinned here:
//!
//! 1. `/v1/accounts` gives every account an `id` and an `address`;
//! 2. a search hit and a listed message name their account by that `id`, and
//!    their sender as `from.address`;
//! 3. a message detail carries its account's `address` itself;
//! 4. and that address is the one `/v1/accounts` gives for the same id, so
//!    the worker's two ways of finding it agree.
//!
//! A `#[path]` module of `mail_live_shape_e2e.rs` (which is over the size
//! cap), like `hit_fields.rs`; `curl` and `ok_json` are the gate's closures.

use std::collections::HashMap;

use serde_json::Value;

use super::hit_fields::Reply;

pub fn check(curl: &dyn Fn(&str, &str, Option<&str>) -> Reply, ok_json: &dyn Fn(&str, Reply) -> Value, fields: &[&str]) {
    // 1. Every account: a string id and a non-blank address.
    let accounts = ok_json("/v1/accounts", curl("GET", "/v1/accounts", None));
    let mut address_of: HashMap<String, String> = HashMap::new();
    for a in accounts.as_array().expect("pinned above: /v1/accounts is an array") {
        let id = a["id"].as_str().unwrap_or_else(|| panic!("an account's `id` must be a string: {}", a["id"]));
        let address = a["address"].as_str().map(str::trim).filter(|s| !s.is_empty());
        let address = address.unwrap_or_else(|| {
            panic!("an account's `address` must be a non-blank string (`own::AccountAddresses` reads it); account {id}")
        });
        address_of.insert(id.to_owned(), address.to_lowercase());
    }
    assert!(!address_of.is_empty(), "the gate's token reads no account, so nothing here could be checked");

    // 2. A hit and a listed message: `account.id` names one of those accounts,
    //    and `from` is an object with an `address` (a string, or null for a
    //    message without a usable `From:`).
    let search = ok_json(
        "/v1/search (the worker's projection)",
        curl("POST", "/v1/search", Some(&serde_json::json!({"query": "invoice", "limit": 20, "fields": fields}).to_string())),
    );
    let listed = ok_json("/v1/messages", curl("GET", "/v1/messages?limit=20", None));
    let pages = [("search hit", &search["results"]), ("listed message", &listed["messages"])];
    for (what, page) in pages {
        let rows = page.as_array().filter(|r| !r.is_empty()).unwrap_or_else(|| panic!("no {what} to check"));
        for row in rows {
            let id = row["account"]["id"].as_str().unwrap_or_else(|| panic!("a {what}'s `account.id` must be a string"));
            assert!(address_of.contains_key(id), "a {what} is in account {id}, which /v1/accounts does not list");
            let from = row["from"].as_object().unwrap_or_else(|| panic!("a {what}'s `from` must be an object"));
            let address = from.get("address").unwrap_or_else(|| panic!("a {what}'s `from` must have an `address`"));
            assert!(address.is_string() || address.is_null(), "a {what}'s `from.address` must be a string or null");
        }
    }

    // 3 and 4. A detail carries its account's address: the same one.
    let id = search["results"][0]["message_id"].as_str().expect("pinned above: a hit's message_id is a string");
    let detail = ok_json("/v1/messages/{id}", curl("GET", &format!("/v1/messages/{id}"), None));
    let account = &detail["account"];
    let own = account["address"].as_str().map(|s| s.trim().to_lowercase());
    let listed_for_it = account["id"].as_str().and_then(|i| address_of.get(i)).cloned();
    assert!(own.is_some(), "a message detail's `account.address` must be a string (`own::mark_detail` reads it)");
    assert_eq!(own, listed_for_it, "a detail's `account.address` must be the one /v1/accounts gives for its `account.id`");
}
