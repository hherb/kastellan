//! An answer that names no table, or a table of nothing it can show (#960,
//! #973, #981, #1012): when it is shown back once for the table
//! ([`table_left_out`]), which sifts code offers it, and the table code
//! attaches to a forced answer, which cannot be shown back
//! ([`forced_table`]). Split out of `answer.rs`. Pure.

use super::super::params::ScrapRef;
use super::super::{chain, may_read};
use super::TABLE_REFS_MAX;
use crate::scheduler::inner_loop::{PlanRecord, TaskContext};
use crate::scheduler::notebook::reply::{AnswerSpec, NotebookReply, Refs, TableSpec};

/// #960 item 2 (DGX task 314): after a sift that kept 21 items the model
/// answered in prose ("I would need a further step") and named no table, so
/// the rows never reached the operator. `Err` — the reason shown back with
/// the #945 re-ask — when `reply` answers with no `table` (and no
/// refusal) although a sift of this run, or a chain one ends, kept
/// something ([`missing_table`]). The loop applies it to a turn's first
/// reply only: the reply re-asked is used either way, so the model can
/// still answer without one. Pure.
///
/// #973 (DGX task 359): an answer (not a refusal) whose `table` names no
/// ref that is a scrapbook ref at all (`sb:emails_with_attachments`, with no
/// sift run) shows its body and a refusal line but no rows, so it is shown
/// back the same way. A table naming no refs at all (`[]`) is no table.
/// #981: so is one whose refs are each malformed, outside the conversation
/// (K11), or this task's but no sift of this run; an earlier turn's ref is
/// [`with_table`]'s to judge.
pub(crate) fn table_left_out(reply: &NotebookReply, ctx: &TaskContext) -> Result<(), String> {
    let plans = &ctx.plans;
    // A table names at most [`TABLE_REFS_MAX`]: the fix never asks for
    // more, or `with_table` would refuse the oldest (#1016). Newest first.
    let capped = |mut k: Vec<(String, u64)>| {
        k.truncate(TABLE_REFS_MAX);
        k
    };
    if let Some(named) = table_of_no_scrapbook(reply, ctx) {
        let kept = capped(kept_sifts(plans));
        let fix = if kept.is_empty() {
            "no sift of this run has rows, so write the items in `body` and leave `table` out".into()
        } else {
            format!("{}; to show them, name `\"scrapbook\": {}`", kept_lines(&kept), scrapbook_value(&kept))
        };
        return Err(format!(
            "the `answer`'s `table` names {}, but a table shows the rows of a `sift` this conversation ran, named `sb:<task>:<sift>`: {fix}",
            named.join(", ")
        ));
    }
    let Some(kept) = missing_table(reply, plans).map(capped) else { return Ok(()) };
    Err(format!(
        "the `answer` shows no `table`, but {}. To show them, add \
`\"table\": {{\"scrapbook\": {}}}` to the `answer`; to answer without them, send the same answer again",
        kept_lines(&kept),
        scrapbook_value(&kept)
    ))
}

/// The refs `reply`'s answer table names, when none of them can be shown:
/// each is malformed, outside the conversation (K11), or this task's own but
/// no sift of this run wrote it. A resumed run has its plans back and a
/// crashed task is never re-run, so `ctx.plans` holds every sift the task
/// ran — unless the resume history would not decode
/// ([`restore_resume_state`](crate::scheduler::asks::restore_resume_state)
/// restores it empty): then a real own ref is shown back once, and
/// the re-asked reply is used either way. An earlier turn's ref is left to
/// [`with_table`]; a refusal is never shown back, nor told to list items
/// instead. Pure.
fn table_of_no_scrapbook<'a>(reply: &'a NotebookReply, ctx: &TaskContext) -> Option<&'a [String]> {
    let refs = reply.answer.as_ref().filter(|a| a.refused.is_none())?.table.as_ref()?.scrapbook.refs();
    let may_show = |raw: &String| {
        ScrapRef::parse(raw).is_ok_and(|r| {
            may_read(ctx, r) && (r.task_id != ctx.task_id || chain::summary_of(&ctx.plans, &r.to_string()).is_some())
        })
    };
    // An empty list is no table: [`missing_table`]'s.
    (!refs.is_empty() && !refs.iter().any(may_show)).then_some(refs)
}

/// No table, or one naming no refs (`[]`): either shows the body alone.
fn names_no_table(a: &AnswerSpec) -> bool {
    a.table.as_ref().map_or(true, |t| t.scrapbook.refs().is_empty())
}

/// #960 (DGX tasks 335, 342): the forced-answer turn (a planner timeout, the
/// turn cap, the fast lane's ceiling) is never shown back — its budget is
/// spent — and twice it answered with no table after a sift that kept rows.
/// On that turn the table is attached by code instead: every scrapbook of
/// this run that kept rows ([`kept_sifts`]), with the default columns and
/// order; then each that kept nothing but stopped with items unread, which
/// adds no rows but its `remaining` to the note (#1015, DGX task 398's last
/// sift stopped on the ceiling) — only while the table has room under
/// [`TABLE_REFS_MAX`], or one would be refused by name (review finding).
/// `None` when the answer names a table, is a refusal, or no sift kept
/// anything. Pure.
pub(crate) fn forced_table(reply: &NotebookReply, plans: &[PlanRecord]) -> Option<TableSpec> {
    let mut names: Vec<String> = missing_table(reply, plans)?.into_iter().map(|(n, _)| n).collect();
    let room = TABLE_REFS_MAX.saturating_sub(names.len());
    names.extend(last_links(plans).into_iter().filter(|l| l.kept == 0 && l.remaining > 0).map(|l| l.name).take(room));
    let scrapbook = if names.len() == 1 { Refs::One(names.remove(0)) } else { Refs::Many(names) };
    Some(TableSpec { scrapbook, columns: None, order_by: None, limit: None })
}

/// [`kept_sifts`], when `reply` answers with no `table` (or one naming no
/// refs) and no refusal and some sift kept something. Pure.
fn missing_table(reply: &NotebookReply, plans: &[PlanRecord]) -> Option<Vec<(String, u64)>> {
    if !reply.answer.as_ref().is_some_and(|a| names_no_table(a) && a.refused.is_none()) {
        return None;
    }
    Some(kept_sifts(plans)).filter(|k| !k.is_empty())
}

/// Every sift of this run that kept something, newest first, with the rows
/// its table would show (`distinct`, the chain's when it continues one). Kept
/// rows accumulate over the run: #1012 (DGX task 398) ran four separate sifts
/// that kept 12, 11, 30 and 0, and looking at the newest alone lost all 53. A
/// sift that a later one continues is left out, because a table names a chain
/// by its last link and brings in the rest ([`chain::expand`]). Pure.
fn kept_sifts(plans: &[PlanRecord]) -> Vec<(String, u64)> {
    last_links(plans).into_iter().filter(|l| l.kept > 0).map(|l| (l.name, l.kept)).collect()
}

/// A sift of this run that no later one continues: a chain's last link, or
/// a sift of its own.
struct LastLink {
    name: String,
    /// The rows its table would show (`distinct`, the chain's when it continues one).
    kept: u64,
    /// The items it did not reach.
    remaining: u64,
}

/// Every [`LastLink`] of this run, newest first. Pure.
fn last_links(plans: &[PlanRecord]) -> Vec<LastLink> {
    // The table's rows (`distinct`), as the prompt has the body quote them.
    let count = |v: &serde_json::Value| v["distinct"].as_u64().or_else(|| v["kept"].as_u64());
    let all: Vec<&serde_json::Value> = chain::summaries(plans).collect();
    let continued: Vec<&str> = all.iter().filter_map(|s| s["continues"].as_str()).collect();
    all.iter()
        .filter_map(|s| {
            let name = s["scrapbook"].as_str().filter(|n| !continued.contains(n))?;
            let kept = count(&s["chain"]).or_else(|| count(s)).unwrap_or(0);
            Some(LastLink { name: name.to_string(), kept, remaining: s["remaining"].as_u64().unwrap_or(0) })
        })
        .collect()
}

/// `sift sb:9:6 kept 30 items, sift sb:9:2 kept 12 items`. Pure.
fn kept_lines(kept: &[(String, u64)]) -> String {
    kept.iter().map(|(n, k)| format!("sift {n} kept {k} items")).collect::<Vec<_>>().join(", ")
}

/// The `scrapbook` value naming them all: `"sb:9:3"` for one,
/// `["sb:9:6","sb:9:2"]` for several. Pure.
fn scrapbook_value(kept: &[(String, u64)]) -> String {
    match kept {
        [(n, _)] => serde_json::json!(n).to_string(),
        _ => serde_json::json!(kept.iter().map(|(n, _)| n).collect::<Vec<_>>()).to_string(),
    }
}

#[cfg(test)]
mod tests;
