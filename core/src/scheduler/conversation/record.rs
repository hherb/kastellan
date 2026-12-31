//! What a finished channel turn leaves for the next turn (#701).
//!
//! Pure and infallible: a deterministic function of the plans a task
//! accumulated and the floor it ended at. No I/O and no failure mode — a task
//! must never fail because its record could not be built.

use serde::{Deserialize, Serialize};

use crate::cassandra::types::DataClass;
use crate::scheduler::inner_loop::result_view;
use crate::scheduler::inner_loop::{PlanRecord, StepOutcome};

/// Most bytes of one call's `parameters`, as [`result_view::render`] measures
/// them. Large enough for the `{message_id, filename}` shape that motivated
/// this, and for a short query string.
pub(crate) const CALL_PARAMS_CAP: usize = 1024;

/// Most characters of the planner's own `returns` note. The note is what ties
/// a call to the thing it produced ("The extracted text from the FHZ4XR
/// e-ticket PDF"), so it earns a line, but not a paragraph.
pub(crate) const RETURNS_MAX_CHARS: usize = 256;

/// Most calls one turn records, oldest dropped first.
pub(crate) const CALLS_PER_TURN: usize = 16;

/// Most serialised bytes one turn's record may occupy in `tasks.turn_record`.
pub(crate) const TURN_RECORD_CAP: usize = 8 * 1024;

/// Most scrapbooks one turn records, oldest dropped first, and most
/// characters of one field name in them (#922). A sift refuses a longer
/// name (`sift::params`), so the clamp below never cuts one in practice.
pub(crate) const SCRAPBOOKS_PER_TURN: usize = 8;
pub(crate) const FIELD_NAME_MAX_CHARS: usize = 64;

/// One tool call a turn made successfully.
///
/// `parameters` is the planner's own input to the call, pruned by
/// [`result_view::render`] so identifiers stay whole. The **result** is
/// deliberately absent: the next turn needs the id that was passed, not the
/// body that came back, and keeping results out means no tool output crosses a
/// task boundary.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct TurnCall {
    pub(crate) tool: String,
    pub(crate) method: String,
    pub(crate) parameters: serde_json::Value,
    pub(crate) returns: String,
}

/// The record one finished channel turn leaves behind.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct TurnRecord {
    pub(crate) calls: Vec<TurnCall>,
    /// How many calls were dropped to fit the caps. Serialised as
    /// `_omitted_calls`, and omitted entirely when zero: absence and loss must
    /// not render identically, so a reader that sees no key knows nothing was
    /// cut.
    #[serde(rename = "_omitted_calls", default, skip_serializing_if = "is_zero")]
    pub(crate) omitted_calls: usize,
    /// The most sensitive class this turn touched: the max of the task's final
    /// floor and every dispatched step's declared classification. The next
    /// turn inherits it (see [`super::floor`]).
    pub(crate) data_class: DataClass,
    /// The scrapbooks this turn's sifts left (#922, S6): a follow-up may sift
    /// one or show it as a table instead of searching again. Absent in a
    /// record stored before them, and when there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) scrapbooks: Vec<TurnScrapbook>,
    /// How many scrapbooks were dropped to fit the caps, as
    /// `_omitted_scrapbooks`, absent when zero (as `_omitted_calls`).
    #[serde(rename = "_omitted_scrapbooks", default, skip_serializing_if = "is_zero")]
    pub(crate) omitted_scrapbooks: usize,
}

/// One scrapbook a turn left: its ref, the criterion and fields it was made
/// with, how many rows it kept, and the sift it continues. The rows stay in
/// the database. When the screen withheld the model-written parts of the
/// sift's summary, its criterion and fields are absent here too and
/// `sample_withheld` is true (#956), the key the summary itself used; the
/// ref and count still hold.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct TurnScrapbook {
    pub(crate) scrapbook: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub(crate) criterion: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) fields: Vec<String>,
    pub(crate) rows: usize,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) sample_withheld: bool,
    /// The sift this one went on from (its summary's code-written
    /// `continues`), so a later turn's table naming a chain's last link
    /// shows every link (#956). Absent when it continues none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) continues: Option<String>,
    /// The span of its list the sift judged: from item `from` (absent when
    /// 0), `looked_at` items, with `remaining` (absent when 0) left after
    /// them — code-written, so a later turn's table counts what the sift
    /// looked at rather than the rows it kept (#956). In a record stored
    /// before these, `looked_at` is `None` (and the others 0).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub(crate) from: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) looked_at: Option<usize>,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub(crate) remaining: usize,
    /// The sift's search has further pages that no sift of its question began
    /// (issue 1157): without it `looked_at` reads as the whole search. Absent
    /// when false, and in a record stored before it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) more_pages: bool,
    /// The list the sift went over, as an opaque code-written key
    /// ([`SiftParams::list_key`](crate::scheduler::notebook::sift::params::SiftParams::list_key)):
    /// a later turn's table counts two sifts with the same key as one list
    /// (issue 1058). Absent when the sift's parameters or its scrapbook's
    /// name do not parse, and in a record stored before it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) list: Option<String>,
}

/// The scrapbook a sift's recorded result names, if `record`, one of `plans`, is a sift.
fn scrapbook_of(plans: &[PlanRecord], record: &PlanRecord) -> Option<TurnScrapbook> {
    use crate::scheduler::notebook::sift::SIFT_TOOL;
    let (Some(step), Some(StepOutcome::Ok(v))) = (record.plan.steps.first(), record.outcomes().first()) else {
        return None;
    };
    if step.tool != SIFT_TOOL {
        return None;
    }
    let fields: Vec<String> = serde_json::from_value(v["fields"].clone()).unwrap_or_default();
    Some(TurnScrapbook {
        scrapbook: v["scrapbook"].as_str()?.to_string(),
        criterion: clamp_chars(v["criterion"].as_str().unwrap_or_default(), RETURNS_MAX_CHARS),
        fields: fields.iter().map(|f| clamp_chars(f, FIELD_NAME_MAX_CHARS)).collect(),
        rows: v["kept"].as_u64().unwrap_or(0) as usize,
        sample_withheld: v["sample_withheld"].as_bool().unwrap_or(false),
        continues: v["continues"].as_str().map(String::from),
        from: step.parameters["from"].as_u64().unwrap_or(0) as usize,
        looked_at: v["looked_at"].as_u64().map(|n| n as usize),
        remaining: v["remaining"].as_u64().unwrap_or(0) as usize,
        more_pages: crate::scheduler::notebook::sift::chain::pages_left(plans, v["scrapbook"].as_str()?).unwrap_or(false),
        list: list_key(plans, v["scrapbook"].as_str()?),
    })
}

/// The key of the list this run's sift `name` went over (issue 1058); `None`
/// when its parameters or its name do not parse.
fn list_key(plans: &[PlanRecord], name: &str) -> Option<String> {
    // Clamped like `criterion`: a step's `items` path is as long as the tool's own key.
    Some(clamp_chars(&crate::scheduler::notebook::sift::chain::span_of(plans, name)?.1, RETURNS_MAX_CHARS))
}

fn is_zero(n: &usize) -> bool {
    *n == 0
}

/// `s` cut to `max_chars` characters plus `…` when longer. Character
/// boundaries, not bytes: cutting a multi-byte character in half would panic.
fn clamp_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        return s.to_string();
    }
    let head: String = s.chars().take(max_chars).collect();
    format!("{head}…")
}

/// Build the record for a finished turn.
///
/// One entry per step whose outcome was `Ok`, in dispatch order. A failed step
/// is left out: an error is not a referent. A step whose *result* the sink
/// screen withheld still contributes its call — the parameters are
/// planner-authored, and the result is not carried either way.
///
/// `final_floor` is the task's floor at the end, which already includes any
/// agent raise and any floor this task itself inherited, so inheritance chains
/// correctly across turns.
pub(crate) fn from_plans(plans: &[PlanRecord], final_floor: DataClass) -> TurnRecord {
    let mut calls: Vec<TurnCall> = Vec::new();
    let mut data_class = final_floor;
    let mut scrapbooks: Vec<TurnScrapbook> = plans.iter().filter_map(|r| scrapbook_of(plans, r)).collect();
    let omitted_scrapbooks = scrapbooks.len().saturating_sub(SCRAPBOOKS_PER_TURN);
    scrapbooks.drain(0..omitted_scrapbooks);

    for record in plans {
        // A sift's reads were never the planner's calls: they raise the
        // class but are no referent (the sift's own call is).
        let sift_reads = record.plan.decision.starts_with(crate::scheduler::notebook::sift::SIFT_READS_DECISION);
        // `outcomes` is index-aligned with `plan.steps`; zip stops at the
        // shorter one, so a plan whose steps were not all dispatched (an early
        // terminal, a cap) contributes only what actually ran.
        for (step, outcome) in record.plan.steps.iter().zip(record.outcomes()) {
            if step.classification.rank() > data_class.rank() {
                data_class = step.classification;
            }
            if sift_reads || matches!(outcome, StepOutcome::Err { .. }) {
                continue;
            }
            calls.push(TurnCall {
                tool: step.tool.clone(),
                method: step.method.clone(),
                parameters: result_view::render(&step.parameters, CALL_PARAMS_CAP),
                returns: clamp_chars(&step.returns, RETURNS_MAX_CHARS),
            });
        }
    }

    // The count cap first: drop the OLDEST calls, because the referent a
    // follow-up asks about is nearly always the most recent thing that
    // happened.
    let over = calls.len().saturating_sub(CALLS_PER_TURN);
    if over > 0 {
        calls.drain(0..over);
    }

    // Then the byte cap, measured rather than estimated: drop the oldest call
    // until the serialised record fits, then the oldest scrapbook. Terminates
    // because a record with neither serialises well under the cap.
    let mut record = TurnRecord { calls, omitted_calls: over, data_class, scrapbooks, omitted_scrapbooks };
    while serialised_len(&record) > TURN_RECORD_CAP {
        if !record.calls.is_empty() {
            record.calls.remove(0);
            record.omitted_calls += 1;
        } else if !record.scrapbooks.is_empty() {
            record.scrapbooks.remove(0);
            record.omitted_scrapbooks += 1;
        } else {
            break;
        }
    }
    record
}

/// Serialised size of `record`, as the prompt and storage budgets count bytes.
/// An unserialisable record is impossible here (no non-string keys, no NaN);
/// were it ever possible it reports `usize::MAX`, which fails closed by
/// dropping calls.
fn serialised_len(record: &TurnRecord) -> usize {
    serde_json::to_value(record)
        .map(|v| result_view::serialised_len(&v))
        .unwrap_or(usize::MAX)
}

#[cfg(test)]
mod tests;
