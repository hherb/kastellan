use serde_json::json;

use super::*;

fn fields() -> Vec<String> {
    vec!["a".into()]
}

fn yes(a: serde_json::Value) -> Option<SortReply> {
    Some(SortReply::Yes([("a".to_string(), a)].into_iter().collect()))
}

/// The parts every call shares lead, as in the message for one item, so a
/// backend that keeps a prompt's prefix can use it again (#943); each item
/// carries the number its decision is to name.
#[test]
fn the_message_numbers_its_items_after_the_shared_parts() {
    let (one, two) = (vec![json!({"s": "x"})], vec![json!({"s": "y"}), json!({"text": "read"})]);
    let msg = batch_message("an invoice", &fields(), Some("Tuesday"), &[&one, &two]);
    let at = |key: &str| msg.find(key).unwrap_or_else(|| panic!("{key} in {msg}"));
    assert!(at("\"keep_if\"") < at("\"fields\"") && at("\"fields\"") < at("\"now\"") && at("\"now\"") < at("\"items\""), "{msg}");
    let v: serde_json::Value = serde_json::from_str(&msg).expect("valid JSON");
    assert_eq!(v["items"], json!([{"n": 1, "item": [{"s": "x"}]}, {"n": 2, "item": [{"s": "y"}, {"text": "read"}]}]));
    assert!(!batch_message("an invoice", &fields(), None, &[&one]).contains("\"now\""));
}

#[test]
fn each_decision_lands_on_the_item_it_names_whatever_the_order() {
    let raw = r#"{"decisions": [{"n": 3, "keep": true, "fields": {"a": 7, "zz": 1}}, {"n": 1, "keep": false}, {"n": 2, "keep": true}]}"#;
    assert_eq!(parse_batch_reply(raw, &fields(), 3), vec![Some(SortReply::No), yes(json!(null)), yes(json!(7))]);
    let fenced = format!("```json\n{raw}\n```");
    assert_eq!(parse_batch_reply(&fenced, &fields(), 3), parse_batch_reply(raw, &fields(), 3));
}

/// An item with no decision of its own is `None`, so that it is asked about
/// alone: never taken for a "no".
#[test]
fn an_item_left_out_or_garbled_has_no_decision() {
    let raw = r#"{"decisions": [{"n": 1, "keep": false}, {"n": 2, "keep": "yes"}, {"n": 3, "keep": true, "fields": [1]}, 5]}"#;
    assert_eq!(parse_batch_reply(raw, &fields(), 4), vec![Some(SortReply::No), None, None, None]);
}

/// Two decisions for one item contradict each other, or one of them was
/// meant for a neighbour: neither is taken.
#[test]
fn an_item_decided_twice_has_no_decision() {
    let raw = r#"{"decisions": [{"n": 1, "keep": false}, {"n": 2, "keep": false}, {"n": 2, "keep": false}, {"n": 2, "keep": false}]}"#;
    assert_eq!(parse_batch_reply(raw, &fields(), 2), vec![Some(SortReply::No), None]);
}

/// A number no item has means the model counted differently, so the other
/// numbers may be off by one too: no decision of that reply is taken.
#[test]
fn a_reply_that_names_an_item_not_sent_decides_nothing() {
    for n in ["0", "3", "-1", "1.5", "\"2\"", "null"] {
        let raw = format!(r#"{{"decisions": [{{"n": 1, "keep": false}}, {{"n": {n}, "keep": true}}]}}"#);
        assert_eq!(parse_batch_reply(&raw, &fields(), 2), vec![None, None], "{n}");
    }
}

#[test]
fn a_reply_with_no_list_of_decisions_decides_nothing() {
    for raw in ["", "no", "{}", r#"{"keep": false}"#, r#"{"decisions": {"n": 1, "keep": false}}"#, r#"[{"n": 1, "keep": false}]"#] {
        assert_eq!(parse_batch_reply(raw, &fields(), 2), vec![None, None], "{raw:?}");
    }
}

/// A group ends at the operator's number of items, or with the item that
/// takes it to [`GROUP_BYTES`]: long mails go with fewer neighbours, and a
/// group is never empty.
#[test]
fn a_group_is_full_by_count_or_by_size() {
    assert!(!group_is_full(1, 10, 8));
    assert!(!group_is_full(7, GROUP_BYTES - 1, 8));
    assert!(group_is_full(8, 10, 8), "the operator's number");
    assert!(group_is_full(2, GROUP_BYTES, 8), "its size");
    assert!(group_is_full(1, 10, 1), "one item per call");
}
