//! The sorting half of a sift (#922, §6.2 step 3): each item in list order is
//! shown to the sorter, alone or with
//! its neighbours in one call ([`super::super::batch`]), and its decision
//! counted. Moved out of `run.rs`,
//! which plans the reads before it and writes the scrapbook after it.
//!
//! What is counted is always a **prefix** of the list (through all the pages
//! a sift goes through, `pages.rs`): the items looked at
//! are the first `looked_at`, so a sift that stops early can say where the
//! next one goes on (`next_from`). An item the sorter failed on is not
//! counted, and neither is any after it, even one its group's call decided.

use std::collections::BTreeMap;
use std::ops::Range;
use std::time::Instant;

use kastellan_db::scrapbook::{NewRow, RowKind};
use serde_json::{json, Value};

use super::super::batch::{batch_message, group_is_full, parse_batch_reply};
use super::super::item_views::{ItemViews, ReadsMade};
use super::super::params::SiftParams;
use super::super::sorter::{parse_sort_reply, sorter_message, SortReply, Sorter, SorterReply, SORTER_ITEM_CAP};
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
    /// The most items one call decides (`KASTELLAN_SIFT_BATCH`).
    pub batch: usize,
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
    /// Every call made, about one item or several.
    pub sorter_calls: u32,
    /// How many of them were about several items.
    pub group_calls: u32,
    /// Items their group's call gave no decision, so asked about alone.
    pub asked_alone: u32,
    /// Why the newest group call failed, capped like `sorter_error`.
    pub group_error: Option<String>,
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

/// One item of the list, ready for the sorter.
struct Candidate<'a> {
    item: &'a Value,
    /// Its reads' places in the sift's reads.
    reads: &'a Range<usize>,
    /// The item and its reads as the sorter is shown them, screened and capped.
    views: ItemViews,
}

/// What a group's own call came to.
enum Together {
    /// No such call: the group has fewer than two items to sort.
    NotAsked,
    /// Each item's decision, in the group's order. `None`: the call gave
    /// that item none (or failed, or the item is withheld).
    Asked(Vec<Option<SortReply>>),
}

impl Sorting<'_> {
    /// Sort `items`, each with its reads (`per_item`, same order), until the
    /// list ends or something stops it, and add what that comes to to `out`,
    /// which holds the pages before this one. They are taken in groups
    /// ([`group_is_full`]); with one item a group, each is asked about alone.
    pub(super) async fn sort(&self, ctx: &TaskContext, items: &[Value], per_item: &[Range<usize>], out: &mut Sorted) {
        let mut left: &[(&Value, &Range<usize>)] = &items.iter().zip(per_item).collect::<Vec<_>>();
        while !left.is_empty() && !self.must_stop(ctx, out).await {
            let group = self.next_group(ctx, left);
            let together = self.sort_together(ctx, out, &group).await;
            for (i, c) in group.iter().enumerate() {
                if !c.views.blocks.is_empty() {
                    self.withhold(ctx, out, c).await;
                    continue;
                }
                let decided = match &together {
                    Together::NotAsked => None,
                    Together::Asked(d) if d[i].is_some() => d[i].clone(),
                    // The group's call used up time, so the deadline and the
                    // operator's cancel are looked at again before one more.
                    Together::Asked(_) => {
                        if self.must_stop(ctx, out).await {
                            return;
                        }
                        out.asked_alone += 1;
                        None
                    }
                };
                match decided {
                    Some(d) => self.record(ctx, out, c, d, None),
                    None => {
                        if !self.sort_alone(ctx, out, c).await {
                            return;
                        }
                    }
                }
            }
            left = &left[group.len()..];
        }
    }

    /// The first items of `left` that go in one group, as the sorter is shown
    /// them: at least one. A withheld item takes a place in it, which keeps
    /// the group a stretch of the list.
    fn next_group<'l>(&self, ctx: &TaskContext, left: &[(&'l Value, &'l Range<usize>)]) -> Vec<Candidate<'l>> {
        let (mut group, mut bytes) = (Vec::new(), 0);
        for (item, reads) in left {
            let views = self.views(ctx, item, reads);
            // Counted only when there may be a neighbour to fit in.
            if self.batch > 1 {
                bytes += views.views.iter().map(|v| v.to_string().len()).sum::<usize>();
            }
            group.push(Candidate { item, reads, views });
            if group_is_full(group.len(), bytes, self.batch) {
                break;
            }
        }
        group
    }

    /// Ask the sorter about the group's items in one call. A call that fails
    /// does not stop the sift: the group may be what the backend could not
    /// take (its length, one odd item). Its items then have no decision and
    /// are asked about alone, where the rule for one item stops a sift whose
    /// backend is down. So it is not made again here either.
    async fn sort_together(&self, ctx: &TaskContext, out: &mut Sorted, group: &[Candidate<'_>]) -> Together {
        // The items of the group that may be shown: an item's number in the
        // call is its place among these, not its place in the group.
        let shown: Vec<usize> = (0..group.len()).filter(|i| group[*i].views.blocks.is_empty()).collect();
        if shown.len() < 2 {
            return Together::NotAsked;
        }
        let p = self.params;
        let views: Vec<&[Value]> = shown.iter().map(|i| group[*i].views.views.as_slice()).collect();
        let msg = batch_message(&p.keep_if, &p.fields, self.run.now, &views);
        out.sorter_calls += 1;
        out.group_calls += 1;
        let mut decided: Vec<Option<SortReply>> = group.iter().map(|_| None).collect();
        match self.sorter.sort(ctx, msg, shown.len()).await {
            Ok(raw) => {
                for (i, d) in shown.iter().zip(parse_batch_reply(&raw.text, &p.fields, shown.len())) {
                    decided[*i] = d;
                }
            }
            Err(e) => {
                tracing::warn!(task_id = ctx.task_id, error = %e, items = shown.len(), "sift: a call about several items failed; asking about each alone");
                out.failed_calls += 1;
                out.group_error = Some(row_error(&e));
            }
        }
        Together::Asked(decided)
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
    async fn withhold(&self, ctx: &TaskContext, out: &mut Sorted, c: &Candidate<'_>) {
        audit_blocks(self.run.pool, ctx.task_id, self.step, "sift_item", &c.views.blocks).await;
        out.count(&c.views, self.is_unread(c.reads));
        out.counts.withheld += 1;
        out.rows.push(self.row(RowKind::Withheld, c.item, json!({})));
    }

    /// Ask the sorter about one item, and count what it decided. `false`:
    /// the sorter failed, and the sift stops at this item.
    ///
    /// A sorter that cannot be reached will not be reached for the next item
    /// either: stop, rather than spend the deadline on it. This item is not
    /// counted, so `next_from` is where it is. The call's timeout is cut to
    /// the time left, so a failure past the deadline is the deadline's stop
    /// (PR #1036 review).
    async fn sort_alone(&self, ctx: &TaskContext, out: &mut Sorted, c: &Candidate<'_>) -> bool {
        let p = self.params;
        // One call, or two when the backend could not read the first reply.
        let sorted = sort_item(self.sorter, ctx, sorter_message(&p.keep_if, &p.fields, self.run.now, &c.views.views)).await;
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
        self.record(ctx, out, c, parse_sort_reply(&raw.text, &p.fields), Some(&raw));
        true
    }

    /// Count an item as looked at, and what was decided about it. `raw` is
    /// the reply about this item alone, if there was one: it says why the
    /// item is undecided (an item of a group never is, it is asked again).
    fn record(&self, ctx: &TaskContext, out: &mut Sorted, c: &Candidate<'_>, decided: SortReply, raw: Option<&SorterReply>) {
        out.count(&c.views, self.is_unread(c.reads));
        match decided {
            SortReply::Yes(fields) => {
                out.counts.kept += 1;
                out.rows.push(self.row(RowKind::Kept, c.item, Value::Object(fields)));
            }
            SortReply::No => {}
            SortReply::Undecided => {
                // The reply's words stay out of the log: they restate the item.
                let why = raw.map_or("unparsed", |r| r.end.undecided_reason());
                tracing::warn!(task_id = ctx.task_id, raw_len = raw.map_or(0, |r| r.text.len()), why, "sift: a sorter reply gave no decision; undecided");
                out.counts.undecided += 1;
                *out.undecided_reasons.entry(why).or_default() += 1;
            }
        }
    }
}

pub(super) fn past_deadline(ctx: &TaskContext) -> bool {
    ctx.deadline.is_some_and(|d| Instant::now() >= d)
}
