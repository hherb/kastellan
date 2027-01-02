//! A reply with one field out of place is read for what it plainly means,
//! not refused whole (issue 1165;
//! `docs/superpowers/specs/2027-01-02-misplaced-field-design.md`).
//!
//! The replies are the shapes of the kbench campaigns since 2026-12-28. Each
//! was refused and asked for again without thinking, which costs a turn (the
//! spec has the seconds) and can lose what the first reply recorded; two
//! refusals running end the task. Beside each shape stands the one next to it that is still refused,
//! because there the meaning is in doubt.

use super::*;

/// Read `raw`, mend it and check it, as `ask` does.
fn read(raw: &str, state: &NotebookState) -> Result<NotebookReply, String> {
    let mut r = parse_reply(raw)?;
    mend(&mut r, state);
    validate(&r, state).map(|()| r)
}

fn read_json(reply: Value, state: &NotebookState) -> Result<NotebookReply, String> {
    read(&reply.to_string(), state)
}

fn listed(r: &NotebookReply) -> Vec<u32> {
    r.steps.iter().flatten().map(|s| s.id).collect()
}

/// A notebook with step 1 alone, current.
fn one_step() -> NotebookState {
    fold(&[entry(1, EntryKind::Steps, json!({"steps": [step(1)]}))]).unwrap()
}

// ── a call for a step nothing lists ─────────────────────────────────────

/// Campaign 20270101T093054, `mail.final_destination`: the one listed step is
/// ticked and the next one called, without listing it. The call says all a
/// step says.
#[test]
fn a_call_for_an_unlisted_step_lists_it() {
    let r = read_json(json!({"tick": tick(1), "call": call(2)}), &one_step()).expect("the call says what its step is");
    let want: Vec<StepSpec> =
        serde_json::from_value(json!([{"id": 2, "purpose": "hits", "tool": "mail", "done_when": "listed"}])).unwrap();
    assert_eq!(r.steps, Some(want), "purpose is the call's `returns`");
}

/// The called step is the current one, or its result would not be shown
/// (issue 1168); what was pending stays, after it.
#[test]
fn a_step_listed_from_its_call_goes_before_the_pending_ones() {
    let r = read_json(json!({"tick": tick(1), "call": call(9)}), &two_steps()).unwrap();
    assert_eq!(listed(&r), [9, 2], "the step this reply finishes is not listed again");
    let mut after = two_steps();
    after.apply_tick(r.tick_payload(&two_steps(), DataClass::Public).unwrap()).unwrap();
    after.apply_steps(r.steps.unwrap()).unwrap();
    assert_eq!(after.current_step().map(|s| s.id), Some(9));
}

/// The common reply: the next listed step is called. Nothing is added to the
/// list, which would name that step twice.
#[test]
fn a_call_for_a_listed_step_leaves_the_list_alone() {
    let r = read_json(json!({"tick": tick(1), "call": call(2)}), &two_steps()).unwrap();
    assert_eq!(r.steps, None);
}

/// Nothing is pending (the last step failed): there is no step to finish first.
#[test]
fn a_call_for_an_unlisted_step_lists_it_when_none_is_pending() {
    let failed = fold(&[
        entry(1, EntryKind::Steps, json!({"steps": [step(1)]})),
        entry(2, EntryKind::FailedStep, json!({"step": 1, "code": "E", "detail": "d", "classification": "Public"})),
    ])
    .unwrap();
    assert_eq!(listed(&read_json(json!({"call": call(2)}), &failed).unwrap()), [2]);
}

/// Review finding: the new step would be the current one, so a result of the
/// step before it that no tick recorded would not be shown again, and if the
/// call only repeats that step's, nothing would be shown in its place.
#[test]
fn a_call_that_leaves_the_current_step_open_is_still_refused() {
    for reply in [
        json!({"call": call(9)}),
        // A late tick finishes nothing either.
        json!({"tick": tick(1), "call": call(9)}),
    ] {
        let state = if reply.get("tick").is_some() {
            fold(&[
                entry(1, EntryKind::Steps, json!({"steps": [step(1), step(2)]})),
                entry(2, EntryKind::Tick, json!({"step": 1, "note": "n", "findings": [], "summary": "s", "classification": "Public"})),
            ])
            .unwrap()
        } else {
            two_steps()
        };
        let err = read_json(reply.clone(), &state).unwrap_err();
        assert!(err.contains("`call.step` 9 is not a pending step: it is not listed"), "{reply}: {err}");
    }
}

/// A reply with its own list that leaves the called step out contradicts
/// itself: the number or the list could be the mistake.
#[test]
fn a_call_outside_the_replys_own_list_is_still_refused() {
    let err = read_json(json!({"tick": tick(1), "steps": [step(3)], "call": call(9)}), &two_steps()).unwrap_err();
    assert!(err.contains("`call.step` 9 is not a pending step: it is not listed"), "{err}");
}

/// The first list is the plan of the whole task, which one call does not give.
#[test]
fn a_first_call_without_steps_is_still_refused() {
    let err = read_json(json!({"call": call(1)}), &NotebookState::default()).unwrap_err();
    assert!(err.contains("the first reply must list the `steps`"), "{err}");
}

/// A listed step keeps its own rule, whatever its status: a done one is never
/// run again, and a failed one is retried by listing it.
#[test]
fn a_call_for_a_finished_step_is_still_refused() {
    let state = fold(&[
        entry(1, EntryKind::Steps, json!({"steps": [step(1), step(2), step(3)]})),
        entry(2, EntryKind::Tick, json!({"step": 1, "note": "n", "findings": [], "summary": "s", "classification": "Public"})),
        entry(3, EntryKind::FailedStep, json!({"step": 2, "code": "E", "detail": "d", "classification": "Public"})),
    ])
    .unwrap();
    let err = read_json(json!({"call": call(1)}), &state).unwrap_err();
    assert!(err.contains("it is done"), "{err}");
    let err = read_json(json!({"call": call(2)}), &state).unwrap_err();
    assert!(err.contains("it failed"), "{err}");
    // Beside the tick that finishes the current step, too: the mend would
    // else be free to write the failed step anew, which reads as a retry.
    let err = read_json(json!({"tick": tick(3), "call": call(2)}), &state).unwrap_err();
    assert!(err.contains("it failed"), "{err}");
}

/// The same with nothing left pending, where no open step stands in the
/// mend's way: only a step that nothing lists is written from its call.
#[test]
fn a_call_for_a_finished_step_is_not_listed_from_the_call() {
    let state = fold(&[
        entry(1, EntryKind::Steps, json!({"steps": [step(1), step(2)]})),
        entry(2, EntryKind::Tick, json!({"step": 1, "note": "n", "findings": [], "summary": "s", "classification": "Public"})),
        entry(3, EntryKind::FailedStep, json!({"step": 2, "code": "E", "detail": "d", "classification": "Public"})),
    ])
    .unwrap();
    assert!(state.current_step().is_none(), "nothing is pending");
    let err = read_json(json!({"call": call(2)}), &state).unwrap_err();
    assert!(err.contains("it failed"), "{err}");
    let err = read_json(json!({"call": call(1)}), &state).unwrap_err();
    assert!(err.contains("it is done"), "{err}");
}

/// The refusal of a done step suggests an id one past the highest listed. A
/// model may list any `u32`, and since issue 1165 a call alone lists one:
/// past the highest there is, the sum stays there (it wrapped to 0, and
/// panicked in a debug build).
#[test]
fn a_refusal_suggests_no_id_past_the_highest_there_is() {
    let top = u32::MAX;
    let state = fold(&[
        entry(1, EntryKind::Steps, json!({"steps": [step(top)]})),
        entry(2, EntryKind::Tick, json!({"step": top, "note": "n", "findings": [], "summary": "s", "classification": "Public"})),
    ])
    .unwrap();
    let err = read_json(json!({"call": call(top)}), &state).unwrap_err();
    assert!(err.contains("it is done") && err.contains(&format!("(e.g. {top})")), "{err}");
}

/// A call that runs a skill names no tool to write into the step.
#[test]
fn an_invoke_for_an_unlisted_step_is_still_refused() {
    let err = read_json(json!({"tick": tick(1), "call": invoke_call(9)}), &two_steps()).unwrap_err();
    assert!(err.contains("it is not listed"), "{err}");
}

// ── a tick without a summary ────────────────────────────────────────────

/// Campaign 20261229T025249, `mail.currently_due`: `{"step": 13, "note": "…"}`
/// beside a call for the same step. What the fold does with it is pinned in
/// `state/tests.rs`.
#[test]
fn a_tick_needs_no_summary() {
    let mut t = tick(1);
    t.as_object_mut().unwrap().remove("summary");
    let r = read_json(json!({"tick": t, "call": call(1)}), &two_steps()).expect("the one before stands");
    assert_eq!(r.tick.unwrap().summary, "");
    // `null` is not "left out": a summary is a text.
    let mut t = tick(1);
    t["summary"] = Value::Null;
    let err = read_json(json!({"tick": t, "call": call(1)}), &two_steps()).unwrap_err();
    assert!(err.contains("invalid type: null"), "{err}");
}

/// The note is what the step list shows of a finished step: nothing stands in for it.
#[test]
fn a_tick_still_needs_its_note() {
    let mut t = tick(1);
    t.as_object_mut().unwrap().remove("note");
    let err = read_json(json!({"tick": t, "call": call(1)}), &two_steps()).unwrap_err();
    assert!(err.contains("missing field `note`"), "{err}");
}

// ── an insight beside the answer ────────────────────────────────────────

/// Campaign 20261231T220931, `mail.currently_due`: `l1_insight` at the top
/// level. Moved before the reply is read, so it is the same reply as one that
/// had it in its place, and passes the same checks (#1001).
#[test]
fn an_insight_beside_the_answer_is_moved_into_it() {
    let beside = json!({"tick": tick(1), "answer": {"body": "b"}, "l1_insight": "page by date"});
    let inside = json!({"tick": tick(1), "answer": {"body": "b", "l1_insight": "page by date"}});
    assert_eq!(read_json(beside, &two_steps()).unwrap(), read_json(inside, &two_steps()).unwrap());
    // An answer that says `null` has none either.
    let null = json!({"answer": {"body": "b", "l1_insight": null}, "l1_insight": "page by date"});
    assert_eq!(read_json(null, &two_steps()).unwrap().answer.unwrap().l1_insight.as_deref(), Some("page by date"));
}

#[test]
fn an_insight_with_no_place_to_go_is_still_refused() {
    for reply in [
        // Two of them: which one is meant?
        json!({"answer": {"body": "b", "l1_insight": "one"}, "l1_insight": "two"}),
        // Only an answer carries one.
        json!({"call": call(1), "l1_insight": "two"}),
        json!({"infeasible": {"reason": "r"}, "l1_insight": "two"}),
        // Inside a tick it is not beside the answer: nothing is moved.
        json!({"tick": {"step": 1, "note": "n", "l1_insight": "two"}, "answer": {"body": "b"}}),
    ] {
        let err = read_json(reply.clone(), &two_steps()).unwrap_err();
        assert!(err.contains("unknown field `l1_insight`"), "{reply}: {err}");
    }
    // Moved, and then refused for what it is.
    let err = read_json(json!({"answer": {"body": "b"}, "l1_insight": 5}), &two_steps()).unwrap_err();
    assert!(err.contains("invalid type") && err.contains("expected a string"), "{err}");
    assert!(err.contains("(with the `l1_insight` beside the `answer` read as the answer's)"), "where the fault is: {err}");
}

/// Moving the insight hides no other fault, and its reason keeps its hint.
#[test]
fn a_reply_with_another_stray_field_is_refused_for_that() {
    let err = read_json(json!({"answer": {"body": "b"}, "l1_insight": "i", "step": 1}), &two_steps()).unwrap_err();
    assert!(err.contains("unknown field `step`") && err.contains("goes inside `call`"), "{err}");
}

/// Review finding: a typed object refuses a key it is given twice, but the
/// plain value that the two moves work on keeps the last one. Without this, a
/// declared `Secret` would be read as the `Public` after it, and the first of
/// two ticks would be lost.
#[test]
fn a_moved_field_lets_no_repeated_key_through() {
    let call = call(1).to_string();
    for reply in [
        r#"{"answer":{"body":"b","data_ceiling":"Secret","data_ceiling":"Public"},"l1_insight":"x"}"#.to_string(),
        r#"{"answer":{"body":"b"},"l1_insight":"one","l1_insight":"two"}"#.to_string(),
        r#"{"tick":{"step":1,"note":"A"},"tick":{"step":1,"note":"B"},"answer":{"body":"b"},"l1_insight":"x"}"#.to_string(),
        // The same for a call without its wrapper (#980).
        call.replacen("{", r#"{"classification":"Secret","#, 1),
        // In an object of a list too: the whole reply is looked through.
        r#"{"answer":{"body":"b"},"l1_insight":"x","tick":{"step":1,"note":"n","findings":[{"text":"A","text":"B"}]}}"#.to_string(),
    ] {
        let err = read(&reply, &two_steps()).unwrap_err();
        assert!(err.contains("the same key twice"), "{reply}: {err}");
    }
}

/// The look for a repeated key reads through every kind of value that a
/// call's `parameters` may hold, and refuses none of them for its kind.
#[test]
fn a_moved_reply_may_hold_every_kind_of_value() {
    let mut c = call(1);
    c["parameters"] = json!({"unread": true, "offset": -1, "score": 0.5, "none": null, "ids": ["a", 2]});
    let wrapped = read_json(json!({"call": c.clone()}), &two_steps()).expect("the call in its wrapper");
    assert_eq!(read_json(c, &two_steps()).expect("the same call without it"), wrapped);
}

/// What that look rests on: it is made only for a reply that was moved,
/// because a reply read as it was written is typed, and a typed object
/// refuses a key it is given twice by itself.
#[test]
fn a_reply_as_written_refuses_a_repeated_key_by_its_type() {
    let twice = json!({"call": call(1)}).to_string().replacen(r#""classification""#, r#""classification":"Secret","classification""#, 1);
    let err = read(&twice, &two_steps()).unwrap_err();
    assert!(err.contains("duplicate field `classification`"), "{err}");
}

// ── one closing bracket too many ────────────────────────────────────────

/// The reply of campaign 20270101T011315, `mail.no_answer`, that was sent
/// twice and ended the task, with its strings cut short: a `]` after the tick.
const STRAY: &str = r#"{"tick":{"step":1,"note":"n","findings":[{"text":"f","source":"m1"}],"summary":"s"}],"steps":[{"id":3,"purpose":"p","tool":"mail","done_when":"d"}],"call":{"step":3,"tool":"mail","method":"mail.search","parameters":{"q":"x"},"returns":"hits","done_when":"listed","classification":"Personal"}}"#;

#[test]
fn one_closing_bracket_too_many_is_dropped() {
    let want = read(&STRAY.replacen("}],\"steps\"", "},\"steps\"", 1), &two_steps()).expect("the reply as it was meant");
    assert_eq!((want.tick.is_some(), want.call.is_some()), (true, true), "the whole reply, not its first part");
    assert_eq!(read(STRAY, &two_steps()).unwrap(), want);
    assert_eq!(read(&format!("```json\n{STRAY}\n```"), &two_steps()).unwrap(), want, "in a fence too");
    // The text is cut at the bracket's byte, whatever stands before it.
    let worded = STRAY.replacen("\"note\":\"n\"", "\"note\":\"Müller – fällig\"", 1);
    assert_eq!(read(&worded, &two_steps()).unwrap().tick.unwrap().note, "Müller – fällig");
}

/// A bracket inside a string is text, also after an escaped quote.
#[test]
fn a_bracket_in_a_string_is_not_the_stray_one() {
    let worded = STRAY.replacen("\"note\":\"n\"", r#""note":"a ] b } \"]\" c""#, 1);
    assert_eq!(read(&worded, &two_steps()).unwrap().tick.unwrap().note, r#"a ] b } "]" c"#);
}

/// Anything more than one is refused, for the fault of the reply as it was
/// written: two too many, and one too many in a reply that is refused for
/// something else as well.
#[test]
fn any_other_broken_bracket_is_still_refused() {
    for raw in [STRAY.replacen("}],\"steps\"", "}]],\"steps\"", 1), STRAY.replacen("\"classification\"", "\"class\"", 1)] {
        let err = read(&raw, &two_steps()).unwrap_err();
        assert!(err.contains("expected `,` or `}`"), "the first fault, as `serde_json` words it: {err}");
    }
}

/// Only at the reply's top level can a `]` close nothing. Further in, the bracket that fits nothing may be the partner of
/// one that is missing, and dropping it would read a list as its one element
/// (review finding: `parameters` has no type that would refuse it).
#[test]
fn a_bracket_further_in_is_still_refused() {
    let whole = STRAY.replacen("}],\"steps\"", "},\"steps\"", 1);
    read(&whole, &two_steps()).expect("the reply the cases below break");
    for (from, to) in [
        // A missing `[`, in `parameters` and in a finding.
        (r#"{"q":"x"}"#, r#"{"ids":"38996"],"limit":5}"#),
        (r#"[{"text":"f""#, r#"{"text":"f""#),
        // A missing `}`.
        (r#""source":"m1"}]"#, r#""source":"m1"]"#),
        // A `}` too many at the end of a list: which one of the two?
        (r#""done_when":"d"}]"#, r#""done_when":"d"}}]"#),
    ] {
        let raw = whole.replacen(from, to, 1);
        assert_ne!(raw, whole, "the case breaks nothing: {from}");
        let err = read(&raw, &two_steps()).unwrap_err();
        assert!(err.starts_with("not a notebook reply"), "{raw}: {err}");
    }
}

/// A call written without its wrapper has `parameters` at the reply's top
/// level, and that key has no type: the `]` after it is as likely the end of
/// a list that lost its `[` (review finding). Two slips, one of them in
/// doubt: refused for the reply as it was written.
#[test]
fn a_call_without_its_wrapper_is_not_read_past_a_bracket() {
    let bare = call(1).to_string();
    read(&bare, &two_steps()).expect("the call the cases below break");
    for (from, to) in [(r#"{"q":"x"}"#, r#""7"]"#), (r#"{"q":"x"}"#, r#"{"q":"x"}]"#)] {
        let raw = bare.replacen(from, to, 1);
        assert_ne!(raw, bare, "the case breaks nothing: {to}");
        // The reason is the reply's as it was written: the typed read stops
        // at the first key that is not a reply's, before it gets to the bracket.
        let err = read(&raw, &two_steps()).unwrap_err();
        assert!(err.starts_with("not a notebook reply: unknown field"), "{raw}: {err}");
    }
}

/// Without its stray `]` this reply would end early, and what follows (a tick)
/// would be lost unseen: not the whole reply, so not read.
#[test]
fn a_reply_that_would_lose_its_end_is_still_refused() {
    let reply = r#"{"answer":{"body":"b"}]},"tick":{"step":1,"note":"n","summary":"s"}}"#;
    let err = read(reply, &two_steps()).unwrap_err();
    assert!(err.contains("expected `,` or `}`"), "{err}");
}

// ── a sift that raises the floor ────────────────────────────────────────

/// A `floor_request` on a `sift` is honoured, as on any other call: `run_sift`
/// raises the floor before the sift runs (`sift/tests/floor_cases.rs`).
#[test]
fn a_sift_call_may_raise_the_floor() {
    let mut c = call(1);
    c["tool"] = json!(crate::scheduler::notebook::sift::SIFT_TOOL);
    c["floor_request"] = json!("Secret");
    let r = read_json(json!({"call": c}), &two_steps()).expect("honoured");
    assert_eq!(r.call.unwrap().floor_request, Some(DataClass::Secret));
}
