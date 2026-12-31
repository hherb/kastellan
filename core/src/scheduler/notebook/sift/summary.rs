//! The summary a sift leaves for the planner (#922, K9), and why a sift
//! stopped early. Pure.

use std::collections::BTreeMap;

use kastellan_db::scrapbook::{NewRow, RowKind};
use serde_json::{json, Value};

use super::params::{ScrapRef, SiftParams};
use super::table::{as_stored, distinct_kept, Counts};
use super::next_page::{PagesStop, FETCHED_BY_STEP};
use super::SIFT_TOOL;
use crate::scheduler::inner_loop::result_view::DEFAULT_ITEMS;
use crate::scheduler::inner_loop::{screen_model_text, sorter_view, SinkBlock, WITHHELD_MARKER};

/// The most kept rows the planner is shown: what its view shows of any list
/// ([`DEFAULT_ITEMS`]). Tied to it because a longer list would be cut by
/// the view itself, with a marker where a row is expected, and the rows past
/// the cut would not be in the text the summary's own screen reads.
///
/// It was 3, a sample to judge the criterion by (K9). That left the planner
/// unable to work anything out from what a sift kept: asked for a total of
/// invoices, it had every amount in the scrapbook, saw three, and read the
/// others again one per turn until the deadline (kbench `mail.currently_due`,
/// 2026-12-29, both worlds).
pub(crate) const ROWS_SHOWN: usize = DEFAULT_ITEMS;

/// Why a sift stopped before the end of its list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Stop {
    /// The fast lane's deadline passed.
    Time,
    /// The operator cancelled the task.
    Cancelled,
    /// The sorter could not be reached.
    SorterFailed,
    /// Every read failed, so no item was sorted (#956).
    ReadsFailed,
    /// Review blocked the reads of a page after the first: what the pages
    /// before it kept stands, and the next sift begins at that page.
    Blocked,
    /// The reads plan was blocked, escalated or ended the task: nothing was
    /// sorted (the audit row only; the loop records the plan's own outcome).
    ReadsNotRun,
    /// A database or loop error ended the task mid-sift (the audit row
    /// only: the task fails, so the planner sees no summary, #956).
    Error,
}

impl Stop {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Stop::Time => "time",
            Stop::Cancelled => "cancelled",
            Stop::SorterFailed => "sorter_failed",
            Stop::ReadsFailed => "reads_failed",
            Stop::Blocked => "blocked",
            Stop::ReadsNotRun => "reads_not_run",
            Stop::Error => "error",
        }
    }
}

/// How many reads the sift made, how many items it looked at for which no
/// read was made (a placeholder named no field of the item, or a `*` list
/// held nothing readable), and how many of the first item's reads were cut
/// to fit the cap. `per_read[i]`: the items looked at whose reads came from
/// the sift's read `i` — a read before the one applied fell through, so a
/// misspelled placeholder shows as a read used for no item (review finding).
/// `errors`: each failed read's code, counted (#956). `unread_why`: when
/// every item looked at went unread, which placeholder named nothing in
/// which item, and that item's field names — or that every list was empty
/// or images only ([`super::template::unread_why`], #956). `elements_unread`:
/// list elements of the items looked at that the path after their fan-out
/// read's `*` named nothing in, images not counted
/// ([`super::template::elements_unread`], #956).
pub(crate) struct Reads {
    pub made: usize,
    pub unread: usize,
    pub elements_unread: usize,
    pub cut: usize,
    pub per_read: Vec<usize>,
    pub errors: BTreeMap<String, usize>,
    pub unread_why: Option<String>,
}

impl Reads {
    /// Before the first page, of a sift that names `named` reads.
    pub(crate) fn none(named: usize) -> Self {
        Reads { made: 0, unread: 0, elements_unread: 0, cut: 0, per_read: vec![0; named], errors: BTreeMap::new(), unread_why: None }
    }
}

/// What a sift did not look at: the items of its last page past the ones it
/// took, and, when there is a page after that, the call that fetches it, or
/// the step that already did ([`super::next_page`]). `pages`: how many it
/// went through; `pages_stopped`: why it did not begin the next.
#[derive(Default)]
pub(crate) struct Left {
    pub remaining: usize,
    pub next_page: Option<Value>,
    pub pages: usize,
    pub pages_stopped: Option<PagesStop>,
}

/// What the planner is shown (K9): the ref, the criterion, the counts — with
/// `distinct`, the kept rows a table shows ([`distinct_kept`]) — and the kept
/// rows themselves (`rows`: each one's `fields` and `source`, in the order
/// they were kept), so that it can add them up, compare them or take some
/// out. At most [`ROWS_SHOWN`] are shown; `rows_not_shown` counts the kept
/// rows past those and is absent when every one is shown. A withheld row
/// has no fields to show: it is counted in `withheld` only. `next_page` is
/// the page after this list, once no item of it is left ([`Left`]);
/// `more_pages` says that there is one, also while items of this one are left.
///
/// The rows' values are model-written from tool output, so each is screened
/// (shown as [`WITHHELD_MARKER`] if blocked), and if the whole summary would
/// still fail the record's screen, the model-written and tool-derived parts
/// go (`sample_withheld`, the key's name from when the rows were a sample of
/// three: stored turn records hold it): the ref and the counts must always
/// get through, or the planner can neither show the sift nor run it again.
/// Every block is returned for its audit row.
pub(crate) fn summary(
    scrap: &ScrapRef,
    p: &SiftParams,
    c: &Counts,
    reads: &Reads,
    rows: &[NewRow],
    left: Left,
    stopped: Option<Stop>,
) -> (Value, Vec<SinkBlock>) {
    let Left { remaining, next_page, pages, pages_stopped } = left;
    let mut blocks = Vec::new();
    let kept = || rows.iter().filter(|r| r.kind == RowKind::Kept);
    let shown: Vec<Value> = kept()
        .take(ROWS_SHOWN)
        .map(|r| json!({"fields": screened(&r.fields, &mut blocks), "source": screened(&r.source, &mut blocks)}))
        .collect();
    let not_shown = kept().count() - shown.len();
    let mut s = json!({
        "scrapbook": scrap.to_string(), "criterion": p.keep_if, "fields": p.fields,
        "looked_at": c.looked_at, "kept": c.kept, "withheld": c.withheld, "undecided": c.undecided,
        "failed_reads": c.failed_reads, "reads": reads.made, "unread": reads.unread,
        "distinct": distinct_kept(&as_stored(scrap.task_id, scrap.sift, rows)),
        "remaining": remaining, "rows": shown,
    });
    if not_shown > 0 {
        s["rows_not_shown"] = json!(not_shown);
    }
    if pages > 1 {
        s["pages"] = json!(pages);
    }
    if let Some(why) = pages_stopped {
        s["pages_stopped"] = json!(why.as_str());
    }
    if next_page.is_some() {
        s["more_pages"] = json!(true);
    }
    if remaining > 0 {
        s["next_from"] = json!(p.from + c.looked_at);
    } else if let Some(page) = next_page {
        // Only at the page's end: before it, the way on is `next_from`.
        s["next_page"] = page;
    }
    if reads.per_read.len() > 1 {
        s["items_per_read"] = json!(reads.per_read);
    }
    if !reads.errors.is_empty() {
        s["read_errors"] = json!(reads.errors);
    }
    if reads.cut > 0 {
        s["reads_cut"] = json!(reads.cut);
    }
    if reads.elements_unread > 0 {
        s["elements_unread"] = json!(reads.elements_unread);
    }
    if let Some(why) = &reads.unread_why {
        s["unread_why"] = json!(why);
    }
    if let Some(why) = stopped {
        s["stopped"] = json!(why.as_str());
    }
    if let Err(block) = sorter_view(SIFT_TOOL, &s, SUMMARY_SCREEN_CAP) {
        blocks.push(block);
        if let Some(o) = s.as_object_mut() {
            // `unread_why` lists an item's field names: tool output too.
            // `rows_not_shown` is a count, but beside no rows it would say
            // that some were shown.
            for k in ["rows", "rows_not_shown", "criterion", "fields", "unread_why"] {
                o.remove(k);
            }
            // The call holds the tool's cursor, so it goes too; that there is
            // a next page stays, or the counts read as the whole search's. A
            // step's number is code's own and holds no tool text: it stays.
            if let Some(call) = o.get_mut("next_page").filter(|n| n.get(FETCHED_BY_STEP).is_none()) {
                *call = json!(WITHHELD_MARKER);
            }
        }
        s["sample_withheld"] = json!(true);
    }
    (s, blocks)
}

/// The cap the summary is screened at before it is recorded: above its size
/// (`keep_if` and the field names are bounded by [`parse_params`]; the search's
/// own parameters and cursor in `next_page` are not, but are far below it).
const SUMMARY_SCREEN_CAP: usize = 64 * 1024;

/// `v` with every string in it shown as [`WITHHELD_MARKER`] when the
/// planner-text screen blocks it, the block kept in `blocks`.
fn screened(v: &Value, blocks: &mut Vec<SinkBlock>) -> Value {
    match v {
        Value::String(t) => match screen_model_text(t) {
            Some(b) => {
                blocks.push(b);
                json!(WITHHELD_MARKER)
            }
            None => v.clone(),
        },
        Value::Array(a) => Value::Array(a.iter().map(|x| screened(x, blocks)).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, x)| (k.clone(), screened(x, blocks))).collect()),
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests;
