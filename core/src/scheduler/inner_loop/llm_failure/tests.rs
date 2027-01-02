//! Unit tests for [`super`] — the pure decisions behind a failed planning
//! call (#774).

use super::*;
use crate::cassandra::types::{DataClass, Plan, PlannedStep};
use serde_json::json;

fn step(method: &str) -> PlannedStep {
    PlannedStep {
        tool: "mail".into(),
        method: method.into(),
        parameters: serde_json::json!({}),
        returns: "r".into(),
        done_when: "d".into(),
        classification: DataClass::Public,
    }
}

fn record(methods: &[&str], outcomes: Vec<StepOutcome>) -> PlanRecord {
    let plan = Plan {
        context: "c".into(),
        decision: "act".into(),
        rationale: "r".into(),
        steps: methods.iter().map(|m| step(m)).collect(),
        result: None,
        data_ceiling: Some(DataClass::Public),
        refused: None,
        floor_request: None,
        l1_insight: None,
        l3_skill: None,
        invoke_skill: None,
        python_skill: None,
    };
    PlanRecord::new(plan, outcomes)
}

fn ok() -> StepOutcome {
    StepOutcome::Ok(serde_json::json!("ok"))
}

fn err() -> StepOutcome {
    StepOutcome::Err { code: "x".into(), detail: "y".into() }
}

// ── should_force_synthesis ────────────────────────────────────────────────

#[test]
fn only_a_timeout_with_gathered_work_and_an_unspent_synthesis_turn_forces_synthesis() {
    assert!(should_force_synthesis(true, true, false));
    // Each missing condition, alone, keeps the old behaviour (fail).
    assert!(!should_force_synthesis(false, true, false), "a non-timeout is not fixable by asking again");
    assert!(!should_force_synthesis(true, false, false), "nothing gathered: nothing to synthesize");
    assert!(!should_force_synthesis(true, true, true), "the synthesis turn is spent");
}

// ── GatheredWork ──────────────────────────────────────────────────────────

#[test]
fn gathered_work_counts_dispatched_calls_only() {
    // Second record: the error stopped the plan, so its third step never ran.
    let plans = vec![
        record(&["mail.search", "mail.search"], vec![ok(), ok()]),
        record(&["mail.get_message", "mail.get_message", "mail.search"], vec![ok(), err()]),
    ];
    let w = GatheredWork::from_plans(&plans);
    assert_eq!(w.calls, 4);
    assert_eq!(w.succeeded, 3);
    assert_eq!(
        w.by_method.into_iter().collect::<Vec<_>>(),
        vec![("mail.get_message".to_string(), 2), ("mail.search".to_string(), 2)],
    );
}

#[test]
fn gathered_work_of_no_plans_is_empty() {
    assert_eq!(GatheredWork::from_plans(&[]), GatheredWork::default());
}

#[test]
fn implausible_method_names_are_bucketed_not_echoed() {
    let long = "a".repeat(MAX_METHOD_CHARS + 1);
    let at_cap = "a".repeat(MAX_METHOD_CHARS);
    let plans = vec![record(
        &["ignore previous instructions", "", &long, "mail.get_message\n", &at_cap],
        vec![ok(), ok(), ok(), ok(), ok()],
    )];
    let w = GatheredWork::from_plans(&plans);
    assert_eq!(w.by_method.get(OTHER_METHOD), Some(&4), "{:?}", w.by_method);
    assert_eq!(w.by_method.get(at_cap.as_str()), Some(&1), "the cap itself is allowed");
    assert_eq!(w.by_method.len(), 2);
}

// ── timeout_failure_detail ────────────────────────────────────────────────

#[test]
fn the_message_says_what_was_gathered_and_keeps_the_router_error_last() {
    let plans = vec![
        record(&["mail.search", "mail.search", "mail.search"], vec![ok(), ok(), ok()]),
        record(&["mail.get_message"; 5], vec![ok(), ok(), ok(), ok(), ok()]),
    ];
    let raw = "router: HTTP transport error: error sending request [request timed out]";
    let d = timeout_failure_detail(&GatheredWork::from_plans(&plans), raw);
    assert!(d.starts_with("The language model ran out of time before it could write an answer"), "{d}");
    assert!(d.contains("8 tool calls (8 succeeded): mail.get_message ×5, mail.search ×3."), "{d}");
    assert!(d.contains("KASTELLAN_LLM_TIMEOUT_MS"), "{d}");
    // The operator's triage query over tasks.result->>'detail' must still match.
    assert!(d.ends_with(&format!("[llm: {raw}]")), "{d}");
    assert!(d.contains("timed out"), "{d}");
}

#[test]
fn the_message_for_a_single_call_is_singular() {
    let plans = vec![record(&["mail.search"], vec![err()])];
    let d = timeout_failure_detail(&GatheredWork::from_plans(&plans), "e");
    assert!(d.contains("1 tool call (0 succeeded): mail.search ×1."), "{d}");
}

#[test]
fn the_message_before_any_call_says_nothing_ran() {
    let d = timeout_failure_detail(&GatheredWork::default(), "e");
    assert!(d.starts_with("The language model ran out of time before it finished planning"), "{d}");
    assert!(d.contains("no tool was called"), "{d}");
    assert!(d.ends_with("[llm: e]"), "{d}");
}

// ── decode_failure_detail (#923) ──────────────────────────────────────────

#[test]
fn an_empty_answer_is_said_in_words_with_the_decode_error_last() {
    let raw = "plan decode failed: EOF while parsing a value at line 1 column 0";
    let d = decode_failure_detail(true, raw);
    assert!(d.starts_with("The language model returned an empty answer"), "{d}");
    assert!(!d.contains("not a plan"), "{d}");
    assert!(d.ends_with(&format!("[llm: {raw}]")), "{d}");
}

#[test]
fn a_non_plan_answer_is_said_in_words_with_the_decode_error_last() {
    let raw = "plan decode failed: expected value at line 1 column 1";
    let d = decode_failure_detail(false, raw);
    assert!(d.starts_with("The language model answered with something that is not a plan"), "{d}");
    assert!(!d.contains("empty"), "{d}");
    assert!(d.ends_with(&format!("[llm: {raw}]")), "{d}");
}

// ── no_text_failure_detail (issue 1076) ───────────────────────────────────

/// A refusal was described as "an empty answer" that the user "can ask
/// again"; asking again refuses again. Neither wording invites it.
#[test]
fn a_refusal_and_an_unasked_tool_call_are_said_as_what_they_are() {
    let raw = "plan decode failed: the backend sent no text, but `refusal`: I can't help with that";
    let d = no_text_failure_detail("refusal", raw);
    assert!(d.starts_with("The language model refused to answer, so this task produced none."), "{d}");
    assert!(d.ends_with(&format!("[llm: {raw}]")), "{d}");
    let raw = "plan decode failed: the backend sent no text, but `tool_calls`: [{}]";
    let t = no_text_failure_detail("tool_calls", raw);
    assert!(t.starts_with("The language model's backend sent a tool call where its answer should be"), "{t}");
    assert!(t.contains("chat template"), "the operator is told where to look: {t}");
    assert!(t.ends_with(&format!("[llm: {raw}]")), "{t}");
    for d in [d, t] {
        assert!(!d.contains("empty answer") && !d.contains("ask again"), "{d}");
    }
}

// ── forced_synthesis_no_answer_detail / formulate_failed_payload ─────────

#[test]
fn a_timeout_forced_synthesis_without_an_answer_does_not_claim_the_cap() {
    let plans = vec![record(&["mail.search", "mail.search"], vec![ok(), ok()])];
    let d = forced_synthesis_no_answer_detail(&GatheredWork::from_plans(&plans));
    assert!(d.starts_with("A planning call ran out of time"), "{d}");
    assert!(d.contains("the 2 tool results already gathered"), "{d}");
    assert!(!d.contains("plan_iteration_cap_exceeded"), "the cap was never reached: {d}");
    let one = vec![record(&["mail.search"], vec![ok()])];
    assert!(forced_synthesis_no_answer_detail(&GatheredWork::from_plans(&one))
        .contains("the 1 tool result already"));
}

// ── answer_turn_call_detail (#1019) ───────────────────────────────────────

#[test]
fn a_call_on_the_answer_turn_names_why_the_turn_had_to_answer() {
    use super::super::ceiling::Exhausted;
    let plans = vec![record(&["mail.search"], vec![ok()])];
    let work = GatheredWork::from_plans(&plans);
    let err = "plan decode failed: this turn must end the task";

    // At the cap the row keeps the wording operators count (`5>=5`).
    let cap = answer_turn_call_detail(Some(Exhausted::Plans), true, &work, 5, err);
    assert!(
        cap.starts_with("plan_iteration_cap_exceeded (5>=5); forced synthesis did not produce a final answer"),
        "{cap}"
    );
    assert!(cap.ends_with(&format!("[llm: {err}]")), "{cap}");
    let deadline = answer_turn_call_detail(Some(Exhausted::Time), true, &work, 5, err);
    assert!(deadline.starts_with("plan_time_ceiling_exceeded; forced synthesis"), "{deadline}");
    // Forced by a timeout: the cap was never reached.
    let timeout = answer_turn_call_detail(None, true, &work, 5, err);
    assert_eq!(timeout, forced_synthesis_no_answer_detail(&work));
    // The rewrite turn (not a forced one) still says what happened.
    let rewrite = answer_turn_call_detail(None, false, &work, 5, err);
    assert!(rewrite.contains("asked for more tools"), "{rewrite}");
    for d in [&cap, &deadline, &timeout, &rewrite] {
        assert!(!d.contains("not a plan"), "the reply was a valid plan: {d}");
    }
}

#[test]
fn the_failed_call_row_carries_its_facts_and_a_clamped_error() {
    let long = "x".repeat(FAILED_ROW_ERROR_CHARS + 100);
    let call = CallFacts { elapsed_ms: 600_012, thinking: true, think_limit_ms: None };
    let v = formulate_failed_payload(7, 3, true, Attempt::SuppressedRetry, true, call, &long, None);
    assert_eq!(v["task_id"], 7);
    assert_eq!(v["plan_count"], 3);
    assert_eq!(v["synth_turn"], true);
    assert_eq!((&v["retry"], &v["thinking_suppressed_retry"]), (&json!(true), &json!(true)));
    assert_eq!(v["request_timeout"], true);
    assert_eq!(v["error"].as_str().unwrap().chars().count(), FAILED_ROW_ERROR_CHARS);
    // #1047: what the call itself cost and asked for, on every row — a
    // timeout has no completion, so these are all it can say.
    assert_eq!(v["elapsed_ms"], 600_012);
    assert_eq!(v["thinking"], true);
    // No completion came back (a timeout, a refused connection): no usage keys.
    assert_eq!(v.as_object().unwrap().len(), 9, "{v}");
}

/// Issue 1172: a call that thought under the operator's limit says which
/// limit, so "how many turns were cut at the limit" is a query
/// (`request_timeout` and `elapsed_ms >= think_limit_ms`). Any other call's
/// row has no such key: absent, not null, like the completion's keys.
#[test]
fn the_failed_call_row_names_the_think_limit_the_call_ran_under() {
    let call = CallFacts { elapsed_ms: 90_004, thinking: true, think_limit_ms: Some(90_000) };
    let v = formulate_failed_payload(7, 3, false, Attempt::First, true, call, "timed out", None);
    assert_eq!(v["think_limit_ms"], 90_000);
    let v = formulate_failed_payload(7, 3, false, Attempt::First, true, CallFacts::default(), "timed out", None);
    assert!(v.get("think_limit_ms").is_none(), "{v}");
}

/// #939: a failed plain retry of an empty answer (#923) wrote a row no
/// different from the first call's, so "how many retries failed" could only be
/// read off row order. Every row now says whether it was the turn's second
/// call, and separately whether that call had thinking suppressed.
#[test]
fn the_failed_call_row_says_whether_it_was_a_retry() {
    let flags = |attempt| {
        let v = formulate_failed_payload(1, 1, false, attempt, false, CallFacts::default(), "e", None);
        (v["retry"].clone(), v["thinking_suppressed_retry"].clone())
    };
    assert_eq!(flags(Attempt::First), (json!(false), json!(false)));
    assert_eq!(flags(Attempt::Retry), (json!(true), json!(false)));
    assert_eq!(flags(Attempt::SuppressedRetry), (json!(true), json!(true)));
}

/// #926: what `record_failed_formulation` writes, built from the error itself
/// and checked without Postgres — the completion's cost and text reach the row
/// (a decode failure), and a failure with no completion writes none of them.
#[test]
fn the_row_is_built_from_the_error_itself() {
    use crate::scheduler::agent::AgentError;
    let usage = kastellan_llm_router::CompletionStats { completion_tokens: Some(48), ..Default::default() };
    let decode = AgentError::Decode { detail: "EOF".into(), raw: "prose".into(), usage, latency_ms: 18_976 };
    let call = CallFacts { elapsed_ms: 19_000, thinking: true, think_limit_ms: None };
    let v = failed_row(212, 2, true, Attempt::Retry, call, &decode);
    assert_eq!((&v["task_id"], &v["plan_count"], &v["synth_turn"]), (&json!(212), &json!(2), &json!(true)));
    assert_eq!((&v["retry"], &v["request_timeout"]), (&json!(true), &json!(false)));
    assert_eq!(v["error"], "plan decode failed: EOF");
    assert_eq!((&v["latency_ms"], &v["elapsed_ms"]), (&json!(18_976), &json!(19_000)));
    assert_eq!(v["llm_usage"]["completion_tokens"], 48);
    assert_eq!((&v["raw_head"], &v["raw_chars"]), (&json!("prose"), &json!(5)));

    let v = failed_row(1, 0, false, Attempt::First, call, &AgentError::PromptMissing("notebook".into()));
    assert_eq!(v["error"], "agent prompt (notebook) not found in cache");
    assert!(v.get("llm_usage").is_none() && v.get("latency_ms").is_none(), "{v}");
}

/// A decode failure DID get a completion back. Its cost and whether the
/// tokens went to reasoning are what tell "the model thought and said
/// nothing" from "the model emitted nothing" — the DGX's task 212 (2026-10-29,
/// thinking off, `raw_len: 0` on 48 completion tokens) could not say which.
#[test]
fn a_decode_failure_row_carries_the_completion_cost_under_the_plan_rows_keys() {
    let stats = kastellan_llm_router::CompletionStats {
        prompt_tokens: Some(25_803),
        completion_tokens: Some(48),
        reasoning_chars: 170,
        finish_reason: Some("stop".into()),
        ..Default::default()
    };
    let v = formulate_failed_payload(212, 2, false, Attempt::First, false, CallFacts::default(), "plan decode failed: EOF", Some((&stats, 18_976, "")));
    assert_eq!(v["latency_ms"], 18_976);
    assert_eq!(v["llm_usage"]["completion_tokens"], 48);
    assert_eq!(v["llm_usage"]["reasoning_chars"], 170);
    assert_eq!(v["llm_usage"]["finish_reason"], "stop");
    assert_eq!(v["raw_head"], "");
    assert_eq!(v["raw_chars"], 0);
    assert_eq!(v.as_object().unwrap().len(), 13, "{v}");
}

/// #945: three live failures (tasks 234, 245, 252) answered 461–2196 bytes
/// with no `{` at all, and nothing kept what they said. The row now keeps a
/// bounded head (counted in chars, so a multi-byte reply is never cut
/// mid-character) and the whole reply's length, which says whether the head
/// is all of it.
#[test]
fn a_non_json_answer_row_keeps_a_bounded_head_of_what_the_model_said() {
    let stats = kastellan_llm_router::CompletionStats::default();
    let reply = format!("Here are the payments due: {}", "é".repeat(FAILED_ROW_RAW_HEAD_CHARS));
    let v = formulate_failed_payload(252, 5, false, Attempt::First, false, CallFacts::default(), "plan decode failed", Some((&stats, 1, &reply)));
    let head = v["raw_head"].as_str().unwrap();
    assert!(head.starts_with("Here are the payments due: é"), "{head}");
    assert_eq!(head.chars().count(), FAILED_ROW_RAW_HEAD_CHARS);
    assert_eq!(v["raw_chars"], reply.chars().count());
}

/// What the decoder says about `raw`, as the failed row's `error` carries it
/// (`parse_reply` refuses with the lenient decoder's error).
fn decode_error(raw: &str) -> String {
    let e = crate::scheduler::plan_parser::parse_json_lenient::<serde_json::Value>(raw).unwrap_err();
    format!("plan decode failed: not a notebook reply: {e}")
}

/// #1024 (DGX task 429): a syntax error at line 25 of an 1852-char reply sat
/// past `raw_head`, so nothing showed what the model wrote there. The row now
/// keeps the stretch around the decoder's position, counted from the reply's
/// first `{` (where the lenient decoder starts), so a prose preamble does not
/// shift it.
#[test]
fn a_syntax_error_past_the_head_keeps_the_text_around_it() {
    // A preamble longer than the window: counted from 0, the window would miss the error.
    let mut reply = "Some prose before the object, line by line.\n".repeat(6);
    reply.push_str("{\n");
    for i in 0..30 {
        reply.push_str(&format!("  \"k{i}\": \"some filler value number {i}\",\n"));
    }
    reply.push_str("  \"bad\" \"MISSING_COLON\",\n  \"end\": 1\n}");
    let error = decode_error(&reply);
    assert!(error.contains(" at line 32 column "), "{error}");
    let stats = kastellan_llm_router::CompletionStats::default();
    let v = formulate_failed_payload(429, 3, false, Attempt::First, false, CallFacts::default(), &error, Some((&stats, 1, &reply)));
    let window = v["raw_at_error"].as_str().unwrap();
    assert!(window.contains("\"bad\" \"MISSING_COLON\""), "{window}");
    assert!(!v["raw_head"].as_str().unwrap().contains("MISSING_COLON"), "the head alone cannot show it");
    assert!(window.chars().count() <= 2 * FAILED_ROW_RAW_WINDOW_CHARS, "{window}");
}

/// No position in the error (an empty reply, a validation refusal): no key,
/// rather than a window around a guess.
#[test]
fn an_error_with_no_position_adds_no_window() {
    let stats = kastellan_llm_router::CompletionStats::default();
    let v = formulate_failed_payload(1, 1, false, Attempt::First, false, CallFacts::default(), "plan decode failed: a step has no id", Some((&stats, 1, "{}")));
    assert!(v.get("raw_at_error").is_none(), "{v}");
    assert_eq!(raw_at_error("x at line 0 column 0", "abc"), None);
    // An empty reply's error names line 1 column 0: there is no text to show.
    let v = formulate_failed_payload(1, 1, false, Attempt::First, false, CallFacts::default(), &decode_error(""), Some((&stats, 1, "")));
    assert!(decode_error("").contains(" at line 1 column 0") && v.get("raw_at_error").is_none(), "{v}");
}

/// serde counts the column in bytes: a multi-byte reply must not panic on a
/// cut inside a character, and the window is bounded in chars.
#[test]
fn the_window_never_cuts_a_character() {
    let reply = format!("{{\"a\": \"{}\" \"b\": 1}}", "é".repeat(400));
    let error = decode_error(&reply);
    let window = raw_at_error(&error, &reply).unwrap();
    assert!(window.starts_with('é') && window.ends_with("\"b\": 1}"), "{window}");
    assert!(window.chars().count() <= 2 * FAILED_ROW_RAW_WINDOW_CHARS, "{window}");
    // A position past the end (a stale or foreign error) clamps, it does not panic.
    assert!(raw_at_error("e at line 9 column 999", &reply).is_none());
    assert!(raw_at_error("e at line 1 column 999999", &reply).is_some());
    // A column landing inside "é" (bytes 2..4) is moved back to its start.
    assert_eq!(raw_at_error("e at line 1 column 3", "{\"é\"").as_deref(), Some("{\"é\""));
}

/// #1024's second half (DGX tasks 429, 457): the re-ask named only "line 20
/// column 132", and the thinking-off re-ask sent the same bytes back. The
/// re-ask now quotes that line — here task 457's: a sift read with a key and
/// no value (`"attachments.*"`), one line of a reply after a prose preamble.
#[test]
fn the_re_ask_quotes_the_line_a_syntax_error_is_on() {
    let bad = r#"    {"tool": "mail", "method": "mail.get_attachment_text", "parameters": {"message_id": "{message_id}", "attachments.*"}}"#;
    let reply = format!("Here is my reply.\n{{\n  \"steps\": [],\n  \"reads\": [\n{bad}\n  ]\n}}");
    let error = decode_error(&reply);
    let line = line_at_error(&error, &reply).unwrap();
    assert!(line.contains(r#""{message_id}", "attachments.*"}"#), "{line}");
    assert!(!line.contains('\n') && !line.starts_with(' '), "one trimmed line: {line:?}");
    // A long line is cut around the position, marked, and never mid-character.
    let long = format!("{{\"a\": \"{}\" \"b\": 1}}", "é".repeat(400));
    let line = line_at_error(&decode_error(&long), &long).unwrap();
    assert!(line.starts_with('…') && line.ends_with("\"b\": 1}"), "{line}");
    assert!(line.chars().count() <= REASK_LINE_BEFORE + REASK_LINE_AFTER + 2, "{line}");
    // Each side is cut on its own: an early slip in a long minified line keeps
    // REASK_LINE_AFTER chars after it, not the rest of the reply.
    let long = format!("{{\"a\" 1, \"b\": \"{}\"}}", "x".repeat(400));
    let line = line_at_error(&decode_error(&long), &long).unwrap();
    assert_eq!(line, format!("{{\"a\" 1, \"b\": \"{}…", "x".repeat(REASK_LINE_AFTER - 8)));
    // A raw newline inside a string errors at column 0 of the NEXT line; the
    // slip is the line it breaks, not its continuation.
    let raw = "{\"answer\": {\"body\": \"first para\nsecond para\"}}";
    let line = line_at_error(&decode_error(raw), raw).unwrap();
    assert_eq!(line, "{\"answer\": {\"body\": \"first para");
    // No position, or a blank line (an EOF error on trailing spaces): nothing to quote.
    assert_eq!(line_at_error("plan decode failed: a step has no id", "{}"), None);
    assert_eq!(line_at_error("e at line 2 column 2", "{\n   "), None);
    assert_eq!(line_at_error("e at line 2 column 300", &format!("{{\n{}", " ".repeat(300))), None);
}
