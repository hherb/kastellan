//! The sorting half of a sift (#922, §6.2 step 3): each item in list order is
//! shown to the sorter, and its decision counted. Moved out of `run.rs`,
//! which plans the reads before it and writes the scrapbook after it.
//!
//! What is counted is always a **prefix** of the list: the items looked at
//! are the first `looked_at`, so a sift that stops early can say where the
//! next one goes on (`next_from`). An item the sorter failed on is not
//! counted, whatever was decided about items after it.

use std::collections::BTreeMap;
use std::ops::Range;
use std::time::Instant;

use kastellan_db::scrapbook::{NewRow, RowKind};
use serde_json::{json, Value};

use super::super::item_views::{ItemViews, ReadsMade};
use super::super::params::SiftParams;
use super::super::sorter::{parse_sort_reply, sorter_message, SortReply, Sorter, SORTER_ITEM_CAP};
use super::super::summary::Stop;
use super::super::table::Counts;
use super::rows::{audit_blocks, row_error};
use super::sort_call::sort_item;
use super::{source_of, SiftRun};
use crate::cassandra::types::DataClass;
use crate::scheduler::inner_loop::{InnerLoopError, TaskContext};

/// What sorting needs besides the items: the sift, as `run_sift` checked it.
pub(super) struct Sorting<'a> {
    pub run: &'a SiftRun<'a>,
    pub sorter: &'a dyn Sorter,
    pub params: &'a SiftParams,
    /// The tool whose output the items are.
    pub tool: &'a str,
    /// The reads made for the items.
    pub made: &'a ReadsMade,
    /// The class the scrapbook rows are written at.
    pub class: DataClass,
    /// The planner's step, for the audit row of an item the screen blocks.
    pub step: u32,
}

/// What sorting came to, for the scrapbook, the summary and `sift.finished`.
#[derive(Default)]
pub(super) struct Sorted {
    pub counts: Counts,
    /// The kept and withheld items, in list order.
    pub rows: Vec<NewRow>,
    pub stopped: Option<Stop>,
    pub sorter_calls: u32,
    /// How many of those calls failed.
    pub failed_calls: u32,
    /// Sorter calls made a second time because the backend could not read the
    /// first one's reply (issue 1117); they are in `sorter_calls` too. What
    /// the backend said of the newest one is kept, capped like `sorter_error`.
    pub sorter_retries: u32,
    pub sorter_retry_error: Option<String>,
    /// Why the sorter failed, for `sift.finished` (#956), capped like a
    /// `plan.formulate_failed` row's (`row_error`).
    pub sorter_error: Option<String>,
    /// Items decided without a read although reads were asked for.
    pub unread: usize,
    /// Each failed read's code, counted for the items looked at — or, on a
    /// `ReadsFailed` stop, for every read made (#956).
    pub read_errors: BTreeMap<String, usize>,
    /// Why each undecided item is so, for `sift.finished` (#1037).
    pub undecided_reasons: BTreeMap<&'static str, usize>,
    /// A failed cancel check stops sorting; the rows kept so far are still
    /// written before the task fails with it (#956).
    pub failure: Option<InnerLoopError>,
}

impl Sorted {
    /// Count an item as looked at, with its failed reads. Called only once
    /// the item is decided or withheld: the one the sorter fails on is not.
    fn count(&mut self, views: &ItemViews, unread: bool) {
        self.counts.looked_at += 1;
        self.counts.failed_reads += usize::from(!views.failed.is_empty());
        self.unread += usize::from(unread);
        for code in &views.failed {
            *self.read_errors.entry(code.clone()).or_default() += 1;
        }
    }

}

impl Sorting<'_> {
    /// Sort `items`, each with its reads (`per_item`, same order), until the
    /// list ends or something stops it.
    pub(super) async fn sort(&self, ctx: &TaskContext, items: &[Value], per_item: &[Range<usize>]) -> Sorted {
        let mut out = Sorted::default();
        for (item, reads) in items.iter().zip(per_item) {
            if self.must_stop(ctx, &mut out).await {
                break;
            }
            let views = self.views(ctx, item, reads);
            if !views.blocks.is_empty() {
                self.withhold(ctx, &mut out, item, reads, &views).await;
                continue;
            }
            if !self.sort_alone(ctx, &mut out, item, reads, &views).await {
                break;
            }
        }
        out
    }

    /// Does the sift end here: the deadline passed, the operator cancelled,
    /// or that could not be checked? Records why in `out`. An operator's
    /// cancel is seen between items, as between steps.
    async fn must_stop(&self, ctx: &TaskContext, out: &mut Sorted) -> bool {
        if past_deadline(ctx) {
            out.stopped = Some(Stop::Time);
            return true;
        }
        match kastellan_db::tasks::observe_state(self.run.pool, ctx.task_id).await {
            Ok(state) if state == "cancelled" => out.stopped = Some(Stop::Cancelled),
            Ok(_) => return false,
            Err(e) => out.failure = Some(e.into()),
        }
        true
    }

    /// `item` and its reads as the sorter is shown them, screened and capped.
    fn views(&self, ctx: &TaskContext, item: &Value, reads: &Range<usize>) -> ItemViews {
        let cap = SORTER_ITEM_CAP / (1 + reads.len());
        self.made.item_views(self.run.dispatcher, ctx.task_id, self.tool, item, reads.clone(), cap)
    }

    /// A read was asked for but none was made for this item (no read in the
    /// list applied to it): say so, or the planner takes it as read.
    fn is_unread(&self, reads: &Range<usize>) -> bool {
        !self.params.read.is_empty() && reads.is_empty()
    }

    fn row(&self, kind: RowKind, item: &Value, fields: Value) -> NewRow {
        NewRow { kind, source: source_of(item, self.tool), fields, classification: self.class.as_pascal_str().into() }
    }

    /// An item the screen blocked: never shown to the sorter. Screened at the
    /// sorter's own cap, which can block where the planner's view of the same
    /// result did not: audited here.
    async fn withhold(&self, ctx: &TaskContext, out: &mut Sorted, item: &Value, reads: &Range<usize>, views: &ItemViews) {
        audit_blocks(self.run.pool, ctx.task_id, self.step, "sift_item", &views.blocks).await;
        out.count(views, self.is_unread(reads));
        out.counts.withheld += 1;
        out.rows.push(self.row(RowKind::Withheld, item, json!({})));
    }

    /// Ask the sorter about one item, and count what it decided. `false`:
    /// the sorter failed, and the sift stops at this item.
    ///
    /// A sorter that cannot be reached will not be reached for the next item
    /// either: stop, rather than spend the deadline on it. This item is not
    /// counted, so `next_from` is where it is. The call's timeout is cut to
    /// the time left, so a failure past the deadline is the deadline's stop
    /// (PR #1036 review).
    async fn sort_alone(&self, ctx: &TaskContext, out: &mut Sorted, item: &Value, reads: &Range<usize>, views: &ItemViews) -> bool {
        let p = self.params;
        // One call, or two when the backend could not read the first reply.
        let sorted = sort_item(self.sorter, ctx, sorter_message(&p.keep_if, &p.fields, self.run.now, &views.views)).await;
        out.sorter_calls += sorted.calls();
        out.failed_calls += sorted.failed();
        if let Some(e) = &sorted.unread {
            out.sorter_retries += 1;
            out.sorter_retry_error = Some(row_error(e));
        }
        let raw = match sorted.reply {
            Ok(raw) => raw,
            Err(e) => {
                tracing::warn!(task_id = ctx.task_id, error = %e, "sift: the sorter failed; stopping the sift");
                out.stopped = Some(if past_deadline(ctx) { Stop::Time } else { Stop::SorterFailed });
                out.sorter_error = Some(row_error(&e));
                return false;
            }
        };
        out.count(views, self.is_unread(reads));
        match parse_sort_reply(&raw.text, &p.fields) {
            SortReply::Yes(fields) => {
                out.counts.kept += 1;
                out.rows.push(self.row(RowKind::Kept, item, Value::Object(fields)));
            }
            SortReply::No => {}
            SortReply::Undecided => {
                // The reply's words stay out of the log: they restate the item.
                let why = raw.end.undecided_reason();
                tracing::warn!(task_id = ctx.task_id, raw_len = raw.text.len(), why, "sift: a sorter reply gave no decision; undecided");
                out.counts.undecided += 1;
                *out.undecided_reasons.entry(why).or_default() += 1;
            }
        }
        true
    }
}

fn past_deadline(ctx: &TaskContext) -> bool {
    ctx.deadline.is_some_and(|d| Instant::now() >= d)
}
