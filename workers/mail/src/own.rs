//! The mark on the mail the user **sent**: localmail's `from_me`, as the
//! planner and the sorter get to see it (the benchmark's finding, 2026-12-29).
//!
//! A search hit names its sender, and nothing in it says which address is the
//! user's own. So a `sift` asked to keep "an invoice I received" kept the
//! invoices the user had **sent** as well: their subject, their snippet and
//! their attachment read exactly like the received ones. With `from_me: true`
//! on the sent ones the sorter kept only the received ones in 32 of 32
//! trials, whenever the criterion said "received".
//!
//! **localmail decides** (its issue 493, `api_minor` 9): a message is the
//! user's when its sender's address is the address of one of the accounts
//! this worker's key may read. It knows the spellings Gmail delivers to one
//! mailbox (`first.last@`, `firstlast@`, a `+suffix`). This worker used to
//! compare the two addresses itself, ignoring only case and outer spaces;
//! localmail's first version did much the same, and on the operator's archive
//! it found 39 sent messages of 3,508.
//!
//! localmail serves `true` or `false` on every message. This worker passes on
//! **only `true`**: mail sent from an alias is served as `false`, so a `false`
//! is "not known to be the user's own", and in front of a model it would claim
//! more than that. It would also cost each hit of a page some of the 16 KiB
//! the planner reads of it.
//!
//! ⚠️ The mark repeats what the message's `From:` header says, and the
//! sender writes that header: a hostile mail can claim the user's own address
//! and be marked (`docs/threat-model.md`). So nothing in code may rely on the
//! key. It tells the planner and the sorter what the message claims.
//!
//! Everything here is pure.

use serde_json::{Map, Value};

use crate::version;

/// The key of a message the user sent. In front of the planner its only
/// value is `true`.
pub const FROM_ME_KEY: &str = "from_me";

/// Keep a served `true`, take a served `false` out.
///
/// `Err` (the words for the caller's error) for anything else. A message
/// passed on without a flag would read as "the user did not send this", with
/// nothing to show that nobody had said so. Only a localmail older than
/// `from_me` leaves the key out, so the words then name the upgrade; a key
/// with another value is a fault of the service, which no upgrade is known to
/// repair. Pure.
fn settle(message: &mut Map<String, Value>) -> Result<(), String> {
    match message.get(FROM_ME_KEY) {
        Some(Value::Bool(true)) => Ok(()),
        Some(Value::Bool(false)) => {
            message.remove(FROM_ME_KEY);
            Ok(())
        }
        None => Err(version::too_old("one that serves a message without `from_me`")),
        Some(_) => Err("localmail served a message whose `from_me` is neither true nor false. This is a \
                        service fault, not a property of the message. Tell the operator."
            .to_string()),
    }
}

/// [`settle`] every message of `response[list_key]`; `Err` when one of them
/// has no flag. A response without that list, and an entry that is not an
/// object, are left as served. Pure.
pub fn settle_list(response: &mut Value, list_key: &str) -> Result<(), String> {
    let Some(Value::Array(list)) = response.get_mut(list_key) else { return Ok(()) };
    list.iter_mut().filter_map(Value::as_object_mut).try_for_each(settle)
}

/// [`settle`] one message detail. A body that is not an object is left as
/// served. Pure.
pub fn settle_detail(message: &mut Value) -> Result<(), String> {
    message.as_object_mut().map_or(Ok(()), settle)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_served_true_stays_and_a_served_false_goes() {
        let mut page = json!({"results": [
            {"message_id": "7", "from_me": true}, {"message_id": "8", "from_me": false},
        ], "next_cursor": "c"});
        settle_list(&mut page, "results").unwrap();
        assert_eq!(
            page,
            json!({"results": [{"message_id": "7", "from_me": true}, {"message_id": "8"}], "next_cursor": "c"}),
            "the flag is the only change"
        );
    }

    /// Only the two booleans are an answer. Anything else is refused, wherever
    /// in the page it stands, and never read as "not sent by the user". Only a
    /// missing key means an old localmail: the operator of a current one that
    /// serves nonsense must not be sent to upgrade it.
    #[test]
    fn a_message_without_a_true_or_false_is_an_error_that_names_the_repair() {
        for (unusable, says, never) in [
            (json!({"id": "9"}), "upgrade localmail", "service fault"),
            (json!({"from_me": null}), "service fault", "upgrade"),
            (json!({"from_me": "true"}), "service fault", "upgrade"),
            (json!({"from_me": 1}), "service fault", "upgrade"),
        ] {
            let mut page = json!({"results": [{"from_me": false}, unusable.clone()]});
            let why = settle_list(&mut page, "results").unwrap_err();
            assert!(why.contains(says) && why.contains(FROM_ME_KEY) && !why.contains(never), "{why}");
            assert!(why.contains("Tell the operator"), "{why}");
            assert!(why.chars().count() <= kastellan_protocol::STEP_ERR_DETAIL_MAX, "the planner sees it whole: {why}");
            assert!(settle_detail(&mut unusable.clone()).is_err(), "{unusable}");
        }
    }

    #[test]
    fn a_response_without_the_list_and_an_entry_that_is_no_object_are_left_as_served() {
        for page in [json!({"detail": "x"}), json!({"results": null}), json!({"results": ["junk", 3]}), json!([])] {
            let mut out = page.clone();
            settle_list(&mut out, "results").unwrap();
            assert_eq!(out, page);
        }
        let mut junk = json!("not a message");
        settle_detail(&mut junk).unwrap();
        assert_eq!(junk, json!("not a message"));
    }

    #[test]
    fn the_list_is_read_under_the_key_it_is_asked_for() {
        let served = json!({"messages": [{"from_me": false}]});
        let mut page = served.clone();
        settle_list(&mut page, "results").unwrap();
        assert_eq!(page, served, "the wrong key changes nothing");
        settle_list(&mut page, "messages").unwrap();
        assert_eq!(page, json!({"messages": [{}]}));
    }

    #[test]
    fn a_detail_is_settled_like_a_hit() {
        let mut sent = json!({"id": "7", "from_me": true});
        settle_detail(&mut sent).unwrap();
        assert_eq!(sent, json!({"id": "7", "from_me": true}));
        let mut received = json!({"id": "7", "from_me": false});
        settle_detail(&mut received).unwrap();
        assert_eq!(received, json!({"id": "7"}));
    }
}
