//! The pages of a sift (#922; `docs/superpowers/specs/2026-12-31-sift-follows-the-pages-design.md`):
//! the page it was given, then the next ones of the same search while
//! [`why_not_on`] finds nothing against it.
//!
//! Each page is two reviewed plans at most: the search that fetches it (not for
//! the first, which the planner fetched) and its items' reads. What a later
//! page does never undoes an earlier one: a page that fails or is blocked
//! ends the sift where it is, with everything before it kept.
//!
//! The items looked at are always the first `looked_at` from `from` on,
//! counted through the pages, so `next_from` is where the next sift goes on
//! ([`super::check`] finds the page it falls in).

use std::time::{Duration, Instant};

use serde_json::Value;

use super::super::config::SiftConfig;
use super::super::item_views::ReadsMade;
use super::super::next_page::{fetched_by_a_sift, next_page, why_not_on, Next, PagesStop, SoFar};
use super::super::params::SiftParams;
use super::super::reads::{plan_reads, Batch};
use super::super::sorter::Sorter;
use super::super::summary::{Reads, Stop};
use super::super::template::{items_at, unread_why};
use super::super::SIFT_PAGE_DECISION;
use super::sort_items::{past_deadline, Sorted, Sorting};
use super::{not_run_stop, plan, reads_plan, SiftRun};
use crate::cassandra::types::{DataClass, PlannedStep};
use crate::handoff;
use crate::scheduler::agent::FormulationMeta;
use crate::scheduler::inner_loop::execute::{self, ExecState, Executed, StepPolicy};
use crate::scheduler::inner_loop::{PlanRecord, StepDispatcher, StepOutcome, TaskContext};
use crate::scheduler::notebook::partial::code_meta;
use crate::scheduler::notebook::repeat::{call_key, CallKey};
use crate::scheduler::notebook::reply::CallSpec;

/// One page of a list, and what comes after it.
pub(super) struct ListPage {
    pub items: Vec<Value>,
    /// `None`: this is the last page, as far as the tool said.
    pub next: Option<Next>,
    /// The class of the call that fetched it: a page another sift fetched may
    /// be of a higher one than this sift declares.
    pub class: DataClass,
}

/// The page `result` is, which `step` returned: read back whole when it was
/// stashed. `Ok(None)`: its stash is gone. An error says that it holds no
/// list. `seen`: the pages up to and including it ([`next_page`]).
pub(super) fn open(
    dispatcher: &dyn StepDispatcher,
    ctx: &TaskContext,
    step: &PlannedStep,
    result: &Value,
    path: Option<&str>,
    seen: &[CallKey],
) -> Result<Option<ListPage>, String> {
    let held = |h: &handoff::HandoffRef| dispatcher.stashed(ctx.task_id, h);
    let stashed = match handoff::placeholder_ref(result) {
        Some(h) => match held(&h) {
            Some(whole) => Some(whole),
            None => return Ok(None),
        },
        None => None,
    };
    let result = stashed.as_ref().unwrap_or(result);
    let next = next_page(result, step, &ctx.plans, seen, |h| held(h).is_some());
    Ok(Some(ListPage { items: items_at(result, path)?, next, class: step.classification }))
}

/// The page `call` fetches, if a sift of this run fetched it already.
pub(super) fn open_fetched(dispatcher: &dyn StepDispatcher, ctx: &TaskContext, call: &PlannedStep, path: Option<&str>, seen: &[CallKey]) -> Option<ListPage> {
    let (step, result) = fetched_by_a_sift(&ctx.plans, call, |h| dispatcher.stashed(ctx.task_id, h).is_some())?;
    open(dispatcher, ctx, step, result, path, seen).ok().flatten()
}

/// A page about to be sorted: its items, and the reads planned for them.
pub(super) struct Ready {
    pub items: Vec<Value>,
    pub batch: Batch,
    /// Do the reads run? Not when there are none, nor past the deadline: the
    /// sorter would stop at the first item anyway (#956).
    pub reads_run: bool,
    pub next: Option<Next>,
    pub class: DataClass,
}

impl Ready {
    pub(super) fn new(page: ListPage, p: &SiftParams, cfg: &SiftConfig, ctx: &TaskContext) -> Self {
        let batch = plan_reads(&p.read, &page.items, cfg.max_reads);
        let reads_run = !batch.reads.is_empty() && !past_deadline(ctx);
        Ready { items: page.items, batch, reads_run, next: page.next, class: page.class }
    }
}

/// One page as `sift.finished` counts it.
pub(super) struct PageDone {
    pub items: usize,
    pub kept: usize,
    pub ms: u64,
}

/// What the pages came to, together.
pub(super) struct Through {
    pub sorted: Sorted,
    pub reads: Reads,
    /// The pages an item of which was looked at (an empty page counts, and so
    /// does the first, whatever became of it).
    pub done: Vec<PageDone>,
    /// The highest class of the pages so far, and at least the sift's own.
    pub class: DataClass,
    /// The items of the last page that were not looked at.
    pub remaining: usize,
    /// The page after the last one.
    pub next: Option<Next>,
    /// Why that page was not begun, when it was the sift's to begin.
    pub pages_stopped: Option<PagesStop>,
    /// The code of the search for it that failed.
    pub fetch_error: Option<String>,
    /// The turn ends here: review blocked the first page's reads, wants a
    /// human, or the operator cancelled.
    pub ended: Option<Executed>,
}

/// What going through the pages needs: the sift, as `run_sift` checked it.
pub(super) struct Going<'a> {
    pub run: &'a SiftRun<'a>,
    pub call: &'a CallSpec,
    pub params: &'a SiftParams,
    pub sorter: &'a dyn Sorter,
    pub cfg: &'a SiftConfig,
    /// The tool whose output the items are.
    pub tool: &'a str,
    /// The class of the first page, its reads and its rows.
    pub class: DataClass,
    /// Is the page it begins with the first of its search?
    pub first_page: bool,
    /// What the sifts this one continues kept, when it begins inside a page
    /// they began ([`super::super::chain::kept_before`]).
    pub kept_before: usize,
    /// The planner's turn: its model cost goes on the first page's reads only.
    pub meta: &'a FormulationMeta,
    /// When the sift began.
    pub started: Instant,
}

impl Going<'_> {
    /// Go through `page` and the pages after it. `seen`: the calls of the
    /// pages up to and including it.
    pub(super) async fn through(&self, ctx: &mut TaskContext, st: &mut ExecState, mut page: Ready, mut seen: Vec<CallKey>) -> Through {
        let left_at_start = ctx.deadline.map(|d| d.saturating_duration_since(self.started));
        let (mut begun, mut first_ended, mut longest) = (self.started, None, Duration::ZERO);
        let mut t = Through {
            sorted: Sorted::default(),
            reads: Reads::none(self.params.read.len()),
            done: Vec::new(),
            class: self.class,
            remaining: 0,
            next: None,
            pages_stopped: None,
            fetch_error: None,
            ended: None,
        };
        loop {
            t.class = t.class.max(page.class);
            let (kept_before, looked_before) = (t.sorted.counts.kept, t.sorted.counts.looked_at);
            self.sort_page(ctx, st, &page, &mut t).await;
            let took = begun.elapsed();
            let kept = t.sorted.counts.kept - kept_before;
            let first = t.done.is_empty();
            if first || page.items.is_empty() || t.sorted.counts.looked_at > looked_before {
                t.done.push(PageDone { items: page.items.len(), kept, ms: took.as_millis() as u64 });
            }
            t.next = page.next;
            if t.ended.is_some() || t.remaining > 0 || t.sorted.stopped.is_some() || t.sorted.failure.is_some() {
                break;
            }
            let Some(call) = t.next.as_ref().and_then(Next::followable).cloned() else { break };
            longest = longest.max(took);
            let so_far = SoFar {
                pages: t.done.len(),
                max_pages: self.cfg.max_pages,
                kept_on_last: if first { kept + self.kept_before } else { kept },
                on_first_page: first && self.first_page,
                left_at_start,
                on_more_pages: first_ended.get_or_insert_with(Instant::now).elapsed(),
                longest_page: longest,
            };
            t.pages_stopped = why_not_on(&so_far);
            if t.pages_stopped.is_some() {
                break;
            }
            begun = Instant::now();
            seen.push(call_key(&call));
            let Some(fetched) = self.fetch(ctx, st, &call, &seen, &mut t).await else { break };
            page = Ready::new(fetched, self.params, self.cfg, ctx);
        }
        // Every item looked at went unread: say why (#956).
        t.reads.unread = t.sorted.unread;
        t.reads.errors = std::mem::take(&mut t.sorted.read_errors);
        if t.reads.unread < t.sorted.counts.looked_at {
            t.reads.unread_why = None;
        }
        t
    }

    /// One page: its reads, as one reviewed plan dispatched past any failed
    /// read, then the sorter. Adds to `t` what it came to.
    async fn sort_page(&self, ctx: &mut TaskContext, st: &mut ExecState, page: &Ready, t: &mut Through) {
        let first = t.done.is_empty();
        t.remaining = page.items.len();
        let mut made = ReadsMade { outcomes: Vec::new(), tools: Vec::new() };
        if page.reads_run {
            let plan = reads_plan(self.call, self.params, &page.batch.reads, t.class);
            let policy = StepPolicy::SiftReads { cap: self.cfg.max_reads };
            match self.dispatch(ctx, st, plan, first, policy).await {
                Ok(Executed::Dispatched) => {}
                // A later page's: what the earlier ones kept stands, and the
                // block's reason is in `ctx.blocks` for the next turn.
                Ok(Executed::Again) if !first => {
                    t.sorted.stopped = Some(Stop::Blocked);
                    return;
                }
                Ok(other) => {
                    t.sorted.stopped = Some(not_run_stop(&other));
                    t.ended = Some(other);
                    return;
                }
                Err(e) => {
                    t.sorted.failure = Some(e);
                    return;
                }
            }
            let record = last_record(ctx);
            made.outcomes = record.outcomes().to_vec();
            made.tools = record.plan.steps.iter().map(|s| s.tool.clone()).collect();
        }
        t.reads.made += made.outcomes.len();
        t.reads.cut += page.batch.cut;
        // An item with no read to make is decided on its hit as ever: only a
        // batch whose every item had a read, and none came back, stops. No
        // item of it is looked at, so `next_from` stays.
        if made.all_failed() && page.batch.per_item.iter().all(|r| !r.is_empty()) {
            t.sorted.stopped = Some(Stop::ReadsFailed);
            for (code, n) in made.error_codes() {
                *t.sorted.read_errors.entry(code).or_default() += n;
            }
            return;
        }
        let before = t.sorted.counts.looked_at;
        let sorting = Sorting {
            run: self.run, sorter: self.sorter, params: self.params, tool: self.tool, made: &made, class: t.class,
            batch: self.cfg.batch, step: self.call.step,
        };
        sorting.sort(ctx, &page.items, &page.batch.per_item, &mut t.sorted).await;
        let looked = t.sorted.counts.looked_at - before;
        t.remaining = page.items.len() - looked;
        // The items looked at are the batch's first `looked`.
        let batch = &page.batch;
        for range in batch.per_item.iter().take(looked).filter(|r| !r.is_empty()) {
            t.reads.per_read[batch.reads[range.start].0] += 1;
        }
        t.reads.elements_unread += batch.elements_unread.iter().take(looked).sum::<usize>();
        let none_read = batch.per_item.iter().take(looked).all(|r| r.is_empty());
        if !self.params.read.is_empty() && looked > 0 && none_read && before == 0 {
            // Shown only when no item of any page was read ([`Self::through`]),
            // so the first page looked at says it for all.
            t.reads.unread_why = Some(unread_why(&self.params.read, &page.items[..looked], self.params.from));
        }
    }

    /// The page `call` fetches: one a sift of this run fetched, else fetched
    /// now, as a plan of its own. `None`: there is none to go on to, and `t`
    /// says why.
    async fn fetch(&self, ctx: &mut TaskContext, st: &mut ExecState, call: &PlannedStep, seen: &[CallKey], t: &mut Through) -> Option<ListPage> {
        let (dispatcher, path) = (self.run.dispatcher, self.params.items.as_deref());
        if let Some(page) = open_fetched(dispatcher, ctx, call, path, seen) {
            return Some(page);
        }
        let step = PlannedStep { classification: t.class, ..call.clone() };
        let plan = plan(SIFT_PAGE_DECISION.into(), self.call.step, vec![step], t.class);
        let error = match self.dispatch(ctx, st, plan, false, StepPolicy::Plan).await {
            Ok(Executed::Dispatched) => {
                let record = last_record(ctx);
                match (record.plan.steps.last(), record.outcomes().last()) {
                    (Some(step), Some(StepOutcome::Ok(result))) => match open(dispatcher, ctx, step, result, path, seen) {
                        Ok(Some(page)) => return Some(page),
                        Ok(None) => "its result is no longer held".to_string(),
                        Err(why) => why,
                    },
                    (_, Some(StepOutcome::Err { code, .. })) => code.clone(),
                    _ => "it was not made".to_string(),
                }
            }
            Ok(Executed::Again) => {
                t.pages_stopped = Some(PagesStop::Blocked);
                return None;
            }
            Ok(other) => {
                t.sorted.stopped = Some(not_run_stop(&other));
                t.ended = Some(other);
                return None;
            }
            Err(e) => {
                t.sorted.failure = Some(e);
                return None;
            }
        };
        tracing::warn!(task_id = ctx.task_id, error = %crate::scheduler::agent::for_log(&error), "sift: the next page was not fetched; the sift ends at the page before it");
        t.pages_stopped = Some(PagesStop::Failed);
        t.fetch_error = Some(super::rows::row_error(&error));
        None
    }

    /// Review and dispatch one of the sift's plans. `costed`: its
    /// `plan.formulate` row carries the planner's model cost, which one row a
    /// turn may; any other names code as its author.
    async fn dispatch(
        &self,
        ctx: &mut TaskContext,
        st: &mut ExecState,
        plan: crate::cassandra::types::Plan,
        costed: bool,
        policy: StepPolicy,
    ) -> Result<Executed, crate::scheduler::inner_loop::InnerLoopError> {
        let r = self.run;
        let by_code = FormulationMeta { prompt_name: "sift_page".into(), ..code_meta() };
        let meta = if costed { self.meta } else { &by_code };
        execute::review_and_dispatch(r.pool, r.review, r.dispatcher, ctx, plan, meta, false, None, st, r.outbox, policy).await
    }
}

/// The record of the plan just dispatched.
fn last_record(ctx: &TaskContext) -> &PlanRecord {
    ctx.plans.last().expect("review_and_dispatch pushed the plan's record")
}
