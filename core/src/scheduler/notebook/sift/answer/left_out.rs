//! An answer that names no table, or a table of nothing it can show (#960,
//! #973, #981, #1012): when it is shown back once for the table
//! ([`table_left_out`]), which sifts code offers it, and the table code
//! attaches to a forced answer, which cannot be shown back
//! ([`forced_table`]). Split out of `answer.rs`. Pure.
//!
//! Two rules keep rows that are not the answer from under it (the
//! benchmark's findings, 2026-12-29). Code offers and attaches the sifts of
//! **one question**, the one asked last that kept rows ([`last_question`]):
//! a run's sifts do not all ask the same thing. And an answer is shown back
//! for a table only while that sift is **the last thing the task did**
//! ([`went_on`]): a sift the task went on from was a step on the way. Both
//! bind only what code does unasked; the model may name any table it wants.

use super::super::params::ScrapRef;
use super::super::{chain, may_read};
use super::TABLE_REFS_MAX;
use crate::scheduler::inner_loop::{PlanRecord, StepOutcome, TaskContext};
use crate::scheduler::notebook::reply::{AnswerSpec, NotebookReply, Refs, TableSpec};

/// #960 item 2 (DGX task 314): after a sift that kept 21 items the model
/// answered in prose ("I would need a further step") and named no table, so
/// the rows never reached the operator. `Err` — the reason shown back with
/// the #945 re-ask — when `reply` answers with no `table` (and no
/// refusal) although the last thing the task did was a sift that kept
/// something, or one ending a chain that did ([`missing_table`]). The loop applies it to a turn's first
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
/// On that turn the table is attached by code instead: the scrapbooks of the
/// question asked last that kept rows ([`last_question`]), with the default
/// columns and order ([`table_of`]). Unlike the show-back ([`missing_table`])
/// it does not ask whether the task went on from that sift: a forced answer
/// was cut off in the middle of its work, and those rows are the last it has
/// (#1012, DGX task 398). `None` when the answer names a table, is a
/// refusal, or no sift kept anything. Pure.
pub(crate) fn forced_table(reply: &NotebookReply, plans: &[PlanRecord]) -> Option<TableSpec> {
    if !answers_without_a_table(reply) {
        return None;
    }
    table_of(&last_question(plans))
}

/// The table of everything this run found: every sift's that kept rows,
/// whatever each asked. Only for the answer code writes when the forced turn
/// gave none (#1044, [`partial_answer`](crate::scheduler::notebook::partial::partial_answer)),
/// which says of itself that it was not checked against the question. `None`
/// when no sift kept anything. Pure.
pub(crate) fn found_table(plans: &[PlanRecord]) -> Option<TableSpec> {
    table_of(&last_links(plans))
}

/// The table naming those of `links` that kept rows, newest first; then
/// each that kept nothing but stopped with items unread, which adds no rows
/// but its `remaining` to the note (#1015, DGX task 398's last sift stopped
/// on the ceiling) — only while the table has room under
/// [`TABLE_REFS_MAX`], or one would be refused by name (review finding).
/// `None` when none of them kept anything. Pure.
fn table_of(links: &[LastLink]) -> Option<TableSpec> {
    let mut names: Vec<String> = links.iter().filter(|l| l.kept > 0).map(|l| l.name.clone()).collect();
    if names.is_empty() {
        return None;
    }
    let room = TABLE_REFS_MAX.saturating_sub(names.len());
    names.extend(links.iter().filter(|l| l.kept == 0 && l.remaining > 0).map(|l| l.name.clone()).take(room));
    let scrapbook = if names.len() == 1 { Refs::One(names.remove(0)) } else { Refs::Many(names) };
    Some(TableSpec { scrapbook, columns: None, order_by: None, limit: None })
}

/// Does `reply` answer, with no `table` (or one naming no refs) and no refusal? Pure.
fn answers_without_a_table(reply: &NotebookReply) -> bool {
    reply.answer.as_ref().is_some_and(|a| names_no_table(a) && a.refused.is_none())
}

/// [`kept_sifts`], when `reply` answers with no `table` (or one naming no
/// refs) and no refusal, some sift kept something, and that sift is the last
/// thing the task did ([`went_on`]): the answer is then shown back once for
/// its table. A sift the task went on from was a step on the way, and asking
/// for its table put rows under the answer that the answer was not about
/// (kbench world 1302, `mail.paid`, 2026-12-28: an unpaid invoice under the
/// list of paid ones). The model may still name that table itself. Pure.
fn missing_table(reply: &NotebookReply, plans: &[PlanRecord]) -> Option<Vec<(String, u64)>> {
    if !answers_without_a_table(reply) {
        return None;
    }
    let links = last_question(plans);
    if went_on(plans, &links) {
        return None;
    }
    Some(kept_of(&links)).filter(|k| !k.is_empty())
}

/// The sifts whose table code offers the model, newest first, each with the
/// rows its table would show (`distinct`, the chain's when it continues
/// one): those of the question asked last that kept something
/// ([`last_question`]). Kept rows accumulate over the sifts of one question:
/// #1012 (DGX task 398) sifted four lists and kept 12, 11, 30 and 0, and
/// looking at the newest sift alone lost them all. A sift that a later one
/// continues is left out, because a table names a chain by its last link and
/// brings in the rest ([`chain::expand`]). Pure.
fn kept_sifts(plans: &[PlanRecord]) -> Vec<(String, u64)> {
    kept_of(&last_question(plans))
}

/// Those of `links` that kept something, each with its count. Pure.
fn kept_of(links: &[LastLink]) -> Vec<(String, u64)> {
    links.iter().filter(|l| l.kept > 0).map(|l| (l.name.clone(), l.kept)).collect()
}

/// A sift of this run that no later one continues: a chain's last link, or
/// a sift of its own.
struct LastLink {
    name: String,
    /// The rows its table would show (`distinct`, the chain's when it continues one).
    kept: u64,
    /// The items it did not reach.
    remaining: u64,
    /// What it asked ([`question_of`]); `None` if its parameters do not parse.
    question: Option<String>,
    /// Where its record is in `plans`: every record after it is newer.
    at: usize,
}

/// What a sift with `params` asked: the words of its `keep_if`, in lower
/// case. Two sifts with the same are sifts of **one question**, however the
/// model spaced or capitalised the criterion the second time; any other
/// difference is another question, because code cannot tell a reworded
/// criterion from a new one. `None` if the parameters do not parse (a sift
/// that ran had ones that did). Pure.
fn question_of(params: &serde_json::Value) -> Option<String> {
    let p = super::super::params::parse_params(params).ok()?;
    Some(p.keep_if.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase())
}

/// Every [`LastLink`] of this run, newest first. Pure.
fn last_links(plans: &[PlanRecord]) -> Vec<LastLink> {
    // The table's rows (`distinct`), as the prompt has the body quote them.
    let count = |v: &serde_json::Value| v["distinct"].as_u64().or_else(|| v["kept"].as_u64());
    let all: Vec<(usize, &serde_json::Value, &serde_json::Value)> = chain::sifts(plans).collect();
    let continued: Vec<&str> = all.iter().filter_map(|(_, _, s)| s["continues"].as_str()).collect();
    all.iter()
        .filter_map(|(at, params, s)| {
            let name = s["scrapbook"].as_str().filter(|n| !continued.contains(n))?;
            let kept = count(&s["chain"]).or_else(|| count(s)).unwrap_or(0);
            let remaining = s["remaining"].as_u64().unwrap_or(0);
            Some(LastLink { name: name.to_string(), kept, remaining, question: question_of(params), at: *at })
        })
        .collect()
}

/// The sifts of the question this run asked last and got rows for, newest
/// first: the newest [`LastLink`] that kept something, and every other one
/// that asked the same ([`question_of`]), whether it kept anything or not.
/// Empty when no sift kept anything.
///
/// A run's sifts do not all ask the same thing. kbench world 1301,
/// `mail.paid` (2026-12-28): one sift kept the 21 invoices received, the
/// next two looked for payments and kept one each, and a table of all three
/// showed the invoices received under an answer about the ones paid. Only
/// the model knows what each sift was for; what code can tell is that the
/// newest question with rows is the nearest to the answer, so that is the
/// table it offers or attaches. A model that wants another sift's rows names
/// it. Pure.
fn last_question(plans: &[PlanRecord]) -> Vec<LastLink> {
    let links = last_links(plans);
    let Some(lead) = links.iter().position(|l| l.kept > 0) else { return Vec::new() };
    let asked = links[lead].question.clone();
    // A sift whose question is unknown is a question of its own.
    links.into_iter().enumerate().filter(|(i, l)| *i == lead || (asked.is_some() && l.question == asked)).map(|(_, l)| l).collect()
}

/// Did the task make a call that succeeded after the newest of `links`
/// (which are newest first)? Then it went on from that sift: what it found
/// there was a step on the way to the answer. A call that failed found
/// nothing new, so it does not count; a sift of another question does (its
/// record holds its summary, a success). Pure.
fn went_on(plans: &[PlanRecord], links: &[LastLink]) -> bool {
    let Some(newest) = links.first() else { return false };
    plans.iter().skip(newest.at + 1).any(|rec| matches!(rec.outcomes().last(), Some(StepOutcome::Ok(_))))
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
