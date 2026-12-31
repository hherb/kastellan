//! `sift` (#922): one planner step that goes through every item of a
//! candidate list — reading each one if asked — keeps the items a cheap
//! per-item decision (the "sorter") says match, with the fields it
//! extracted, in the task's scrapbook, and tells the planner the counts and
//! the rows it kept (the first twenty: [`summary::ROWS_SHOWN`]).
//!
//! * [`params`] — the call's parameters, scrapbook refs, the read allowlist.
//! * [`template`] — the candidate list, and each item's reads.
//! * [`reads`] — which items a sift takes, and which reads belong to each.
//! * [`config`] — the four operator knobs, checked at boot.
//! * [`sorter`] — the per-item decision, and what it is shown.
//! * [`batch`] — several items in one sorter call.
//! * [`table`] — the answer's table, rendered by code.
//! * [`router_sorter`] — the sorter on the local LLM.
//! * [`answer`] — an answer's `table`: the scrapbook rows it names, rendered.
//! * [`run`] — a sift in the notebook loop: page by page, one reviewed plan of
//!   reads and a sorter call per group of items; then the scrapbook rows.
//! * [`next_page`] — the page after the one a sift went over: the call that
//!   fetches it, and whether the sift goes on to it by itself.
//! * [`summary`] — the summary the planner sees, and why a sift stopped.
//! * [`chain`] — a sift that goes on where an earlier one stopped, and the
//!   whole chain an answer's table shows.
//!
//! Design: `docs/superpowers/specs/2026-11-02-sift-and-scrapbook-design.md`.

pub(crate) mod batch;
pub mod config;
pub(crate) mod params;
pub mod router_sorter;
pub(crate) mod item_views;
pub(crate) mod next_page;
pub(crate) mod reads;
pub(crate) mod run;
pub mod sorter;
pub(crate) mod summary;
pub(crate) mod answer;
pub(crate) mod chain;
pub(crate) mod table;
pub(crate) mod template;

/// The reserved built-in tool name (K1): no worker manifest may claim it.
pub const SIFT_TOOL: &str = "sift";
/// The one method on [`SIFT_TOOL`].
pub const SIFT_METHOD: &str = "sift.run";

/// How a sift's plan of reads begins its `decision`, before the criterion:
/// what tells it apart from a plan the planner wrote (a call's `returns`,
/// which becomes its plan's `decision`, may not begin with it).
pub(crate) const SIFT_READS_DECISION: &str = "sift reads: ";

/// What the plan that fetches the next page of a sift's search decides. It
/// begins as a sift's reads do, because it is one: the planner never saw its
/// result, so every reader that leaves out a sift's reads (the repeat guard,
/// the turn record, the search for a step's list) leaves it out too.
pub(crate) const SIFT_PAGE_DECISION: &str = "sift reads: the next page of its search";

/// Is `plan` the record of a sift itself (its one step is [`SIFT_TOOL`]),
/// which holds the sift's summary rather than a call that ran?
pub(crate) fn is_sift_summary(plan: &crate::cassandra::types::Plan) -> bool {
    plan.steps.first().is_some_and(|s| s.tool == SIFT_TOOL)
}

/// Is `plan` a sift's reads ([`SIFT_READS_DECISION`]) or the record of a
/// sift itself (its one step is [`SIFT_TOOL`])? A sift over a step skips
/// both: the reads were never shown to the planner, and a sift's record
/// holds a summary, not a list. (The repeat guard skips the reads, and a
/// sift made before its step fetched a new list, so an identical second sift
/// over the same list is still a repeat.) The prefix is code-written:
/// `reply::validate` refuses a call whose `returns` begins with it.
pub(crate) fn is_sift_plan(plan: &crate::cassandra::types::Plan) -> bool {
    plan.decision.starts_with(SIFT_READS_DECISION) || is_sift_summary(plan)
}

/// May `ctx`'s task read scrapbook `r` (K11)? Its own, or one from a turn
/// this task loaded as its conversation — same channel, peer and
/// conversation, inside the window. Never any other task's.
pub(crate) fn may_read(ctx: &crate::scheduler::inner_loop::TaskContext, r: params::ScrapRef) -> bool {
    r.task_id == ctx.task_id || ctx.conversation_task_ids.as_ref().is_some_and(|ids| ids.contains(&r.task_id))
}

#[cfg(test)]
mod tests;
