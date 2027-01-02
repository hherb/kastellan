use super::*;
use serde_json::{json, Value};

fn entry(seq: i64, kind: EntryKind, payload: Value) -> Entry {
    Entry { task_id: 1, seq, kind, payload, created_at: time::OffsetDateTime::UNIX_EPOCH }
}

fn step(id: u32) -> Value {
    json!({"id": id, "purpose": format!("p{id}"), "tool": "mail", "done_when": "found"})
}

fn steps(seq: i64, ids: &[u32]) -> Entry {
    entry(seq, EntryKind::Steps, json!({"steps": ids.iter().map(|i| step(*i)).collect::<Vec<_>>()}))
}

fn tick(seq: i64, id: u32, class: &str) -> Entry {
    entry(
        seq,
        EntryKind::Tick,
        json!({"step": id, "note": format!("n{id}"), "summary": format!("s{id}"),
               "findings": [{"text": format!("f{id}"), "source": format!("msg-{id}")}],
               "classification": class}),
    )
}

fn failed(seq: i64, id: u32, class: &str) -> Entry {
    entry(seq, EntryKind::FailedStep, json!({"step": id, "code": "E", "detail": "d", "classification": class}))
}

fn ids_with(state: &NotebookState, status: StepStatus) -> Vec<u32> {
    state.steps.iter().filter(|s| s.status == status).map(|s| s.spec.id).collect()
}

#[test]
fn a_tick_marks_the_step_done_and_carries_its_findings() {
    let s = fold(&[steps(1, &[1, 2]), tick(2, 1, "Personal")]).unwrap();
    assert_eq!(ids_with(&s, StepStatus::Done), vec![1]);
    assert_eq!(s.steps[0].note.as_deref(), Some("n1"));
    assert_eq!(s.summary.as_deref(), Some("s1"));
    assert_eq!(
        s.findings,
        vec![Finding { text: "f1".into(), source: "msg-1".into(), step: 1, classification: DataClass::Personal }]
    );
    assert_eq!(s.last_seq, 2);
    assert!(!s.terminal);
}

#[test]
fn a_replan_keeps_done_steps_and_replaces_pending_ones() {
    let s = fold(&[steps(1, &[1, 2, 3]), tick(2, 1, "Public"), failed(3, 2, "Public"), steps(4, &[4, 5])]).unwrap();
    assert_eq!(s.steps.iter().map(|s| s.spec.id).collect::<Vec<_>>(), vec![1, 2, 4, 5]);
    assert_eq!(ids_with(&s, StepStatus::Done), vec![1]);
    assert_eq!(ids_with(&s, StepStatus::Failed), vec![2]);
    assert_eq!(s.findings.len(), 1, "a replan keeps the findings");
}

/// DGX task 259: the model re-sent the whole list, failed step included.
#[test]
fn a_replan_relisting_finished_steps_keeps_done_ones_and_retries_failed_ones() {
    let s = fold(&[steps(1, &[1, 2, 3]), tick(2, 1, "Public"), failed(3, 2, "Public"), steps(4, &[1, 2, 4])]).unwrap();
    assert_eq!(s.steps.iter().map(|s| s.spec.id).collect::<Vec<_>>(), vec![1, 2, 4], "step 3 replanned away");
    assert_eq!(ids_with(&s, StepStatus::Done), vec![1]);
    assert_eq!(s.steps[0].note.as_deref(), Some("n1"), "a done step keeps its note");
    assert_eq!(ids_with(&s, StepStatus::Pending), vec![2, 4]);
    assert_eq!(s.current_step().map(|c| c.id), Some(2), "the retried step is current, in its place");
    assert_eq!(s.touched.len(), 2, "the failed attempt's data still counts");
}

#[test]
fn a_step_list_naming_one_id_twice_is_an_error() {
    let err = fold(&[steps(1, &[1, 1])]).unwrap_err();
    assert!(err.detail.contains("listed twice"), "{err}");
}

#[test]
fn the_current_step_is_the_first_pending_one() {
    assert_eq!(fold(&[]).unwrap().current_step(), None);
    let s = fold(&[steps(1, &[1, 2, 3]), tick(2, 1, "Public"), failed(3, 2, "Public")]).unwrap();
    assert_eq!(s.current_step().map(|c| c.id), Some(3));
    let s = fold(&[steps(1, &[1]), tick(2, 1, "Public")]).unwrap();
    assert_eq!(s.current_step(), None, "every step done");
}

#[test]
fn a_correction_is_unseen_until_its_seq_is_passed() {
    let c = |seq, t: &str| entry(seq, EntryKind::Correction, json!({"text": t}));
    let s = fold(&[steps(1, &[1]), c(2, "other account"), tick(3, 1, "Public"), c(4, "and 2025")]).unwrap();
    let texts = |seen| s.unseen_corrections(seen).iter().map(|c| c.text.as_str()).collect::<Vec<_>>();
    assert_eq!(texts(0), vec!["other account", "and 2025"]);
    assert_eq!(texts(2), vec!["and 2025"]);
    assert_eq!(texts(4), Vec::<&str>::new());
}

#[test]
fn touched_collects_every_dispatched_steps_classification() {
    // Step 2 failed, step 3 was replanned away after its failure; both count.
    let s = fold(&[
        steps(1, &[1, 2, 3]),
        tick(2, 1, "Personal"),
        failed(3, 2, "ClinicalConfidential"),
        failed(4, 3, "Secret"),
        steps(5, &[4]),
    ])
    .unwrap();
    assert_eq!(s.touched, vec![DataClass::Personal, DataClass::ClinicalConfidential, DataClass::Secret]);
}

#[test]
fn a_malformed_payload_is_an_error_not_a_guess() {
    // Missing field, unknown field, wrong type: each refused, naming the entry.
    for bad in [
        json!({"step": 1, "note": "n", "summary": "s", "findings": []}),
        json!({"step": 1, "note": "n", "summary": "s", "findings": [], "classification": "Public", "extra": 1}),
        json!({"step": "one", "note": "n", "summary": "s", "findings": [], "classification": "Public"}),
    ] {
        let err = fold(&[steps(1, &[1]), entry(2, EntryKind::Tick, bad)]).unwrap_err();
        assert_eq!((err.seq, err.kind), (2, "tick"));
        assert!(err.detail.starts_with("malformed payload"), "{err}");
    }
}

#[test]
fn a_tick_for_an_unlisted_or_finished_step_is_an_error() {
    assert!(fold(&[steps(1, &[1]), tick(2, 9, "Public")]).unwrap_err().detail.contains("no step 9"));
    let err = fold(&[steps(1, &[1, 2]), tick(2, 1, "Public"), tick(3, 1, "Public")]).unwrap_err();
    assert!(err.detail.contains("already Done"), "{err}");
}

#[test]
fn only_a_correction_may_follow_the_end() {
    let answer = entry(3, EntryKind::Answer, json!({"body": "done"}));
    let s = fold(&[steps(1, &[1]), tick(2, 1, "Public"), answer.clone(),
                   entry(4, EntryKind::Correction, json!({"text": "late"}))]).unwrap();
    assert!(s.terminal);
    assert_eq!(s.corrections.len(), 1);
    let err = fold(&[steps(1, &[1, 2]), answer, tick(4, 2, "Public")]).unwrap_err();
    assert!(err.detail.contains("after the task ended"), "{err}");
}

#[test]
fn a_partial_tick_keeps_the_step_pending() {
    let mut t = tick(2, 1, "Personal");
    t.payload["partial"] = json!(true);
    let s = fold(&[steps(1, &[1, 2]), t, tick(3, 1, "Personal")]).unwrap();
    assert_eq!(s.findings.len(), 2, "both ticks' findings are kept");
    assert_eq!(ids_with(&s, StepStatus::Done), vec![1], "the full tick closes it");
}

/// Step 1's note as it is shown.
fn shown(s: &NotebookState) -> String {
    s.steps[0].note_text(|n| n).expect("step 1 has a note")
}

/// A late tick (issue 1162) for step `id`.
fn late(seq: i64, id: u32, note: &str, finding: &str, class: &str) -> Entry {
    let mut t = tick(seq, id, class);
    t.payload["late"] = json!(true);
    t.payload["note"] = json!(note);
    t.payload["summary"] = json!(format!("late s{id}"));
    t.payload["findings"] = json!([{"text": finding, "source": "msg-late"}]);
    t
}

#[test]
fn a_late_tick_adds_to_a_done_step_and_replaces_nothing_of_it() {
    let s = fold(&[steps(1, &[1, 2]), tick(2, 1, "Public"), late(3, 1, "more", "f-late", "Personal")]).unwrap();
    assert_eq!(ids_with(&s, StepStatus::Done), vec![1], "still done");
    assert_eq!(s.current_step().map(|c| c.id), Some(2), "and the current step stays open");
    assert_eq!(shown(&s), "n1; later: more", "the first note is kept");
    assert_eq!(s.steps[1].note, None, "the tick is not guessed onto the current step");
    let texts: Vec<&str> = s.findings.iter().map(|f| f.text.as_str()).collect();
    assert_eq!(texts, ["f1", "f-late"]);
    assert_eq!((s.findings[1].step, s.findings[1].classification), (1, DataClass::Personal));
    assert_eq!(s.summary.as_deref(), Some("late s1"), "the summary is the newest tick's");
    assert_eq!(s.touched, vec![DataClass::Public, DataClass::Personal]);
}

#[test]
fn a_late_tick_sent_twice_is_noted_once() {
    // A model that gets no new result tends to send the same tick again.
    // Findings have a budget (`findings_full`), so a copy must not fill it.
    let again = |seq| late(seq, 1, "more", "f-late", "Public");
    let mut blank = again(5);
    blank.payload["note"] = json!("  ");
    let s = fold(&[steps(1, &[1, 2]), tick(2, 1, "Public"), again(3), again(4), blank]).unwrap();
    assert_eq!(shown(&s), "n1; later: more");
    assert_eq!(s.findings.len(), 2, "{:?}", s.findings);
    // A step whose own note is blank takes the late one as it is.
    let mut bare = tick(2, 1, "Public");
    bare.payload["note"] = json!("");
    let s = fold(&[steps(1, &[1, 2]), bare, again(3)]).unwrap();
    assert_eq!(shown(&s), "more");
    // A note that is only a part of an earlier one is a note of its own, and
    // so is a finding with the same text from another source.
    let mut other = late(3, 1, "n", "f1", "Public");
    other.payload["findings"][0]["source"] = json!("msg-2");
    let s = fold(&[steps(1, &[1, 2]), tick(2, 1, "Public"), other]).unwrap();
    assert_eq!(shown(&s), "n1; later: n");
    assert_eq!(s.findings.len(), 2);
}

#[test]
fn a_late_tick_that_sends_the_notes_back_adds_only_what_is_new() {
    let seq_of = |notes: &[&str]| {
        let mut entries = vec![steps(1, &[1, 2]), tick(2, 1, "Public")];
        entries.extend(notes.iter().enumerate().map(|(i, n)| late(3 + i as i64, 1, n, "f", "Public")));
        shown(&fold(&entries).unwrap())
    };
    assert_eq!(seq_of(&["n1"]), "n1", "the step's own note again");
    assert_eq!(seq_of(&["a", "b", "a", "n1"]), "n1; later: a; later: b", "any earlier one again");
    // The prompt shows the joined note: sent back whole, it doubled each time.
    assert_eq!(seq_of(&["a", "n1; later: a", "n1; later: a"]), "n1; later: a");
    assert_eq!(seq_of(&["a", "n1; later: a; later: b"]), "n1; later: a; later: b", "the new part is kept");
}

#[test]
fn a_finding_sent_again_under_another_step_is_kept_once_with_its_class() {
    let mut again = late(4, 1, "more", "f2", "Secret");
    again.payload["findings"][0]["source"] = json!("msg-1");
    let mut second = tick(3, 2, "Personal");
    second.payload["findings"] = json!([{"text": "f2", "source": "msg-1"}]);
    let s = fold(&[steps(1, &[1, 2]), tick(2, 1, "Public"), second, again]).unwrap();
    let found: Vec<_> = s.findings.iter().map(|f| (f.text.as_str(), f.step, f.classification)).collect();
    assert_eq!(found, [("f1", 1, DataClass::Public), ("f2", 2, DataClass::Personal)]);
    assert_eq!(s.touched.last(), Some(&DataClass::Secret), "the ceiling still counts the tick's class");
}

#[test]
fn a_late_tick_never_puts_an_old_summary_back() {
    let with = |seq, summary: &str| {
        let mut t = late(seq, 1, "more", "f", "Public");
        t.payload["summary"] = json!(summary);
        t
    };
    let first = tick(2, 1, "Public").payload["summary"].as_str().unwrap().to_string();
    let second = tick(3, 2, "Public").payload["summary"].as_str().unwrap().to_string();
    assert_ne!(first, second, "test precondition");
    let after = |late: Entry| {
        fold(&[steps(1, &[1, 2, 3]), tick(2, 1, "Public"), tick(3, 2, "Public"), late]).unwrap().summary.unwrap()
    };
    assert_eq!(after(with(4, &first)), second, "step 1's tick sent again");
    assert_eq!(after(with(4, "  ")), second, "a blank one says nothing");
    assert_eq!(after(with(4, "newer")), "newer");
}

#[test]
fn a_late_tick_is_only_for_a_done_step() {
    for before in [vec![steps(1, &[1, 2])], vec![steps(1, &[1, 2]), failed(2, 1, "Public")]] {
        let mut entries = before;
        entries.push(late(9, 1, "more", "f", "Public"));
        let err = fold(&entries).unwrap_err();
        assert!(err.detail.contains("late tick for step 1, which is not done"), "{err}");
    }
    assert!(fold(&[steps(1, &[1]), late(2, 9, "n", "f", "Public")]).unwrap_err().detail.contains("no step 9"));
}

/// A tick without a summary, or with a blank one, leaves the one before
/// (issue 1165): a summary is what the next turns know of the work so far, and
/// an empty one would take it away.
#[test]
fn a_tick_without_a_summary_keeps_the_one_before() {
    for blank in ["", " \n"] {
        let mut second = tick(3, 2, "Public");
        second.payload["summary"] = json!(blank);
        let s = fold(&[steps(1, &[1, 2, 3]), tick(2, 1, "Public"), second]).unwrap();
        assert_eq!(s.summary.as_deref(), Some("s1"), "{blank:?}");
        assert_eq!(s.steps[1].note.as_deref(), Some("n2"), "the tick itself counts");
    }
    let mut first = tick(2, 1, "Public");
    first.payload["summary"] = json!("");
    assert_eq!(fold(&[steps(1, &[1, 2]), first]).unwrap().summary, None, "none yet: none to keep");
}
