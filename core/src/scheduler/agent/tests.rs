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
    assert!(!decode("{\"steps\": [", Some("length")).is_blank_cut_off(), "cut off mid-reply");
    assert!(!decode("", Some("stop")).is_blank_cut_off(), "#923's empty completion");
    assert!(!decode("", None).is_blank_cut_off());
    assert!(!AgentError::PromptMissing("p".into()).is_blank_cut_off());
}

/// #926 and issue 1074: a response with nothing to read says what it held
/// instead, and that sentence is the failed row's `error`. A blank reply
/// with nothing beside it is still the loop's plain empty answer.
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
}

/// Issue 1074: the refusal's error is still an empty completion, so the
/// turn is asked again once as before; only its words are new.
#[test]
fn a_refusal_is_still_an_empty_completion() {
    let detail = "the backend sent no text, but `refusal`: no".to_string();
    let e = AgentError::Decode { detail, raw: String::new(), usage: Default::default(), latency_ms: 0 };
    assert!(e.is_empty_completion());
    assert_eq!(e.to_string(), "plan decode failed: the backend sent no text, but `refusal`: no");
}
