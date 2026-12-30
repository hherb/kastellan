//! `from_me` on what the three message tools return (see [`crate::own`]):
//! localmail's own flag is passed on when it is `true`, no other request is
//! made for it, and a message without the flag fails the call.

use super::*;
use crate::own::FROM_ME_KEY;

/// One sent and one received message, as localmail serves them since
/// `api_minor` 9. The sent one's sender is spelled another way than the
/// account's address (Gmail ignores the dots), which only localmail resolves.
const TWO_MESSAGES: &str = r#"[
    {"message_id":"4946","account":{"id":"1","name":null},"subject":"Invoice XT-86857 for Kestrel Tiling",
     "from":{"address":"dorianashcombe@gmail.com","name":"Dorian Ashcombe"},"from_me":true},
    {"message_id":"4067","account":{"id":"1","name":null},"subject":"Invoice WV-31490 from Juniper Glazing",
     "from":{"address":"accounts@juniper.example.com","name":"Juniper Glazing"},"from_me":false}
]"#;

/// The same page as an older localmail serves it: no flag on any row.
const TWO_UNFLAGGED: &str = r#"[
    {"message_id":"4946","account":{"id":"1","name":null},"from":{"address":"dorian@example.com","name":null}},
    {"message_id":"4067","account":{"id":"1","name":null},"from":{"address":"a@b.example","name":null}}
]"#;

/// A localmail that serves `rows` to a search (`results`) and to a listing
/// (`messages`), and panics on any other request: the flag must cost none.
struct MailboxFake(&'static str);

impl MailboxFake {
    fn page(&self, key: &str) -> RawResponse {
        json_resp(format!(r#"{{"{key}":{},"next_cursor":null}}"#, self.0).as_bytes())
    }
}

impl HttpGet for MailboxFake {
    fn get(&self, _: &Url) -> Result<RawResponse, String> { unreachable!() }
    fn transport_kind(&self) -> &'static str { "fake" }
    fn get_authed(&self, url: &Url, _b: &str, _m: usize) -> Result<RawResponse, String> {
        assert_eq!(url.path(), "/v1/messages", "no other request is made for the flag");
        Ok(self.page("messages"))
    }
    fn post_authed(&self, url: &Url, _: &str, _: &str, _: &[u8], _m: usize) -> Result<RawResponse, String> {
        assert_eq!(url.path(), "/v1/search");
        Ok(self.page("results"))
    }
}

/// The two tools that return a list, with the key their list is under.
const LIST_TOOLS: [(&str, &str); 2] = [("mail.search", "results"), ("mail.list_messages", "messages")];

fn params(method: &str) -> serde_json::Value {
    if method == "mail.search" { serde_json::json!({"query": "invoice"}) } else { serde_json::json!({}) }
}

#[test]
fn a_search_and_a_listing_pass_on_the_mark_of_the_sent_message_and_no_other() {
    for (method, key) in LIST_TOOLS {
        let mut h = MailHandler::with_client(client_with(Box::new(MailboxFake(TWO_MESSAGES))));
        let out = h.call(method, params(method)).unwrap();
        let hits = out[key].as_array().unwrap();
        assert_eq!(hits[0][FROM_ME_KEY], serde_json::json!(true), "{method}: the sent one");
        assert!(hits[1].get(FROM_ME_KEY).is_none(), "{method}: the received one carries no key, not a `false`");
        assert_eq!(hits[0]["message_id"], "4946", "{method}: ids are never touched");
    }
}

#[test]
fn an_empty_page_is_served_as_it_is() {
    for (method, key) in LIST_TOOLS {
        let mut h = MailHandler::with_client(client_with(Box::new(MailboxFake("[]"))));
        let out = h.call(method, params(method)).unwrap();
        assert_eq!(out[key], serde_json::json!([]), "{method}");
    }
}

/// A page passed on without the flag would read as "the user sent none of
/// these". `mail.list_messages` has no version gate, so this refusal is what
/// an older localmail meets there, and it names the repair.
#[test]
fn a_page_without_the_flag_fails_the_call_and_names_the_upgrade() {
    for (method, _) in LIST_TOOLS {
        let mut h = MailHandler::with_client(client_with(Box::new(MailboxFake(TWO_UNFLAGGED))));
        let err = h.call(method, params(method)).unwrap_err();
        assert_eq!(err.code, codes::OPERATION_FAILED, "{method}: {}", err.message);
        assert!(err.message.contains("upgrade localmail"), "{method}: {}", err.message);
        assert!(err.message.contains(FROM_ME_KEY), "{method}: {}", err.message);
    }
}

/// `filters.from_me` reaches localmail as the planner wrote it, `false`
/// included: a falsy value must not be taken for an absent one. So does a
/// string, which localmail refuses by name: dropped here, the search would run
/// unfiltered and say nothing.
#[test]
fn the_from_me_filter_reaches_localmail_as_written() {
    struct FilterFake(serde_json::Value);
    impl HttpGet for FilterFake {
        fn get(&self, _: &Url) -> Result<RawResponse, String> { unreachable!() }
        fn transport_kind(&self) -> &'static str { "fake" }
        fn post_authed(&self, _: &Url, _: &str, _: &str, body: &[u8], _m: usize) -> Result<RawResponse, String> {
            let sent: serde_json::Value = serde_json::from_slice(body).unwrap();
            assert_eq!(sent["filters"], serde_json::json!({"from_me": self.0}));
            Ok(json_resp(br#"{"results":[],"next_cursor":null}"#))
        }
    }
    for wanted in [serde_json::json!(true), serde_json::json!(false), serde_json::json!("false")] {
        let mut h = MailHandler::with_client(client_with(Box::new(FilterFake(wanted.clone()))));
        h.call("mail.search", serde_json::json!({"query": "invoice", "filters": {"from_me": wanted}})).unwrap();
    }
}

/// Serves one message detail, and panics on any other request.
struct DetailFake(&'static [u8]);
impl HttpGet for DetailFake {
    fn get(&self, _: &Url) -> Result<RawResponse, String> { unreachable!() }
    fn transport_kind(&self) -> &'static str { "fake" }
    fn get_authed(&self, url: &Url, _b: &str, _m: usize) -> Result<RawResponse, String> {
        assert_eq!(url.path(), "/v1/messages/5", "a detail needs no other request");
        Ok(json_resp(self.0))
    }
}

#[test]
fn a_message_detail_keeps_the_mark_only_when_the_user_sent_it() {
    let detail = |body: &'static [u8]| {
        let mut h = MailHandler::with_client(client_with(Box::new(DetailFake(body))));
        h.call("mail.get_message", serde_json::json!({"message_id": 5}))
    };
    let sent = detail(br#"{"id":"5","from_me":true,"attachments":[]}"#).unwrap();
    assert_eq!(sent[FROM_ME_KEY], serde_json::json!(true));

    // No tool output in the message: the code scanner takes everything `call`
    // returns for mail content and flags printing it (see `tests/mod.rs`).
    let received = detail(br#"{"id":"5","from_me":false,"attachments":[]}"#).unwrap();
    assert!(received.get(FROM_ME_KEY).is_none(), "a received message carries no key");

    let err = detail(br#"{"id":"5","attachments":[]}"#).unwrap_err();
    assert_eq!(err.code, codes::OPERATION_FAILED);
    assert!(err.message.contains("upgrade localmail"), "{}", err.message);
}
