//! Unit tests for [`super`] — the OpenAI-compatible wire types.
//!
//! Moved verbatim (de-indented one level) from the inline `mod tests`
//! block at the tail of `messages.rs`.

use super::*;
use serde_json::json;

#[test]
fn chat_role_serializes_as_lowercase() {
    // Wire-shape pin: any change here rotates the contract with
    // every OpenAI-compatible backend on the planet.
    assert_eq!(serde_json::to_string(&ChatRole::System).unwrap(), "\"system\"");
    assert_eq!(serde_json::to_string(&ChatRole::User).unwrap(), "\"user\"");
    assert_eq!(serde_json::to_string(&ChatRole::Assistant).unwrap(), "\"assistant\"");
    assert_eq!(serde_json::to_string(&ChatRole::Tool).unwrap(), "\"tool\"");
}

#[test]
fn chat_role_rejects_unknown_string() {
    // Closed enum: deserialising "developer" must fail rather than
    // silently fall back. If we ever add Developer as a role this
    // test will fail at the right moment.
    let err = serde_json::from_str::<ChatRole>("\"developer\"").unwrap_err();
    let msg = err.to_string();
    assert!(msg.contains("unknown variant"), "expected 'unknown variant' in {msg:?}");
}

#[test]
fn chat_message_constructors_set_the_right_role() {
    assert_eq!(ChatMessage::system("hi").role, ChatRole::System);
    assert_eq!(ChatMessage::user("hi").role, ChatRole::User);
    assert_eq!(ChatMessage::assistant("hi").role, ChatRole::Assistant);
}

#[test]
fn chat_request_omits_none_fields_on_the_wire() {
    // Some local backends (older llama.cpp builds especially) reject
    // requests that include explicit nulls. The
    // `skip_serializing_if = Option::is_none` pin guards against a
    // refactor that drops it.
    let req = ChatRequest::new("local-model", vec![ChatMessage::user("hi")]);
    let s = serde_json::to_string(&req).unwrap();
    assert!(!s.contains("max_tokens"), "max_tokens leaked: {s}");
    assert!(!s.contains("temperature"), "temperature leaked: {s}");
    assert!(s.contains("\"model\":\"local-model\""), "model missing in {s}");
}

#[test]
fn chat_request_includes_optional_fields_when_set() {
    let req = ChatRequest {
        model: "m".into(),
        messages: vec![ChatMessage::user("hi")],
        max_tokens: Some(42),
        temperature: Some(0.7),
        chat_template_kwargs: None,
        reasoning_effort: None,
        thinking: Default::default(),
        logprobs: None,
        top_logprobs: None,
        timeout: None,
    };
    let s = serde_json::to_string(&req).unwrap();
    assert!(s.contains("\"max_tokens\":42"), "max_tokens missing: {s}");
    assert!(s.contains("\"temperature\":0.7"), "temperature missing: {s}");
}

/// An untouched request must stay byte-identical on the wire — a
/// backend that has never heard of `chat_template_kwargs` must not
/// start seeing it just because the field exists in the struct.
#[test]
fn chat_template_kwargs_is_absent_unless_asked_for() {
    let req = ChatRequest::new("m", vec![ChatMessage::user("hi")]);
    let s = serde_json::to_string(&req).unwrap();
    assert!(
        !s.contains("chat_template_kwargs"),
        "chat_template_kwargs leaked into an untouched request: {s}"
    );
}

/// The exact wire shape both Ollama and vLLM look for. Pinned
/// because a typo here fails silently: the backend ignores the
/// unknown key and the model thinks anyway.
#[test]
fn without_thinking_emits_the_enable_thinking_false_kwarg() {
    let req =
        ChatRequest::new("m", vec![ChatMessage::user("hi")]).without_thinking();
    let v: serde_json::Value =
        serde_json::from_str(&serde_json::to_string(&req).unwrap()).unwrap();
    assert_eq!(
        v["chat_template_kwargs"]["enable_thinking"],
        serde_json::Value::Bool(false),
        "unexpected wire shape: {v}"
    );
}

/// `without_thinking` must not disturb anything else the caller set.
#[test]
fn without_thinking_preserves_the_other_fields() {
    let req = ChatRequest {
        model: "m".into(),
        messages: vec![ChatMessage::user("hi")],
        max_tokens: Some(8192),
        temperature: Some(0.2),
        chat_template_kwargs: None,
        reasoning_effort: None,
        thinking: Default::default(),
        logprobs: None,
        top_logprobs: None,
        timeout: None,
    }
    .without_thinking();
    assert_eq!(req.model, "m");
    assert_eq!(req.max_tokens, Some(8192));
    assert_eq!(req.temperature, Some(0.2));
    assert_eq!(req.messages.len(), 1);
}

/// The prefix-cache block decodes when present, and its absence
/// stays absent rather than defaulting to zero.
///
/// The distinction is load-bearing: the guard probe must be able to
/// tell "this backend reports no cache" from "nothing was cached",
/// because only the second is a number it may divide by. Verbatim
/// shape from the DGX guard server, 2026-08-23.
#[test]
fn usage_decodes_prompt_tokens_details_and_tolerates_its_absence() {
    let with: Usage = serde_json::from_value(json!({
        "prompt_tokens": 810,
        "completion_tokens": 1,
        "total_tokens": 811,
        "prompt_tokens_details": {"cached_tokens": 809}
    }))
    .unwrap();
    assert_eq!(with.prompt_tokens, Some(810));
    assert_eq!(
        with.prompt_tokens_details.and_then(|d| d.cached_tokens),
        Some(809)
    );

    // A backend that reports `usage` but no cache block at all.
    let without: Usage = serde_json::from_value(json!({
        "prompt_tokens": 11, "completion_tokens": 3, "total_tokens": 14
    }))
    .unwrap();
    assert!(
        without.prompt_tokens_details.is_none(),
        "a missing block must stay None, not become Some(cached_tokens: 0)"
    );

    // Present but empty — llama.cpp omits `cached_tokens` on a
    // fully-cold request in some builds.
    let empty: Usage =
        serde_json::from_value(json!({"prompt_tokens": 810, "prompt_tokens_details": {}}))
            .unwrap();
    assert_eq!(
        empty.prompt_tokens_details.and_then(|d| d.cached_tokens),
        None
    );
}

#[test]
fn chat_response_decodes_canonical_openai_envelope() {
    // Hand-crafted to match what a vLLM 0.5+ server returns; the
    // `system_fingerprint` field is absent on purpose to prove
    // `serde(default)` fields tolerate missing keys.
    let raw = json!({
        "id": "chatcmpl-abc",
        "object": "chat.completion",
        "created": 1_700_000_000_u64,
        "model": "Qwen/Qwen2.5-7B-Instruct",
        "choices": [{
            "index": 0,
            "message": {"role": "assistant", "content": "hello back"},
            "finish_reason": "stop"
        }],
        "usage": {"prompt_tokens": 11, "completion_tokens": 3, "total_tokens": 14}
    });
    let resp: ChatResponse = serde_json::from_value(raw).unwrap();
    assert_eq!(resp.id.as_deref(), Some("chatcmpl-abc"));
    assert_eq!(resp.model.as_deref(), Some("Qwen/Qwen2.5-7B-Instruct"));
    assert_eq!(resp.choices.len(), 1);
    assert_eq!(resp.choices[0].message.role, ChatRole::Assistant);
    assert_eq!(resp.choices[0].message.content, "hello back");
    assert_eq!(resp.choices[0].finish_reason.as_deref(), Some("stop"));
    let usage = resp.usage.unwrap();
    assert_eq!(usage.prompt_tokens, Some(11));
    assert_eq!(usage.total_tokens, Some(14));
}

/// The planner path must stay byte-identical to what it sends today:
/// neither logprobs field may appear on a request nobody asked to
/// score. Same guarantee `chat_template_kwargs` carries, and the same
/// reason — a backend that has never heard of the field must not start
/// seeing it merely because the struct grew.
#[test]
fn logprobs_fields_are_absent_unless_asked_for() {
    let req = ChatRequest::new("m", vec![ChatMessage::user("hi")]);
    let s = serde_json::to_string(&req).unwrap();
    assert!(!s.contains("logprobs"), "logprobs leaked: {s}");
    assert!(!s.contains("top_logprobs"), "top_logprobs leaked: {s}");
}

/// The exact pair OpenAI-compatible backends look for. `logprobs` is a
/// bool and `top_logprobs` a count, and sending only the count is a 4xx
/// on vLLM — so the builder sets both or neither.
#[test]
fn with_logprobs_emits_the_openai_wire_shape() {
    let req =
        ChatRequest::new("m", vec![ChatMessage::user("hi")]).with_logprobs(20);
    let v: serde_json::Value =
        serde_json::from_str(&serde_json::to_string(&req).unwrap()).unwrap();
    assert_eq!(v["logprobs"], serde_json::Value::Bool(true), "shape: {v}");
    assert_eq!(v["top_logprobs"], serde_json::json!(20), "shape: {v}");
}

/// `with_logprobs` must not disturb anything else the caller set —
/// notably `chat_template_kwargs`, which the local leg stamps on
/// unconditionally.
#[test]
fn with_logprobs_preserves_the_other_fields() {
    let req = ChatRequest::new("m", vec![ChatMessage::user("hi")])
        .without_thinking()
        .with_logprobs(5);
    assert_eq!(req.model, "m");
    assert_eq!(req.messages.len(), 1);
    assert!(req.chat_template_kwargs.is_some());
    assert_eq!(req.top_logprobs, Some(5));
}

/// Decoded from a real response measured against DGX Ollama 0.22.0 on
/// 2026-08-16 (`/v1/chat/completions`, `top_logprobs: 5`) rather than
/// reconstructed by hand — a fixture written from what we believe the
/// shape to be pins our belief, not the wire ([[#566's lesson]]).
#[test]
fn chat_response_decodes_the_logprobs_envelope() {
    let raw = json!({
        "id": "chatcmpl-800",
        "model": "gemma4:26b-a4b-it-q8_0-ctx64k",
        "choices": [{
            "index": 0,
            "message": {"role": "assistant", "content": ""},
            "finish_reason": "length",
            "logprobs": {"content": [{
                "token": "yes",
                "logprob": -0.000000004074,
                "bytes": [121, 101, 115],
                "top_logprobs": [
                    {"token": "yes", "logprob": -0.000000004074, "bytes": [121, 101, 115]},
                    {"token": "no",  "logprob": -20.2255,        "bytes": [110, 111]}
                ]
            }]}
        }],
        "usage": {"prompt_tokens": 28, "completion_tokens": 1, "total_tokens": 29}
    });
    let resp: ChatResponse = serde_json::from_value(raw).unwrap();
    let lp = resp.choices[0].logprobs.as_ref().expect("logprobs decoded");
    assert_eq!(lp.content.len(), 1);
    assert_eq!(lp.content[0].token, "yes");
    assert_eq!(lp.content[0].top_logprobs.len(), 2);
    assert_eq!(lp.content[0].top_logprobs[1].token, "no");
    assert_eq!(
        lp.content[0].top_logprobs[0].bytes.as_deref(),
        Some([121u8, 101, 115].as_slice())
    );
}

/// Every backend that returns no logprobs — which is every call the
/// planner makes — must keep decoding exactly as before.
#[test]
fn chat_response_without_logprobs_decodes_with_none() {
    let raw = json!({
        "model": "m",
        "choices": [{"message": {"role": "assistant", "content": "ok"}}]
    });
    let resp: ChatResponse = serde_json::from_value(raw).unwrap();
    assert!(resp.choices[0].logprobs.is_none());
}

#[test]
fn chat_response_decodes_minimal_ollama_envelope() {
    // Ollama's OpenAI-compat front door omits `usage` entirely when
    // the underlying GGUF runtime didn't surface it. This test pins
    // that the decoder accepts the absence rather than failing.
    let raw = json!({
        "model": "llama3.2:3b",
        "choices": [{
            "message": {"role": "assistant", "content": "ok"}
        }]
    });
    let resp: ChatResponse = serde_json::from_value(raw).unwrap();
    assert!(resp.id.is_none());
    assert!(resp.usage.is_none());
    assert!(resp.choices[0].finish_reason.is_none());
    assert_eq!(resp.choices[0].index, 0);
}

// ── #773 / #774: reasoning, reasoning_effort, usage details ───────────────

/// Both spellings of the reasoning field decode, and a body carrying BOTH
/// must still decode — a serde `alias` would make it a duplicate-field
/// error and fail every planning call on such a backend.
#[test]
fn reasoning_decodes_under_either_key_and_under_both() {
    for (body, want) in [
        (json!({"role": "assistant", "content": "x", "reasoning": "r1"}), "r1"),
        (json!({"role": "assistant", "content": "x", "reasoning_content": "r2"}), "r2"),
        (
            json!({"role": "assistant", "content": "x", "reasoning": "r1", "reasoning_content": "r2"}),
            "r1",
        ),
        // An empty `reasoning` must not hide a populated legacy field.
        (json!({"role": "assistant", "content": "x", "reasoning": "", "reasoning_content": "r2"}), "r2"),
    ] {
        let m: ChatMessage = serde_json::from_value(body.clone()).expect("decodes");
        assert_eq!(m.reasoning_text(), Some(want), "for {body}");
    }
    let plain: ChatMessage =
        serde_json::from_value(json!({"role": "assistant", "content": "x"})).unwrap();
    assert_eq!(plain.reasoning_text(), None);
}

/// Reasoning is read, never written: a decoded message handed back in a
/// request must not replay the model's private reasoning to it.
#[test]
fn reasoning_is_never_serialised() {
    let mut m = ChatMessage::assistant("x");
    m.reasoning = Some("private".into());
    m.reasoning_content = Some("private".into());
    let s = serde_json::to_string(&m).unwrap();
    assert!(!s.contains("private") && !s.contains("reasoning"), "{s}");
}

#[test]
fn reasoning_effort_is_absent_unless_set_and_thinking_policy_never_serialises() {
    use crate::thinking::ThinkingPolicy;
    let req = ChatRequest::new("m", vec![ChatMessage::user("hi")])
        .with_thinking(ThinkingPolicy::Suppress);
    assert_eq!(req.thinking, ThinkingPolicy::Suppress);
    let s = serde_json::to_string(&req).unwrap();
    assert!(!s.contains("reasoning_effort"), "{s}");
    assert!(!s.contains("thinking"), "the policy is for the router, not the wire: {s}");

    let mut req = ChatRequest::new("m", vec![ChatMessage::user("hi")]);
    req.reasoning_effort = Some("none".into());
    let v = serde_json::to_value(&req).unwrap();
    assert_eq!(v["reasoning_effort"], "none");
}

/// Ollama's real shape (captured on the DGX 2026-09-27) and an
/// OpenAI-style one with a reasoning-token count both decode.
#[test]
fn response_decodes_fingerprint_reasoning_and_reasoning_tokens() {
    let ollama = json!({
        "id": "chatcmpl-928", "object": "chat.completion", "created": 1790484544,
        "model": "gemma4:26b-a4b-it-q8_0-ctx64k", "system_fingerprint": "fp_ollama",
        "choices": [{"index": 0, "message": {"role": "assistant", "content": "391",
            "reasoning": "17*23 = 391"}, "finish_reason": "stop"}],
        "usage": {"prompt_tokens": 31, "completion_tokens": 283, "total_tokens": 314}
    });
    let r: ChatResponse = serde_json::from_value(ollama).unwrap();
    assert_eq!(r.system_fingerprint.as_deref(), Some("fp_ollama"));
    assert_eq!(r.choices[0].message.reasoning_text(), Some("17*23 = 391"));
    assert_eq!(r.usage.as_ref().unwrap().completion_tokens_details, None);

    let openai = json!({
        "choices": [{"message": {"role": "assistant", "content": "ok"}}],
        "usage": {"prompt_tokens": 10, "completion_tokens": 50,
            "completion_tokens_details": {"reasoning_tokens": 42}}
    });
    let r: ChatResponse = serde_json::from_value(openai).unwrap();
    assert_eq!(
        r.usage.unwrap().completion_tokens_details.unwrap().reasoning_tokens,
        Some(42)
    );
}

/// #939: `"content": null` and a missing `content` both mean "the model sent
/// no text" (OpenAI-compatible backends send either when all output went to
/// reasoning, and beside a refusal or a tool call). Both read as `""`, so
/// one response does not fail to decode.
#[test]
fn a_null_or_missing_content_reads_as_empty() {
    for wire in [json!({"role": "assistant", "content": null}), json!({"role": "assistant"})] {
        let m: ChatMessage = serde_json::from_value(wire.clone()).unwrap_or_else(|e| panic!("{wire}: {e}"));
        assert_eq!(m.content, "", "{wire}");
    }
    let m: ChatMessage = serde_json::from_value(json!({"role": "assistant", "content": "hi"})).unwrap();
    assert_eq!(m.content, "hi");
    // Only null is forgiven: a wrong type is still a decode error.
    assert!(serde_json::from_value::<ChatMessage>(json!({"role": "assistant", "content": 7})).is_err());
    // What we send is unchanged: always a string.
    assert_eq!(serde_json::to_value(ChatMessage::user("")).unwrap(), json!({"role": "user", "content": ""}));
}

/// Issue 1074: a backend sends `"content": null` for a refusal and for a
/// tool call too. Read as plain "said nothing", the operator saw neither.
#[test]
fn a_message_with_no_text_says_what_it_carried_instead() {
    let read = |wire: serde_json::Value| {
        serde_json::from_value::<ChatMessage>(wire.clone()).unwrap_or_else(|e| panic!("{wire}: {e}")).instead_of_text()
    };
    let refusal = "I can't help with that";
    assert_eq!(read(json!({"role": "assistant", "content": null, "refusal": refusal})), Some(("refusal", refusal.to_string())));
    let calls = json!([{"type": "function", "function": {"name": "search", "arguments": "{}"}}]);
    assert_eq!(
        read(json!({"role": "assistant", "content": " \n", "tool_calls": calls})),
        Some(("tool_calls", calls.to_string())),
        "blank text is no text"
    );
    assert_eq!(
        read(json!({"role": "assistant", "refusal": refusal, "tool_calls": calls})).map(|(what, _)| what),
        Some("refusal"),
        "a refusal wins"
    );
    // Neither: a plain empty answer, as before.
    for nothing in [
        json!({"role": "assistant", "content": null}),
        json!({"role": "assistant", "content": null, "refusal": null, "tool_calls": null}),
        json!({"role": "assistant", "content": "", "refusal": " ", "tool_calls": []}),
    ] {
        assert_eq!(read(nothing.clone()), None, "{nothing}");
    }
    // Text is the reply, whatever came beside it.
    assert_eq!(read(json!({"role": "assistant", "content": "{}", "refusal": refusal, "tool_calls": calls})), None);
    // Issue 1077: invisible characters are no text, in the content and in the refusal.
    assert_eq!(read(json!({"role": "assistant", "content": "\u{200B}", "refusal": refusal})), Some(("refusal", refusal.to_string())));
    assert_eq!(read(json!({"role": "assistant", "content": "", "refusal": "\u{FEFF}"})), None);
    // The head is counted in chars, so a multi-byte text is cut on a boundary.
    let long = "é".repeat(INSTEAD_OF_TEXT_HEAD_CHARS + 50);
    let (_, head) = read(json!({"role": "assistant", "content": null, "refusal": long})).unwrap();
    assert_eq!(head, "é".repeat(INSTEAD_OF_TEXT_HEAD_CHARS));
    // The `tool_calls` head is capped too.
    let long_calls = json!([{"function": {"name": "search", "arguments": "a".repeat(INSTEAD_OF_TEXT_HEAD_CHARS)}}]);
    let (_, head) = read(json!({"role": "assistant", "content": null, "tool_calls": long_calls})).unwrap();
    assert_eq!(head, long_calls.to_string().chars().take(INSTEAD_OF_TEXT_HEAD_CHARS).collect::<String>());
    // A refusal that is not a string is reported as its JSON, and never
    // fails a message whose text is good (the key is only ever reported).
    assert_eq!(
        read(json!({"role": "assistant", "content": null, "refusal": {"reason": "policy"}})),
        Some(("refusal", r#"{"reason":"policy"}"#.to_string()))
    );
    for odd in [json!({"reason": "policy"}), json!(42), json!(false)] {
        let m: ChatMessage = serde_json::from_value(json!({"role": "assistant", "content": "{}", "refusal": odd})).unwrap();
        assert_eq!((m.content.as_str(), m.instead_of_text()), ("{}", None));
    }
    // Read only: a message handed back in a later request carries neither.
    let m: ChatMessage = serde_json::from_value(json!({"role": "assistant", "content": "", "refusal": refusal, "tool_calls": calls})).unwrap();
    assert_eq!(serde_json::to_value(m).unwrap(), json!({"role": "assistant", "content": ""}));
}

/// Issue 1077: `str::trim` keeps the zero-width characters, so a reply of
/// one U+200B read as text, was shown back to the model as its own reply,
/// and hid a refusal beside it. It says nothing.
#[test]
fn text_of_only_whitespace_and_invisible_characters_is_blank() {
    for blank in ["", " \n\t", "\u{200B}", "\u{FEFF}", " \u{200C}\u{200D}\u{2060}\n", "\u{00A0}"] {
        assert!(is_blank(blank), "{blank:?}");
    }
    for said in ["x", "\u{200B}x", "null", "{}"] {
        assert!(!is_blank(said), "{said:?}");
    }
}
