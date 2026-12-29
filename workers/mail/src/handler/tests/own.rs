//! `from_me` on what the three message tools return (see [`crate::own`]):
//! which request each makes for it, and what a failure of that request does.

use super::*;
use crate::own::FROM_ME_KEY;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

/// One sent and one received message of account 1, as a search hit or a
/// listed message carries them.
const TWO_MESSAGES: &str = r#"[
    {"message_id":"4946","account":{"id":"1","name":null},"subject":"Invoice XT-86857 for Kestrel Tiling",
     "from":{"address":"dorian@example.com","name":"Dorian Ashcombe"}},
    {"message_id":"4067","account":{"id":"1","name":null},"subject":"Invoice WV-31490 from Juniper Glazing",
     "from":{"address":"accounts@juniper.example.com","name":"Juniper Glazing"}}
]"#;

/// What the account list answers.
enum Accounts {
    /// The list, with account 1 at `dorian@example.com`.
    Listed,
    /// An HTTP status and no list.
    Status(u16),
    /// A body of another shape than a list.
    NotAList,
}

/// A localmail that serves [`TWO_MESSAGES`] to a search (`results`) and to a
/// listing (`messages`), or an empty page of either, and counts how often the
/// account list was asked for.
struct MailboxFake {
    accounts: Accounts,
    empty: bool,
    asked: Arc<AtomicUsize>,
}

impl MailboxFake {
    fn new(accounts: Accounts) -> (Self, Arc<AtomicUsize>) {
        let asked = Arc::new(AtomicUsize::new(0));
        (Self { accounts, empty: false, asked: asked.clone() }, asked)
    }

    fn page(&self, key: &str) -> RawResponse {
        let list = if self.empty { "[]" } else { TWO_MESSAGES };
        json_resp(format!(r#"{{"{key}":{list},"next_cursor":null}}"#).as_bytes())
    }
}

impl HttpGet for MailboxFake {
    fn get(&self, _: &Url) -> Result<RawResponse, String> { unreachable!() }
    fn transport_kind(&self) -> &'static str { "fake" }
    fn get_authed(&self, url: &Url, _b: &str, _m: usize) -> Result<RawResponse, String> {
        match url.path() {
            "/v1/messages" => Ok(self.page("messages")),
            "/v1/accounts" => {
                self.asked.fetch_add(1, Ordering::SeqCst);
                Ok(match self.accounts {
                    Accounts::Listed => json_resp(br#"[{"id":"1","name":"private","address":"Dorian@Example.com"}]"#),
                    Accounts::Status(status) => RawResponse {
                        status,
                        location: None,
                        content_type: "application/problem+json".into(),
                        body: br#"{"detail":"no"}"#.to_vec(),
                    },
                    Accounts::NotAList => json_resp(br#"{"accounts":[]}"#),
                })
            }
            other => panic!("unexpected GET {other}"),
        }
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
fn a_search_and_a_listing_mark_the_message_the_user_sent_and_no_other() {
    for (method, key) in LIST_TOOLS {
        let (fake, asked) = MailboxFake::new(Accounts::Listed);
        let mut h = MailHandler::with_client(client_with(Box::new(fake)));
        let out = h.call(method, params(method)).unwrap();
        let hits = out[key].as_array().unwrap();
        assert_eq!(hits[0][FROM_ME_KEY], serde_json::json!(true), "{method}: the sent one");
        assert!(hits[1].get(FROM_ME_KEY).is_none(), "{method}: the received one gains no key");
        assert_eq!(hits[0]["message_id"], "4946", "{method}: ids are never touched");
        assert_eq!(asked.load(Ordering::SeqCst), 1, "{method}: the account list is asked for once");
    }
}

/// An empty page has nothing to mark, so it costs no second request.
#[test]
fn a_page_without_messages_does_not_ask_for_the_account_list() {
    for (method, key) in LIST_TOOLS {
        let (mut fake, asked) = MailboxFake::new(Accounts::Listed);
        fake.empty = true;
        let mut h = MailHandler::with_client(client_with(Box::new(fake)));
        let out = h.call(method, params(method)).unwrap();
        assert_eq!(out[key], serde_json::json!([]), "{method}");
        assert_eq!(asked.load(Ordering::SeqCst), 0, "{method}");
    }
}

/// A page whose messages could not be marked would read as "the user sent
/// none of these", which is the fault this key is there to end. So the call
/// fails, with the error any other localmail request of that kind gives.
#[test]
fn an_account_list_that_cannot_be_read_fails_the_call_instead_of_marking_nothing() {
    let cases = [
        (Accounts::Status(500), codes::OPERATION_FAILED, "localmail 500"),
        (Accounts::Status(403), codes::UPSTREAM_AUTH_FAILED, "localmail"),
        (Accounts::NotAList, codes::OPERATION_FAILED, "service fault"),
    ];
    for (accounts, code, words) in cases {
        for (method, _) in LIST_TOOLS {
            let (fake, _) = MailboxFake::new(match accounts {
                Accounts::Status(s) => Accounts::Status(s),
                Accounts::NotAList => Accounts::NotAList,
                Accounts::Listed => unreachable!(),
            });
            let mut h = MailHandler::with_client(client_with(Box::new(fake)));
            let err = h.call(method, params(method)).unwrap_err();
            assert_eq!(err.code, code, "{method}: {}", err.message);
            assert!(err.message.contains(words), "{method}: {}", err.message);
        }
    }
}

/// A message detail carries its account's address, so it is marked from the
/// one response: the fake panics on any request but the message's.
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
fn a_message_detail_is_marked_from_its_own_account_without_another_request() {
    let sent = br#"{"id":"5","from":{"address":"dorian@example.com","name":"Dorian Ashcombe"},"to":[{"address":"accounts@kestrel.example.com","name":null}],"account":{"id":"1","name":"private","address":"dorian@example.com"},"attachments":[]}"#;
    let mut h = MailHandler::with_client(client_with(Box::new(DetailFake(sent))));
    let out = h.call("mail.get_message", serde_json::json!({"message_id": 5})).unwrap();
    assert_eq!(out[FROM_ME_KEY], serde_json::json!(true));

    let received = br#"{"id":"5","from":{"address":"accounts@juniper.example.com","name":"Juniper Glazing"},"to":[{"address":"dorian@example.com","name":null}],"account":{"id":"1","name":"private","address":"dorian@example.com"},"attachments":[]}"#;
    let mut h = MailHandler::with_client(client_with(Box::new(DetailFake(received))));
    let out = h.call("mail.get_message", serde_json::json!({"message_id": 5})).unwrap();
    // No tool output in the message: the code scanner takes everything `call`
    // returns for mail content and flags printing it (see `tests/mod.rs`).
    assert!(out.get(FROM_ME_KEY).is_none(), "a received message gains no key");
}
