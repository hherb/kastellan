//! Notebook entry payloads, and the pure fold of a task's entries into its
//! current notebook (#922).
//!
//! Every row in `task_notebook` has a `kind` and a JSON `payload`; the types
//! here are those payloads, one per kind. [`fold`] replays a task's rows in
//! `seq` order and returns what the notebook says *now*: the step list with
//! each step's status, the progress summary, the findings so far, the
//! operator's corrections, and the classification of every step's data.
//!
//! The fold is strict. A payload that does not decode, a tick for a step
//! that is not listed or not pending (a full tick may close a failed one, and
//! a tick marked `late` adds to a done one), or a step list naming one id
//! twice is a [`FoldError`] — the loop then fails the task in words rather
//! than guess what the notebook meant.

use kastellan_db::notebook::{Entry, EntryKind};
use serde::{de::DeserializeOwned, Deserialize, Serialize};

use crate::cassandra::types::DataClass;

/// One step of the model's plan: what it is for, which tool it expects to
/// use, and what "done" means.
///
/// Models echo back the shape they are shown, so the keys only the render
/// adds (`status`, `note`) are read and ignored — the notebook owns them —
/// while any other unknown key is still refused (DGX tasks 259, 267).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StepSpec {
    pub id: u32,
    pub purpose: String,
    pub tool: String,
    pub done_when: String,
    #[serde(default, rename = "status", skip_serializing)]
    pub echoed_status: Option<serde_json::Value>,
    #[serde(default, rename = "note", skip_serializing)]
    pub echoed_note: Option<serde_json::Value>,
}

/// A fact the answer needs, as the model wrote it, and where it came from
/// (a message id, an attachment, a URL). A `step` echoed from the render is
/// ignored: the tick's own step is the one recorded.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FindingSpec {
    pub text: String,
    pub source: String,
    #[serde(default, rename = "step", skip_serializing)]
    pub echoed_step: Option<serde_json::Value>,
}

/// A payload as the row it is written as. Writers build entries through
/// these types, so a field name the fold would refuse does not compile.
pub(crate) fn entry<T: Serialize>(payload: T) -> serde_json::Value {
    serde_json::to_value(payload).expect("a notebook payload is plain JSON (strings, numbers, enums)")
}

/// `steps`: the first step list, or a replan replacing the pending steps.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StepsPayload {
    pub steps: Vec<StepSpec>,
}

/// `tick`: a step done. `classification` is set **by the loop** from the
/// step's dispatched call, never by the model (a late tick: the highest class
/// the task has touched, `run/class.rs`).
///
/// `partial` marks a progress tick: the reply also calls the **same** step
/// again (the next message of several, the next page), so the note, findings
/// and summary are kept but the step stays pending (DGX task 264).
///
/// `late` marks a tick of a step that was already done (issue 1162): it adds
/// to that step's note and to the findings, and renews the summary; the step
/// stays done ([`NotebookState::apply_tick`]). Set by the loop, never
/// by the model, and written out, so that a done step ticked twice for any
/// other reason is still an error of the fold. Never beside `partial`: a reply
/// that calls a done step is refused.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TickPayload {
    pub step: u32,
    pub note: String,
    pub findings: Vec<FindingSpec>,
    pub summary: String,
    pub classification: DataClass,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub partial: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub late: bool,
}

/// What stands between a done step's own note and the late ones where they
/// are shown.
const LATER: &str = "; later: ";

/// `failed_step`: the step's call was refused or failed. Its data still
/// counts towards the answer's ceiling (C1), so it carries a classification
/// like a tick does.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct FailedStepPayload {
    pub step: u32,
    pub code: String,
    pub detail: String,
    pub classification: DataClass,
}

/// `correction`: text the operator added while the task runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CorrectionPayload {
    pub text: String,
}

/// `answer`: the final answer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AnswerPayload {
    pub body: String,
}

/// `infeasible`: why the task cannot be done.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct InfeasiblePayload {
    pub reason: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StepStatus {
    Pending,
    Done,
    Failed,
}

/// A step in the current list, with its status and (once ticked) its note.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Step {
    pub spec: StepSpec,
    pub status: StepStatus,
    /// The step's own note. What is shown is [`Step::note_text`].
    pub note: Option<String>,
    /// What late ticks added to it, in order; only a done step has any.
    pub late_notes: Vec<String>,
}

impl Step {
    fn pending(spec: StepSpec) -> Self {
        Self { spec, status: StepStatus::Pending, note: None, late_notes: Vec::new() }
    }

    /// The step's note with the late ones after it, each passed through
    /// `show`. One by one, as each landed: the planner-text screen adds up
    /// what it finds in a text, so the joined one could be withheld although
    /// no part was blocked (and so none was audited), and a late note that is
    /// blocked would take the step's own with it.
    pub(crate) fn note_text(&self, show: impl Fn(&str) -> &str) -> Option<String> {
        let own = self.note.as_deref()?;
        let own = (!own.trim().is_empty() || self.late_notes.is_empty()).then_some(own);
        let parts: Vec<&str> = own.into_iter().chain(self.late_notes.iter().map(String::as_str)).map(show).collect();
        Some(parts.join(LATER))
    }
}

/// A finding, with the step it was ticked under and that tick's
/// classification (a late tick's may be higher than the step's own).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Finding {
    pub text: String,
    pub source: String,
    pub step: u32,
    pub classification: DataClass,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Correction {
    pub seq: i64,
    pub text: String,
}

/// What a task's notebook says now. Built only by [`fold`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct NotebookState {
    pub steps: Vec<Step>,
    /// The model's own progress summary, from the latest tick that has one
    /// (not from a late one that only repeats an earlier tick's).
    pub summary: Option<String>,
    /// The summaries it replaced: how a late tick's repeat is known.
    pub past_summaries: Vec<String>,
    pub findings: Vec<Finding>,
    /// In `seq` order.
    pub corrections: Vec<Correction>,
    /// The classification of every ticked or failed step's data (C1).
    pub touched: Vec<DataClass>,
    /// An `answer`, `infeasible` or `cancelled` entry was written.
    pub terminal: bool,
    /// The highest `seq` folded; 0 for an empty notebook.
    pub last_seq: i64,
}

impl NotebookState {
    /// The step the task is working on: the first one still pending.
    pub(crate) fn current_step(&self) -> Option<&StepSpec> {
        self.steps.iter().find(|s| s.status == StepStatus::Pending).map(|s| &s.spec)
    }

    /// Whether step `id` is listed and done: a tick for it is a late one.
    pub(crate) fn is_done(&self, id: u32) -> bool {
        self.steps.iter().any(|s| s.spec.id == id && s.status == StepStatus::Done)
    }

    /// The corrections written after `seen_seq` — the ones the model has not
    /// been shown yet.
    pub(crate) fn unseen_corrections(&self, seen_seq: i64) -> &[Correction] {
        let first = self.corrections.partition_point(|c| c.seq <= seen_seq);
        &self.corrections[first..]
    }
}

impl NotebookState {
    /// A step list: the first, or a replan. It replaces every pending step
    /// and keeps what is finished (D4). Models re-send the whole list when
    /// they replan (DGX task 259), so a listed id that is already finished is
    /// read, not refused: a **done** step stays done (re-listing it changes
    /// nothing), and a **failed** step listed again is retried — pending once
    /// more, in its place. One id listed twice in the same list is refused.
    /// Shared by [`fold`] and the reply check, so a reply is accepted only if
    /// the entry it becomes will fold.
    pub(crate) fn apply_steps(&mut self, specs: Vec<StepSpec>) -> Result<(), String> {
        let mut ids = std::collections::HashSet::new();
        if let Some(dup) = specs.iter().find(|s| !ids.insert(s.id)) {
            return Err(format!("step id {} is listed twice", dup.id));
        }
        self.steps.retain(|s| s.status != StepStatus::Pending);
        for spec in specs {
            match self.steps.iter_mut().find(|s| s.spec.id == spec.id) {
                Some(done) if done.status == StepStatus::Done => {}
                Some(failed) => *failed = Step::pending(spec),
                None => self.steps.push(Step::pending(spec)),
            }
        }
        Ok(())
    }

    /// A step done (or, `partial`, progress on it): its note, findings, the
    /// new summary, and its data's classification. The step must be listed
    /// and pending; a partial tick leaves it pending. A full tick may also
    /// close a **failed** step — its call failed but the model found what it
    /// was for another way (DGX task 283: a message with no attachment whose
    /// body already held the facts). A tick marked `late` is for a **done**
    /// step only ([`Self::apply_late_tick`]).
    pub(crate) fn apply_tick(&mut self, p: TickPayload) -> Result<(), String> {
        if p.late {
            return self.apply_late_tick(p);
        }
        let step = step_mut(self, p.step, !p.partial)?;
        if !p.partial {
            step.status = StepStatus::Done;
        }
        step.note = Some(p.note);
        self.findings.extend(p.findings.into_iter().map(|f| Finding {
            text: f.text,
            source: f.source,
            step: p.step,
            classification: p.classification,
        }));
        self.renew_summary(p.summary);
        self.touched.push(p.classification);
        Ok(())
    }

    /// A tick of a step that is already done (issue 1162). The step stays
    /// done and keeps its own note, with the late one after it; the findings
    /// are added and the summary is the new one, as with any tick.
    ///
    /// The tick is not moved to the current step, although it mostly tells
    /// about that one: closing a step on a guess could drop work the model
    /// still wants done.
    ///
    /// A model that got nothing new tends to send an earlier tick again, or
    /// the step's note as it was shown, late parts and all. So only what is
    /// not there yet is taken: each part of the note, each finding (text and
    /// source, under whichever step; it keeps the class it came with), and a
    /// summary no earlier tick had. Without that a copy would use up the
    /// findings' budget, double the note each time, and put an old summary
    /// back in place of the newest.
    fn apply_late_tick(&mut self, p: TickPayload) -> Result<(), String> {
        let Some(step) = self.steps.iter_mut().find(|s| s.spec.id == p.step) else {
            return Err(format!("no step {} is listed", p.step));
        };
        if step.status != StepStatus::Done {
            return Err(format!("a late tick for step {}, which is not done", p.step));
        }
        for part in p.note.split(LATER).map(str::trim).filter(|n| !n.is_empty()) {
            let own = step.note.iter().flat_map(|n| n.split(LATER)).map(str::trim);
            if !own.chain(step.late_notes.iter().map(String::as_str)).any(|n| n == part) {
                step.late_notes.push(part.to_string());
            }
        }
        for f in p.findings {
            if !self.findings.iter().any(|h| h.text == f.text && h.source == f.source) {
                self.findings.push(Finding { text: f.text, source: f.source, step: p.step, classification: p.classification });
            }
        }
        if !self.past_summaries.contains(&p.summary) {
            self.renew_summary(p.summary);
        }
        self.touched.push(p.classification);
        Ok(())
    }

    /// Put `summary` in place of the one before; a blank one says nothing, so
    /// the one before stands (issue 1165).
    fn renew_summary(&mut self, summary: String) {
        if summary.trim().is_empty() {
            return;
        }
        self.past_summaries.extend(self.summary.replace(summary));
    }
}

/// Why a notebook could not be read. The loop fails the task with it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("task notebook entry {seq} ({kind}): {detail}")]
pub(crate) struct FoldError {
    pub seq: i64,
    pub kind: &'static str,
    pub detail: String,
}

/// Replay `entries` (in `seq` order) into the notebook they describe. Pure.
pub(crate) fn fold(entries: &[Entry]) -> Result<NotebookState, FoldError> {
    let mut state = NotebookState::default();
    for entry in entries {
        let fail = |detail: String| FoldError { seq: entry.seq, kind: entry.kind.as_str(), detail };
        // Only a correction may land after the end: the operator can type
        // one while the last turn is still writing its answer.
        if state.terminal && entry.kind != EntryKind::Correction {
            return Err(fail("an entry after the task ended".into()));
        }
        match entry.kind {
            EntryKind::Steps => {
                let p: StepsPayload = decode(entry).map_err(fail)?;
                state.apply_steps(p.steps).map_err(fail)?;
            }
            EntryKind::Tick => {
                let p: TickPayload = decode(entry).map_err(fail)?;
                state.apply_tick(p).map_err(fail)?;
            }
            EntryKind::FailedStep => {
                let p: FailedStepPayload = decode(entry).map_err(fail)?;
                step_mut(&mut state, p.step, false).map_err(fail)?.status = StepStatus::Failed;
                state.touched.push(p.classification);
            }
            EntryKind::Correction => {
                let p: CorrectionPayload = decode(entry).map_err(fail)?;
                state.corrections.push(Correction { seq: entry.seq, text: p.text });
            }
            EntryKind::Answer => {
                decode::<AnswerPayload>(entry).map_err(fail)?;
                state.terminal = true;
            }
            EntryKind::Infeasible => {
                decode::<InfeasiblePayload>(entry).map_err(fail)?;
                state.terminal = true;
            }
            EntryKind::Cancelled => state.terminal = true,
        }
        state.last_seq = entry.seq;
    }
    Ok(state)
}

fn decode<T: DeserializeOwned>(entry: &Entry) -> Result<T, String> {
    serde_json::from_value(entry.payload.clone()).map_err(|e| format!("malformed payload: {e}"))
}

/// The pending step `id` — a tick or a failure for a step already finished
/// is as wrong as one for a step never listed. `or_failed` also accepts a
/// failed step: a full tick for one says it was done another way.
fn step_mut(state: &mut NotebookState, id: u32, or_failed: bool) -> Result<&mut Step, String> {
    let step = state.steps.iter_mut().find(|s| s.spec.id == id).ok_or_else(|| format!("no step {id} is listed"))?;
    match step.status {
        StepStatus::Pending => Ok(step),
        StepStatus::Failed if or_failed => Ok(step),
        done => Err(format!("step {id} is already {done:?}")),
    }
}

#[cfg(test)]
mod tests;
