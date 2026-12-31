//! A chain of sifts (#922): one sift looks at a limited number of items, so
//! a long list takes several, each `from` the last one's `next_from`, and
//! each writes its own scrapbook. A sift that goes on where an earlier one
//! stopped **continues** it: its summary says `continues: <that ref>`, and
//! an answer's table that names the last one shows the whole chain (a later
//! turn's too, from that turn's record, #956). DGX tasks 302 and 307 tabled
//! only the last of four and three sifts (9 of about 86 rows, and 16 of 52)
//! although the prompt asked for every name. Pure.

use serde_json::{json, Value};

use super::is_sift_plan;
use super::params::{parse_params, Over, ScrapRef, SiftParams};
use super::SIFT_TOOL;
use crate::scheduler::inner_loop::{PlanRecord, StepOutcome};
use super::next_page::FETCHED_BY_STEP;
use crate::scheduler::notebook::repeat::{call_key, key_of, CallKey};
use crate::scheduler::notebook::reply::notebook_step_of;

/// This run's sifts, newest first: each one's index in `plans`, its call's
/// parameters and its summary.
pub(super) fn sifts(plans: &[PlanRecord]) -> impl Iterator<Item = (usize, &Value, &Value)> {
    plans.iter().enumerate().rev().filter_map(|(i, rec)| match (rec.plan.steps.first(), rec.outcomes().first()) {
        (Some(s), Some(StepOutcome::Ok(v))) if s.tool == SIFT_TOOL => Some((i, &s.parameters, v)),
        _ => None,
    })
}

/// The summary this run's sift `name` left, if it ran in this run.
pub(crate) fn summary_of<'a>(plans: &'a [PlanRecord], name: &str) -> Option<&'a Value> {
    sifts(plans).find(|(_, _, s)| s["scrapbook"] == name).map(|(_, _, s)| s)
}

/// Where this run's sift `name` began in its list, and that list's key
/// ([`SiftParams::list_key`]); `None` if it did not run in this run, or its
/// parameters do not parse.
pub(crate) fn span_of(plans: &[PlanRecord], name: &str) -> Option<(usize, String)> {
    let (at, params, _) = sifts(plans).find(|(_, _, s)| s["scrapbook"] == name)?;
    let p = parse_params(params).ok()?;
    let nth = match p.over {
        Over::Step(n) => nth_list(&plans[..at], n),
        Over::Scrapbook(_) => 1,
    };
    Some((p.from, p.list_key(ScrapRef::parse(name).ok()?.task_id, nth)))
}

/// Did this run's sift `name` leave pages of its search that no sift of the
/// same question went through (issue 1157)? Its summary says whether there was
/// a page after its last one (`more_pages`); the planner may have fetched that
/// page since and sifted it. That sift then speaks for the pages after its
/// own: an answer's table does not name it when it kept nothing. A sift with
/// another criterion over the page does not count: the page was then never
/// asked this question. `None` if `name` did not run in this run.
pub(crate) fn pages_left(plans: &[PlanRecord], name: &str) -> Option<bool> {
    let sift = sifts(plans).find(|(_, _, s)| s["scrapbook"] == name)?;
    Some(left_after(plans, sift, &mut Vec::new()))
}

/// [`pages_left`] of the sift that record `at` of `plans` is. `asked`: the
/// records whose answer waits for this one. A search whose pages lead back to
/// one of them has no page after them.
fn left_after(plans: &[PlanRecord], (at, params, summary): (usize, &Value, &Value), asked: &mut Vec<usize>) -> bool {
    if summary["more_pages"] != true || asked.contains(&at) {
        return false;
    }
    // The call of the list a sift made as record `at` with these parameters went over.
    let list_call = |at: usize, p: &SiftParams| match p.over {
        Over::Step(n) => step_call(&plans[..at], n),
        Over::Scrapbook(_) => None,
    };
    let next = &summary["next_page"];
    let after = match (next["tool"].as_str(), next["method"].as_str(), next[FETCHED_BY_STEP].as_u64()) {
        (Some(t), Some(m), _) => Some(key_of(t, m, &next["parameters"])),
        (_, _, Some(n)) => step_call(&plans[..at], n as u32),
        // It stopped before its last page's end, or the screen withheld the call.
        _ => None,
    };
    let (Some(after), Ok(mine)) = (after, parse_params(params)) else { return true };
    asked.push(at);
    // One of them went to the end of that page, and nothing is left after it.
    let gone_through = sifts(plans).any(|sift| {
        let (i, params, summary) = sift;
        summary["remaining"].as_u64().unwrap_or(0) == 0
            && parse_params(params).is_ok_and(|p| p.question() == mine.question() && list_call(i, &p).as_ref() == Some(&after))
            && !left_after(plans, sift, asked)
    });
    asked.pop();
    !gone_through
}

/// The call whose result is notebook step `n`'s list in `plans`.
fn step_call(plans: &[PlanRecord], n: u32) -> Option<CallKey> {
    plans[list_index(plans, n)?].plan.steps.last().map(call_key)
}

/// Which of step `n`'s lists is its newest in `plans`, from 1, in the order
/// their calls were first made. A call made again (its stash was gone, #964)
/// fetched the same list, not another. 1 when the step has no list.
fn nth_list(plans: &[PlanRecord], n: u32) -> usize {
    let mut calls = Vec::new();
    let mut newest = 1;
    for step in plans.iter().filter(|rec| is_list_of(rec, n)).filter_map(|rec| rec.plan.steps.last()) {
        let call = call_key(step);
        newest = 1 + calls.iter().position(|c| *c == call).unwrap_or_else(|| {
            calls.push(call);
            calls.len() - 1
        });
    }
    newest
}

/// Does a sift with these parameters, made now, go through the list it would
/// have gone through as record `earlier` of `plans`? `over: {"step": n}` is
/// step `n`'s *newest* result, so not once step `n` succeeded again after
/// that record: a page fetched again counts as new here, although
/// [`nth_list`] gives it its old number. A scrapbook's rows are written once:
/// always the same.
pub(crate) fn same_list(plans: &[PlanRecord], over: &Over, earlier: usize) -> bool {
    match over {
        Over::Step(n) => list_index(plans, *n).is_some_and(|list| list < earlier),
        Over::Scrapbook(_) => true,
    }
}

/// The index in `plans` of the record whose result is notebook step `n`'s
/// list, which a sift `over: {"step": n}` goes through: the newest call made
/// for that step that is not a sift's and whose every step succeeded (a plan
/// stops at its first error, so a last `Ok` means all did).
pub(crate) fn list_index(plans: &[PlanRecord], n: u32) -> Option<usize> {
    plans.iter().rposition(|rec| is_list_of(rec, n))
}

/// Is `rec` a call whose result was notebook step `n`'s list ([`list_index`])?
fn is_list_of(rec: &PlanRecord, n: u32) -> bool {
    notebook_step_of(&rec.plan) == Some(n)
        && !is_sift_plan(&rec.plan)
        && matches!(rec.outcomes().last(), Some(StepOutcome::Ok(_)))
}

/// A notebook call (not a sift) that review blocked or the loop rejected as
/// an invoke: it left a failed step but no record in `plans`. `at` is
/// `plans.len()` when it was refused, so it is newer than every record
/// before that index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RefusedCall {
    pub at: usize,
    pub step: u32,
    pub code: String,
}

/// The error code of notebook step `n`'s newest call (not a sift's) when that
/// call failed, ran or `refused`: [`list_index`] then found an *older*
/// success, so a sift `over` step `n` goes through a list the planner may
/// think was replaced (#956). `None` when the newest call is that success,
/// or there is none.
pub(crate) fn failed_since(plans: &[PlanRecord], refused: &[RefusedCall], n: u32) -> Option<String> {
    let at = plans.iter().rposition(|rec| notebook_step_of(&rec.plan) == Some(n) && !is_sift_plan(&rec.plan));
    if let Some(r) = refused.iter().rev().find(|r| r.step == n && at.map_or(true, |i| r.at > i)) {
        return Some(r.code.clone());
    }
    match plans[at?].outcomes().last() {
        Some(StepOutcome::Err { code, .. }) => Some(code.clone()),
        _ => None,
    }
}

/// The scrapbook a sift with `params`, starting at `from`, continues: the
/// newest earlier sift of this run whose parameters, as parsed, are the
/// same but for `from` (so `"items": null` and no `items` are one), whose
/// `next_from` is this one's `from`, and that went over the list this one
/// goes over. Anything else — a new criterion, another list, a sift back
/// over items already seen — is a sift of its own.
///
/// "The same list" (#959) is [`same_list`]: if step n succeeded again after
/// the earlier sift ran, this sift goes over that new list and linking it
/// would join rows of two lists in one chain.
pub(crate) fn continued(plans: &[PlanRecord], params: &Value, from: usize) -> Option<String> {
    if from == 0 {
        return None;
    }
    let mine = but_from(params)?;
    let (_, _, prev) = sifts(plans).find(|(i, p, s)| {
        s["next_from"].as_u64() == Some(from as u64) && but_from(p).as_ref() == Some(&mine) && same_list(plans, &mine.over, *i)
    })?;
    prev["scrapbook"].as_str().map(String::from)
}

/// How many items the chain kept that a sift with `params`, starting at
/// `from`, goes on with ([`continued`]); 0 when it continues none. A sift that
/// begins inside a page asks this: "the page kept nothing" is about the whole
/// page, of which it sees only the end.
pub(crate) fn kept_before(plans: &[PlanRecord], params: &Value, from: usize) -> usize {
    let prev = continued(plans, params, from);
    let Some(s) = prev.as_deref().and_then(|name| summary_of(plans, name)) else { return 0 };
    s["chain"]["kept"].as_u64().or_else(|| s["kept"].as_u64()).unwrap_or(0) as usize
}

/// The entry an earlier turn's record keeps for its sift `name`, from the
/// `scrapbooks` the conversation shows, if a shown turn lists it.
pub(crate) fn recorded<'a>(conversation: &'a [Value], name: &str) -> Option<&'a Value> {
    conversation.iter().filter_map(|t| t["scrapbooks"].as_array()).flatten().find(|s| s["scrapbook"] == name)
}

/// The sift `name` continues: from its summary when this run wrote it, else
/// from an earlier turn's record (#956).
fn continues_of<'a>(plans: &'a [PlanRecord], conversation: &'a [Value], name: &str) -> Option<&'a str> {
    match summary_of(plans, name) {
        Some(s) => s["continues"].as_str(),
        None => recorded(conversation, name)?["continues"].as_str(),
    }
}

/// `name` and the sifts it continues, oldest first. An earlier turn's chain
/// is read from its record in `conversation`, so a later turn's table naming
/// its last link shows every link; a link the record does not list (dropped
/// to fit its cap) ends the chain there.
pub(crate) fn expand(plans: &[PlanRecord], conversation: &[Value], name: &str) -> Vec<String> {
    let mut chain = vec![name.to_string()];
    while let Some(prev) = continues_of(plans, conversation, chain.last().expect("never empty")) {
        // Code writes the links, each to an earlier sift, so they cannot
        // loop; never spin if one somehow did.
        if chain.iter().any(|c| c == prev) {
            break;
        }
        chain.push(prev.to_string());
    }
    chain.reverse();
    chain
}

/// The totals of the chain that ends with a sift continuing `prev`, which
/// looked at `looked_at` items and kept `kept`: every link's counts plus
/// its own, so the planner can quote the whole chain. DGX tasks 308 and 309
/// quoted the last link (25 and 15) above a table of the chain (59 and 39).
/// `distinct` is the chain's table rows, counted by the caller over every
/// link's rows (a duplicate can sit in two links); `None` when they could not
/// all be read, and then it is left out.
pub(crate) fn totals(plans: &[PlanRecord], prev: &str, looked_at: usize, kept: usize, distinct: Option<usize>) -> Value {
    let links: Vec<&Value> = expand(plans, &[], prev).iter().filter_map(|n| summary_of(plans, n)).collect();
    let sum = |k: &str| links.iter().filter_map(|s| s[k].as_u64()).sum::<u64>();
    let mut t = json!({
        "sifts": links.len() + 1,
        "looked_at": sum("looked_at") + looked_at as u64,
        "kept": sum("kept") + kept as u64,
    });
    if let Some(d) = distinct {
        t["distinct"] = json!(d);
    }
    t
}

/// `params` parsed, with `from` cleared (a copied-back `continues` is
/// ignored by the parse, [`super::params`]); `None` if they do not parse.
fn but_from(params: &Value) -> Option<SiftParams> {
    parse_params(params).ok().map(|p| SiftParams { from: 0, ..p })
}

#[cfg(test)]
pub(crate) mod tests;
