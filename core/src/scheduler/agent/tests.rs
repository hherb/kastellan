//! Unit tests for [`super`] — what an [`AgentError`] says about the failed
//! completion it carries.

use super::*;

/// The failed-call row reads its cost through `completion()`. Pinned here
/// without Postgres: the row-level checks need a cluster.
#[test]
fn only_a_decode_failure_carries_its_completion() {
    let usage = kastellan_llm_router::CompletionStats {
        completion_tokens: Some(48),
        ..Default::default()
    };
    let decode = AgentError::Decode { detail: "EOF".into(), raw: "prose".into(), usage, latency_ms: 18_976 };
    let (got, latency_ms, raw) = decode.completion().expect("a decode failure has a completion");
    assert_eq!(got.completion_tokens, Some(48));
    assert_eq!(latency_ms, 18_976);
    assert_eq!(raw, "prose");
    assert!(AgentError::PromptMissing("p".into()).completion().is_none());
}

/// #923: only an answer with nothing in it is worth a plain retry; a
/// non-JSON answer would most likely come back non-JSON again.
#[test]
fn only_a_blank_decode_failure_is_an_empty_completion() {
    let decode = |raw: &str| AgentError::Decode {
        detail: "d".into(),
        raw: raw.into(),
        usage: Default::default(),
        latency_ms: 0,
    };
    assert!(decode("").is_empty_completion());
    assert!(decode(" \n\t").is_empty_completion());
    assert!(decode("\u{200B}").is_empty_completion(), "issue 1077: a zero-width space says nothing");
    assert!(!decode("Sure! Here is the plan").is_empty_completion());
    assert!(!decode("{").is_empty_completion());
    assert!(!AgentError::PromptMissing("p".into()).is_empty_completion());
    // Out of room is not transient: the same request runs out again.
    let out_of_room = |finish_reason: Option<&str>| AgentError::Decode {
        detail: "d".into(),
        raw: String::new(),
        usage: kastellan_llm_router::CompletionStats {
            finish_reason: finish_reason.map(Into::into),
            ..Default::default()
        },
        latency_ms: 0,
    };
    assert!(!out_of_room(Some("length")).is_empty_completion());
    assert!(out_of_room(Some("stop")).is_empty_completion());
}

/// #945: what qualifies for the re-ask. The live failures were prose with no
/// `{` at all; malformed JSON qualifies too. A blank answer is #923's (a plain
/// retry), and `length` means the reply was cut off, which re-asking repeats.
#[test]
fn only_a_complete_non_blank_decode_failure_is_a_non_plan_answer() {
    let decode = |raw: &str, finish_reason: Option<&str>| AgentError::Decode {
        detail: "d".into(),
        raw: raw.into(),
        usage: kastellan_llm_router::CompletionStats {
            finish_reason: finish_reason.map(Into::into),
            ..Default::default()
        },
        latency_ms: 0,
    };
    let prose = "Based on your emails, the following payments are overdue:";
    assert_eq!(decode(prose, Some("stop")).non_plan_answer(), Some(prose));
    assert_eq!(decode("{\"steps\": [}", None).non_plan_answer(), Some("{\"steps\": [}"));
    assert_eq!(decode(" \n", Some("stop")).non_plan_answer(), None);
    assert_eq!(decode("\u{FEFF}", Some("stop")).non_plan_answer(), None, "issue 1077: nothing to show back");
    assert_eq!(decode(prose, Some("length")).non_plan_answer(), None);
    assert_eq!(AgentError::PromptMissing("p".into()).non_plan_answer(), None);
}

/// #1047: a thinking turn that spent its whole `max_tokens` thinking says
/// nothing and ends on `length`. Only that shape is re-asked with thinking
/// suppressed: a reply cut off mid-text was not a thinking runaway.
#[test]
fn only_a_blank_length_decode_failure_is_cut_off_blank() {
    let decode = |raw: &str, finish_reason: Option<&str>| AgentError::Decode {
        detail: "d".into(),
        raw: raw.into(),
        usage: kastellan_llm_router::CompletionStats {
            finish_reason: finish_reason.map(Into::into),
            ..Default::default()
        },
        latency_ms: 0,
    };
    assert!(decode("", Some("length")).is_blank_cut_off());
    assert!(decode(" \n", Some("length")).is_blank_cut_off());
    assert!(decode("\u{200B}", Some("length")).is_blank_cut_off());
    assert!(!decode("{\"steps\": [", Some("length")).is_blank_cut_off(), "cut off mid-reply");
    assert!(!decode("", Some("stop")).is_blank_cut_off(), "#923's empty completion");
    assert!(!decode("", None).is_blank_cut_off());
    assert!(!AgentError::PromptMissing("p".into()).is_blank_cut_off());
}

/// #926 and issue 1074: a response with nothing to read says what it held
/// instead, and that sentence (after `plan decode failed: `) is the failed
/// row's `error`. A blank reply with nothing beside it is still the loop's
/// plain empty answer.
#[test]
fn a_response_with_no_text_names_what_came_instead() {
    let choice = |message: serde_json::Value| -> kastellan_llm_router::messages::ChatChoice {
        serde_json::from_value(serde_json::json!({"message": message, "finish_reason": "stop"})).unwrap()
    };
    assert_eq!(reply_text(None), Err("the backend returned no choices".to_string()));
    let refused = choice(serde_json::json!({"role": "assistant", "content": null, "refusal": "I can't help with that"}));
    assert_eq!(reply_text(Some(&refused)), Err("the backend sent no text, but `refusal`: I can't help with that".to_string()));
    let called = choice(serde_json::json!({"role": "assistant", "content": null, "tool_calls": [{"id": "c1"}]}));
    assert_eq!(reply_text(Some(&called)), Err("the backend sent no text, but `tool_calls`: [{\"id\":\"c1\"}]".to_string()));
    let blank = choice(serde_json::json!({"role": "assistant", "content": null}));
    assert_eq!(reply_text(Some(&blank)), Ok(String::new()));
    let said = choice(serde_json::json!({"role": "assistant", "content": "{\"answer\": \"x\"}", "refusal": "ignored"}));
    assert_eq!(reply_text(Some(&said)), Ok("{\"answer\": \"x\"}".to_string()));
    // Issue 1077: a zero-width content does not hide the refusal beside it.
    let hidden = choice(serde_json::json!({"role": "assistant", "content": "\u{200B}", "refusal": "no"}));
    assert_eq!(reply_text(Some(&hidden)), Err("the backend sent no text, but `refusal`: no".to_string()));
}

/// Issue 1076: a refusal, or a tool call sent unasked, is an answer of a
/// kind, not a blank that may be transient. The error names the key, and it
/// is not an empty completion, so the same request is not sent again. A
/// response with no choices at all still is one (#926).
#[test]
fn a_reply_with_a_key_in_place_of_text_is_not_an_empty_completion() {
    let decode = |detail: String| AgentError::Decode { detail, raw: String::new(), usage: Default::default(), latency_ms: 0 };
    for key in ["refusal", "tool_calls"] {
        let e = decode(no_text_detail(key, "the `model`'s words"));
        assert_eq!(e.sent_instead_of_text(), Some(key));
        assert!(!e.is_empty_completion(), "{key}: not asked again");
    }
    let no_choices = decode(reply_text(None).unwrap_err());
    assert_eq!(no_choices.sent_instead_of_text(), None);
    assert!(no_choices.is_empty_completion());
    assert_eq!(decode("EOF while parsing".into()).sent_instead_of_text(), None);
    assert_eq!(AgentError::PromptMissing("p".into()).sent_instead_of_text(), None);
}

/// The daemon log holds the key's name, never the model's words: a
/// `reply_text` error is cut there wherever it sits in a longer text, and
/// every other text is whole.
#[test]
fn the_log_form_of_a_no_text_error_ends_at_the_keys_name() {
    let message = serde_json::json!({"role": "assistant", "content": null, "refusal": "the `secret` words\nline two"});
    let choice: kastellan_llm_router::messages::ChatChoice =
        serde_json::from_value(serde_json::json!({"message": message, "finish_reason": "stop"})).unwrap();
    let e = reply_text(Some(&choice)).unwrap_err();
    assert_eq!(for_log(&e), "the backend sent no text, but `refusal`");
    let detail = format!("It was asked again. [llm: plan decode failed: {e}]");
    assert_eq!(for_log(&detail), "It was asked again. [llm: plan decode failed: the backend sent no text, but `refusal`");
    for whole in ["plan decode failed: no `tick`", "the backend returned no choices", ""] {
        assert_eq!(for_log(whole), whole);
    }
}
