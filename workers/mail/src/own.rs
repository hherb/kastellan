//! Marking the mail the user **sent** (the benchmark's finding, 2026-12-29).
//!
//! A search hit names its sender and the id of the account it is in, and
//! nothing says which address is the user's own. So a `sift` asked to keep
//! "an invoice I received" kept the invoices the user had **sent** as well:
//! their subject, their snippet and their attachment read exactly like the
//! received ones. On the benchmark's two worlds that made `mail.list_since`
//! `wrong` in four of six runs, each time with every right invoice found.
//! Asked directly, the sorter model kept two sent invoices beside one
//! received in 8 of 9 calls; with the key below on the sent ones it kept only
//! the received ones in 32 of 32, whenever the criterion said "received".
//!
//! The rule, one for every tool: a message is marked `"from_me": true` when
//! its sender's address is the address of **the account the message is in**.
//! Code can know that much. It is not "any address of the user's": a message
//! the user sent from an alias, or from one account into another, is not
//! marked there. So the key is only ever `true`. A message without it is not
//! known to be the user's own, which is not the same as known to be
//! someone else's, and a `false` would claim the second.
//!
//! * A message detail (`mail.get_message`) carries its account's address, so
//!   [`mark_detail`] needs nothing else.
//! * A hit of `mail.search` or `mail.list_messages` carries only the
//!   account's id. The handler asks localmail for the account list once per
//!   call ([`AccountAddresses`]) and [`mark_list`] looks each hit's account up.
//!
//! ⚠️ The mark repeats what the message's `From:` header says, and the
//! sender writes that header: a hostile mail can claim the user's own address
//! and be marked (`docs/threat-model.md`). So nothing in code may rely on the
//! key. It tells the planner and the sorter what the message claims.
//!
//! Everything here is pure: the handler does the one request.

use std::collections::HashMap;

use serde_json::Value;

/// The key a message the user sent gains. Its only value is `true`.
pub const FROM_ME_KEY: &str = "from_me";

/// The address of each mail account, by the account's id: what localmail's
/// `GET /v1/accounts` says, read once per call.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct AccountAddresses(HashMap<String, String>);

impl AccountAddresses {
    /// Read localmail's account list: an array of `{"id", "address", …}`.
    ///
    /// `Err` (the words for the caller's error) when the body is not an array:
    /// that is a fault of the service, and marking nothing would read as "the
    /// user sent none of these". An entry without an id or without an address
    /// is left out: no message is marked for that account, which is what
    /// "not known" means. Pure.
    pub fn parse(accounts: &Value) -> Result<Self, String> {
        let Value::Array(entries) = accounts else {
            return Err("localmail returned an account list that is not a list. This is a service fault, \
                        not a mailbox without accounts."
                .to_string());
        };
        let by_id = entries.iter().filter_map(|a| Some((id_text(a.get("id")?)?, address(a.get("address")?)?)));
        Ok(Self(by_id.collect()))
    }

    /// The address of the account with this id, as a hit names it. Pure.
    fn of(&self, id: &Value) -> Option<&str> {
        self.0.get(&id_text(id)?).map(String::as_str)
    }
}

/// An account id as text. localmail serves ids as strings (`"1"`); a number
/// is read the same, so that a change of that spelling does not silently
/// stop every mark. Pure.
fn id_text(id: &Value) -> Option<String> {
    match id {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// An address in the one spelling two of them are compared in: without the
/// spaces around it, in lower case. `None` for anything that is not a
/// non-blank string, so that two missing addresses are never "the same". Pure.
fn address(value: &Value) -> Option<String> {
    let text = value.as_str()?.trim();
    (!text.is_empty()).then(|| text.to_lowercase())
}

/// The sender's address of a hit or a detail (`from.address`). Pure.
fn sender(message: &serde_json::Map<String, Value>) -> Option<String> {
    address(message.get("from")?.get("address")?)
}

/// Set or clear [`FROM_ME_KEY`] on `message`: `true` when `own` is its
/// sender's address, no key otherwise. A key of that name that was served
/// goes either way: the key means what this worker found. Pure.
fn mark(message: &mut serde_json::Map<String, Value>, own: Option<&str>) {
    message.remove(FROM_ME_KEY);
    if own.is_some() && sender(message).as_deref() == own {
        message.insert(FROM_ME_KEY.to_string(), Value::Bool(true));
    }
}

/// Does `response[list_key]` hold a message with a sender's address? Only
/// then is the account list worth a request: an empty page, or a page of
/// entries that name no sender, has nothing to mark. Pure.
pub fn has_senders(response: &Value, list_key: &str) -> bool {
    let Some(Value::Array(list)) = response.get(list_key) else { return false };
    list.iter().filter_map(Value::as_object).any(|m| sender(m).is_some())
}

/// Mark every message of `response[list_key]` the user sent
/// ([`FROM_ME_KEY`]), by its sender's address and its account's id. A
/// response without that list, and an entry that is not an object, are left
/// as served. Pure.
pub fn mark_list(response: &mut Value, list_key: &str, accounts: &AccountAddresses) {
    let Some(Value::Array(list)) = response.get_mut(list_key) else { return };
    for message in list.iter_mut().filter_map(Value::as_object_mut) {
        let own = message.get("account").and_then(|a| a.get("id")).and_then(|id| accounts.of(id)).map(str::to_owned);
        mark(message, own.as_deref());
    }
}

/// Mark a message detail the user sent ([`FROM_ME_KEY`]), by its sender's
/// address and the address its own `account` carries. Pure.
pub fn mark_detail(message: &mut Value) {
    let Some(message) = message.as_object_mut() else { return };
    let own = message.get("account").and_then(|a| a.get("address")).and_then(address);
    mark(message, own.as_deref());
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn accounts() -> AccountAddresses {
        AccountAddresses::parse(&json!([
            {"id": "1", "name": "private", "address": "dorian@example.com"},
            {"id": "2", "name": "work", "address": "d.ashcombe@work.example.com"},
        ]))
        .unwrap()
    }

    fn hit(account: Value, from: Value) -> Value {
        json!({"message_id": "7", "account": {"id": account, "name": null}, "from": from, "subject": "s"})
    }

    /// The hits of `page` after marking, under the key `results`.
    fn marked(hits: Vec<Value>) -> Vec<Value> {
        let mut page = json!({"results": hits, "next_cursor": null});
        mark_list(&mut page, "results", &accounts());
        assert_eq!(page["next_cursor"], json!(null), "nothing beside the list is touched");
        page["results"].as_array().unwrap().clone()
    }

    #[test]
    fn a_hit_sent_from_its_own_accounts_address_is_marked_and_no_other() {
        let out = marked(vec![
            hit(json!("1"), json!({"address": "dorian@example.com", "name": "Dorian Ashcombe"})),
            hit(json!("1"), json!({"address": "accounts@juniper.example.com", "name": "Juniper Glazing"})),
        ]);
        assert_eq!(out[0][FROM_ME_KEY], json!(true));
        assert!(out[1].get(FROM_ME_KEY).is_none(), "a received hit gains no key, not a `false`: {}", out[1]);
        assert_eq!(out[0]["message_id"], json!("7"), "the mark is the only change");
    }

    /// Addresses are compared without regard to letter case or spaces around
    /// them, and an account id may arrive as a number.
    #[test]
    fn letter_case_surrounding_spaces_and_a_numeric_id_do_not_hide_a_sent_hit() {
        let out = marked(vec![
            hit(json!("1"), json!({"address": " Dorian@Example.COM ", "name": null})),
            hit(json!(2), json!({"address": "d.ashcombe@work.example.com", "name": null})),
        ]);
        assert_eq!(out[0][FROM_ME_KEY], json!(true));
        assert_eq!(out[1][FROM_ME_KEY], json!(true));
    }

    /// The rule is the account the message is **in**. A message in account 2
    /// that was sent from account 1's address is not marked: code does not
    /// know that both accounts are one person's.
    #[test]
    fn another_accounts_address_does_not_mark_a_hit() {
        let out = marked(vec![hit(json!("2"), json!({"address": "dorian@example.com", "name": null}))]);
        assert!(out[0].get(FROM_ME_KEY).is_none(), "{}", out[0]);
    }

    /// Two missing addresses are not the same address.
    #[test]
    fn a_missing_or_blank_address_never_marks_a_hit() {
        let blank = AccountAddresses::parse(&json!([
            {"id": "1", "address": ""}, {"id": "2", "address": null}, {"id": "3"}, {"id": "4", "address": "  "},
        ]))
        .unwrap();
        for (account, from) in [
            ("1", json!({"address": "", "name": null})),
            ("2", json!({"address": null, "name": null})),
            ("3", json!({"name": "x"})),
            ("4", json!({"address": "  ", "name": null})),
            ("1", json!(null)),
            ("9", json!({"address": "dorian@example.com", "name": null})),
        ] {
            let mut page = json!({"results": [hit(json!(account), from)]});
            mark_list(&mut page, "results", &blank);
            assert!(page["results"][0].get(FROM_ME_KEY).is_none(), "{}", page["results"][0]);
        }
    }

    /// The key means what this worker found, and nothing else. One that
    /// localmail served itself would be a value of unknown meaning under a
    /// name the prompts explain, so it does not survive.
    #[test]
    fn a_served_key_of_the_same_name_does_not_survive() {
        let mut received = hit(json!("1"), json!({"address": "accounts@juniper.example.com", "name": null}));
        received[FROM_ME_KEY] = json!(true);
        let out = marked(vec![received]);
        assert!(out[0].get(FROM_ME_KEY).is_none(), "{}", out[0]);

        let mut detail = json!({"id": "7", "from": {"address": "a@x.example"}, "account": {"id": "1", "address": "b@x.example"}});
        detail[FROM_ME_KEY] = json!("yes");
        mark_detail(&mut detail);
        assert!(detail.get(FROM_ME_KEY).is_none(), "{detail}");
    }

    #[test]
    fn a_response_without_the_list_and_an_entry_that_is_no_object_are_left_as_served() {
        for page in [json!({"detail": "x"}), json!({"results": null}), json!({"results": ["not-an-object", 3]}), json!([])] {
            let mut out = page.clone();
            mark_list(&mut out, "results", &accounts());
            assert_eq!(out, page);
        }
    }

    #[test]
    fn the_list_is_read_under_the_key_it_is_asked_for() {
        let mut page = json!({"messages": [hit(json!("1"), json!({"address": "dorian@example.com"}))]});
        mark_list(&mut page, "results", &accounts());
        assert!(page["messages"][0].get(FROM_ME_KEY).is_none(), "the wrong key marks nothing");
        mark_list(&mut page, "messages", &accounts());
        assert_eq!(page["messages"][0][FROM_ME_KEY], json!(true));
    }

    #[test]
    fn an_account_list_that_is_no_list_is_an_error_and_an_unusable_entry_is_left_out() {
        for bad in [json!({"accounts": []}), json!(null), json!("x")] {
            let why = AccountAddresses::parse(&bad).unwrap_err();
            assert!(why.contains("service fault"), "{why}");
        }
        let some = AccountAddresses::parse(&json!([
            {"id": 3, "address": "A@x.example"}, {"address": "no-id@x.example"}, "junk", {"id": "4", "address": null},
        ]))
        .unwrap();
        let want = AccountAddresses([("3".to_string(), "a@x.example".to_string())].into_iter().collect());
        assert_eq!(some, want);
        assert_eq!(AccountAddresses::parse(&json!([])).unwrap(), AccountAddresses::default());
    }

    #[test]
    fn only_a_page_that_names_a_sender_needs_the_account_list() {
        let sender = hit(json!("1"), json!({"address": "a@x.example", "name": null}));
        assert!(has_senders(&json!({"results": [sender.clone()]}), "results"));
        assert!(has_senders(&json!({"results": ["junk", sender.clone()]}), "results"));
        assert!(!has_senders(&json!({"results": [sender]}), "messages"), "the wrong key");
        for none in [
            json!({"results": []}),
            json!({"results": null}),
            json!({}),
            json!({"results": [hit(json!("1"), json!({"address": null})), hit(json!("1"), json!({"address": " "})), "junk"]}),
        ] {
            assert!(!has_senders(&none, "results"), "{none}");
        }
    }

    #[test]
    fn a_detail_is_marked_by_the_address_its_own_account_carries() {
        let detail = |from: &str, account: Value| json!({"id": "7", "from": {"address": from, "name": null}, "account": account, "to": []});
        let mut sent = detail("Dorian@example.com", json!({"id": "1", "name": "private", "address": "dorian@example.com"}));
        mark_detail(&mut sent);
        assert_eq!(sent[FROM_ME_KEY], json!(true));
        assert_eq!(sent["id"], json!("7"), "the mark is the only change");

        for (from, account) in [
            ("accounts@juniper.example.com", json!({"id": "1", "address": "dorian@example.com"})),
            ("dorian@example.com", json!({"id": "1", "name": "private"})),
            ("dorian@example.com", json!(null)),
            ("", json!({"id": "1", "address": ""})),
        ] {
            let mut other = detail(from, account);
            let before = other.clone();
            mark_detail(&mut other);
            assert_eq!(other, before);
        }
        let mut junk = json!("not a message");
        mark_detail(&mut junk);
        assert_eq!(junk, json!("not a message"));
    }
}
