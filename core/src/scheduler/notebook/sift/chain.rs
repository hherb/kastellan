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
/// same question began (issue 1157)? Its summary says whether there was a page after its last
/// one (`more_pages`); the planner may have fetched that page since and
/// sifted it. A sift with another criterion over it does not count: that page
/// was then never asked this question. `None` if `name` did not run in this run.
pub(crate) fn pages_left(plans: &[PlanRecord], name: &str) -> Option<bool> {
    let (at, params, summary) = sifts(plans).find(|(_, _, s)| s["scrapbook"] == name)?;
    if summary["more_pages"] != true {
        return Some(false);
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
    let (Some(after), Ok(mine)) = (after, parse_params(params)) else { return Some(true) };
    let begun = sifts(plans)
        .filter_map(|(at, params, _)| Some((at, parse_params(params).ok()?)))
        .any(|(at, p)| p.question() == mine.question() && list_call(at, &p).as_ref() == Some(&after));
    Some(!begun)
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
pub(crate) mod tests {
    use super::*;
    use crate::cassandra::types::{DataClass, Plan, PlannedStep};
    use crate::scheduler::notebook::reply::NOTEBOOK_STEP_RATIONALE;

    pub(crate) fn sift_record(params: Value, summary: Value) -> PlanRecord {
        record(SIFT_TOOL, String::new(), params, vec![StepOutcome::Ok(summary)])
    }

    /// The call that produced notebook step `step`'s list, with `outcome`.
    pub(crate) fn search_record(step: u32, outcome: StepOutcome) -> PlanRecord {
        record("web-search", format!("{NOTEBOOK_STEP_RATIONALE}{step}"), json!({"q": "invoices"}), vec![outcome])
    }

    /// One step per outcome, each the same call.
    fn record(tool: &str, rationale: String, params: Value, outcomes: Vec<StepOutcome>) -> PlanRecord {
        let step = PlannedStep {
            tool: tool.into(),
            method: "sift.run".into(),
            parameters: params,
            returns: "kept".into(),
            done_when: "sorted".into(),
            classification: DataClass::Personal,
        };
        let plan = Plan {
            context: String::new(),
            decision: "kept".into(),
            rationale,
            steps: vec![step; outcomes.len()],
            result: None,
            data_ceiling: None,
            refused: None,
            floor_request: None,
            l1_insight: None,
            l3_skill: None,
            invoke_skill: None,
            python_skill: None,
        };
        PlanRecord::new(plan, outcomes)
    }

    pub(crate) fn params(from: usize, keep_if: &str) -> Value {
        json!({"over": {"step": 1}, "keep_if": keep_if, "fields": ["amount"], "from": from})
    }

    /// Step 1's list, then three sifts down it: 0..30, 30..60, 60.. Each
    /// sift is a call for step 1 too, as when the planner sifts its own
    /// step's list, so a sift's record must never count as step 1's list.
    fn chain_of_three() -> Vec<PlanRecord> {
        let sift = |p, s| record(SIFT_TOOL, format!("{NOTEBOOK_STEP_RATIONALE}1"), p, vec![StepOutcome::Ok(s)]);
        vec![
            search_record(1, StepOutcome::Ok(json!([]))),
            sift(params(0, "an invoice"), json!({"scrapbook": "sb:9:2", "next_from": 30})),
            sift(params(30, "an invoice"), json!({"scrapbook": "sb:9:3", "next_from": 60, "continues": "sb:9:2"})),
            sift(params(60, "an invoice"), json!({"scrapbook": "sb:9:4", "continues": "sb:9:3"})),
        ]
    }

    #[test]
    fn a_sift_from_the_last_ones_next_from_continues_it() {
        let plans = &chain_of_three()[..2];
        assert_eq!(continued(plans, &params(30, "an invoice"), 30).as_deref(), Some("sb:9:2"));
        let mut copied = params(30, "an invoice");
        copied["continues"] = json!("sb:9:1");
        assert_eq!(continued(plans, &copied, 30).as_deref(), Some("sb:9:2"), "a copied `continues` is ignored");
        let mut spelled = params(30, "an invoice");
        spelled["items"] = Value::Null;
        assert_eq!(continued(plans, &spelled, 30).as_deref(), Some("sb:9:2"), "review finding: `items: null` is no `items`");
    }

    #[test]
    fn a_new_criterion_another_start_or_the_first_sift_continues_nothing() {
        let plans = &chain_of_three()[..2];
        assert_eq!(continued(plans, &params(30, "a receipt"), 30), None, "another criterion");
        assert_eq!(continued(plans, &params(20, "an invoice"), 20), None, "not where the last one stopped");
        assert_eq!(continued(plans, &params(0, "an invoice"), 0), None, "from the start");
        let other_list = json!({"over": {"step": 3}, "keep_if": "an invoice", "fields": ["amount"], "from": 30});
        assert_eq!(continued(plans, &other_list, 30), None, "another list");
    }

    /// Review finding: a re-run from 30 (C) must not hide A from a later D:
    /// the newest same-parameter sift is not always the one continued.
    #[test]
    fn a_rerun_does_not_hide_the_sift_continued() {
        let mut plans = chain_of_three();
        plans.pop();
        plans.push(sift_record(params(30, "an invoice"), json!({"scrapbook": "sb:9:4", "next_from": 60, "continues": "sb:9:2"})));
        assert_eq!(continued(&plans, &params(30, "an invoice"), 30).as_deref(), Some("sb:9:2"), "C continues A, not B");
        assert_eq!(continued(&plans, &params(60, "an invoice"), 60).as_deref(), Some("sb:9:4"), "D, the newest at 60");
    }

    /// #959: step 1 run again between two sifts is another list, so a sift
    /// `from` the first one's `next_from` goes over items it never saw and
    /// continues nothing. A re-run that failed, even after an `Ok` step (an
    /// invoked skill, #996), left the list as it was; another step's call is
    /// not step 1's list; and `over` a scrapbook is never cut by a re-run.
    #[test]
    fn a_rerun_of_the_listed_step_between_sifts_ends_the_chain() {
        let mut plans = chain_of_three();
        plans.truncate(2);
        plans.push(search_record(1, StepOutcome::Err { code: "UPSTREAM".into(), detail: "down".into() }));
        assert_eq!(continued(&plans, &params(30, "an invoice"), 30).as_deref(), Some("sb:9:2"), "a failed re-run");
        let err = || StepOutcome::Err { code: "UPSTREAM".into(), detail: "down".into() };
        let rationale = format!("{NOTEBOOK_STEP_RATIONALE}1");
        plans.push(record("web-search", rationale, json!({"q": "invoices"}), vec![StepOutcome::Ok(json!(["x"])), err()]));
        assert_eq!(continued(&plans, &params(30, "an invoice"), 30).as_deref(), Some("sb:9:2"), "a skill whose last step failed");
        plans.push(search_record(2, StepOutcome::Ok(json!(["another step's list"]))));
        assert_eq!(continued(&plans, &params(30, "an invoice"), 30).as_deref(), Some("sb:9:2"), "another step's call");
        plans.push(search_record(1, StepOutcome::Ok(json!(["another list"]))));
        assert_eq!(continued(&plans, &params(30, "an invoice"), 30), None, "a new list");
        let over_sb = |from| json!({"over": {"scrapbook": "sb:9:2"}, "keep_if": "x", "fields": ["amount"], "from": from});
        plans.push(sift_record(over_sb(0), json!({"scrapbook": "sb:9:5", "next_from": 30})));
        plans.push(search_record(1, StepOutcome::Ok(json!([]))));
        assert_eq!(continued(&plans, &over_sb(30), 30).as_deref(), Some("sb:9:5"), "a scrapbook's rows never change");
    }

    /// A step that fetches one page of a search after another holds a list for
    /// each, so the sifts over them, whose parameters are the same, looked at
    /// two lists: a table joining them counts both pages. A page fetched again
    /// (its stash was gone, #964) is the list it was.
    #[test]
    fn each_page_a_step_fetched_is_a_list_of_its_own() {
        let page = |cursor: &str| {
            let rationale = format!("{NOTEBOOK_STEP_RATIONALE}1");
            record("mail", rationale, json!({"q": "invoices", "cursor": cursor}), vec![StepOutcome::Ok(json!([]))])
        };
        let sift = |n: u32| sift_record(params(0, "an invoice"), json!({"scrapbook": format!("sb:9:{n}")}));
        let plans = [page("a"), sift(2), sift(3), page("b"), sift(5), page("a"), sift(7)];
        let list = |n: u32| span_of(&plans, &format!("sb:9:{n}")).expect("it ran").1;
        assert_eq!(list(2), "9:step 1:");
        assert_eq!(list(3), list(2), "two sifts over one page");
        assert_eq!(list(5), "9:step 1 list 2:");
        assert_eq!(list(7), list(2), "page a again");
        assert_eq!(span_of(&plans, "sb:9:4"), None, "no such sift");
    }

    /// #956: a sift `over` step 1 goes through step 1's newest *success*; when
    /// a newer call for step 1 failed (a skill whose last step failed too),
    /// the sift says so with that call's code. A sift's own record, or
    /// another step's call, is not step 1's newest call; a call review
    /// blocked (no record) is, while it is newer than the newest record.
    #[test]
    fn a_failed_call_after_the_listed_success_is_named() {
        let err = |code: &str| StepOutcome::Err { code: code.into(), detail: "down".into() };
        let none: &[RefusedCall] = &[];
        let mut plans = chain_of_three();
        plans.truncate(2);
        assert_eq!(failed_since(&plans, none, 1), None, "the newest call is the list, a sift's record is not a call");
        let rationale = format!("{NOTEBOOK_STEP_RATIONALE}1");
        let failed_sift = record(SIFT_TOOL, rationale.clone(), params(30, "an invoice"), vec![err("SIFT")]);
        plans.push(failed_sift);
        assert_eq!(failed_since(&plans, none, 1), None, "a failed sift's record is not a call either");
        let blocked = [RefusedCall { at: plans.len(), step: 1, code: "BLOCKED".into() }];
        assert_eq!(failed_since(&plans, &blocked, 1).as_deref(), Some("BLOCKED"), "a blocked call");
        assert_eq!(failed_since(&plans, &blocked, 2), None, "another step's refusal");
        plans.push(search_record(1, err("UPSTREAM")));
        assert_eq!(failed_since(&plans, none, 1).as_deref(), Some("UPSTREAM"));
        plans.push(record("web-search", rationale, json!({"q": "x"}), vec![StepOutcome::Ok(json!(["x"])), err("TIMEOUT")]));
        assert_eq!(failed_since(&plans, none, 1).as_deref(), Some("TIMEOUT"), "a skill's last step");
        plans.push(search_record(2, StepOutcome::Ok(json!([]))));
        assert_eq!(failed_since(&plans, none, 1).as_deref(), Some("TIMEOUT"), "another step's call");
        plans.push(search_record(1, StepOutcome::Ok(json!([]))));
        assert_eq!(failed_since(&plans, &blocked, 1), None, "a new success is the list, newer than the refusal");
    }

    #[test]
    fn the_last_name_expands_to_the_whole_chain_oldest_first() {
        let plans = chain_of_three();
        assert_eq!(expand(&plans, &[], "sb:9:4"), ["sb:9:2", "sb:9:3", "sb:9:4"]);
        assert_eq!(expand(&plans, &[], "sb:9:2"), ["sb:9:2"], "the first link continues nothing");
        assert_eq!(expand(&plans, &[], "sb:7:1"), ["sb:7:1"], "a ref no run or record names stands alone");
    }

    /// #956: an earlier turn's chain was not expanded, because only this
    /// run's summaries were read. Its turn record keeps each link's
    /// `continues`, so naming the last link brings in the rest; a link the
    /// record does not list (dropped to fit) ends the chain there. This
    /// run's summary wins over a record naming the same ref.
    #[test]
    fn an_earlier_turns_chain_expands_from_its_record() {
        let conversation = [json!({"scrapbooks": [
            {"scrapbook": "sb:5:3", "continues": "sb:5:2"},
            {"scrapbook": "sb:5:4", "continues": "sb:5:3"},
        ]})];
        assert_eq!(expand(&[], &conversation, "sb:5:4"), ["sb:5:2", "sb:5:3", "sb:5:4"]);
        assert_eq!(expand(&[], &conversation, "sb:5:2"), ["sb:5:2"], "unlisted: stands alone");
        let mine = [json!({"scrapbooks": [{"scrapbook": "sb:9:3", "continues": "sb:9:1"}]})];
        assert_eq!(expand(&chain_of_three(), &mine, "sb:9:3"), ["sb:9:2", "sb:9:3"], "this run's summary wins");
    }

    /// DGX tasks 308/309: the answer quoted the last link's `kept` (25, 15)
    /// above a table of the whole chain (59, 39). The chain's totals are
    /// every link's counts plus this sift's own.
    #[test]
    fn totals_add_every_link_and_this_sift() {
        let mut plans = chain_of_three();
        plans[1] = sift_record(params(0, "an invoice"), json!({"scrapbook": "sb:9:2", "next_from": 30, "looked_at": 30, "kept": 4}));
        plans[2] = sift_record(
            params(30, "an invoice"),
            json!({"scrapbook": "sb:9:3", "next_from": 60, "continues": "sb:9:2", "looked_at": 30, "kept": 5}),
        );
        let plans = &plans[..3];
        assert_eq!(totals(plans, "sb:9:3", 12, 3, Some(10)), json!({"sifts": 3, "looked_at": 72, "kept": 12, "distinct": 10}));
        assert_eq!(totals(plans, "sb:9:2", 30, 5, None), json!({"sifts": 2, "looked_at": 60, "kept": 9}), "a two-link chain, rows unread");
    }

    /// Issue 1157: page 1's sift left page 2. Fetched and sifted with the same
    /// criterion, nothing of it is left; only fetched, or sifted for something
    /// else, it still is. A sift that stopped inside its page left it too.
    #[test]
    fn a_page_left_is_one_no_sift_of_the_question_began() {
        let page = |step: u32, cursor: Option<&str>| {
            let mut r = search_record(step, StepOutcome::Ok(json!({"results": []})));
            if let Some(c) = cursor {
                r.plan.steps[0].parameters["cursor"] = json!(c);
            }
            r
        };
        let over = |step: u32, keep_if: &str| json!({"over": {"step": step}, "keep_if": keep_if, "fields": ["amount"]});
        let next = json!({"tool": "web-search", "method": "sift.run", "parameters": {"q": "invoices", "cursor": "c2"}});
        let first = |next: Value| sift_record(over(1, "an invoice"), json!({"scrapbook": "sb:9:2", "more_pages": true, "next_page": next}));
        let second = |step, keep_if: &str| sift_record(over(step, keep_if), json!({"scrapbook": "sb:9:4"}));
        let left = |plans: &[PlanRecord]| pages_left(plans, "sb:9:2");

        let mut plans = vec![page(1, None), first(next.clone())];
        assert_eq!(left(&plans), Some(true));
        plans.push(page(2, Some("c2")));
        assert_eq!(left(&plans), Some(true), "fetched, not sifted");
        plans.push(second(2, "a receipt"));
        assert_eq!(left(&plans), Some(true), "sifted for something else");
        plans.push(second(2, "An  invoice"));
        assert_eq!(left(&plans), Some(false), "the same question, as `question` reads it");
        assert_eq!(pages_left(&plans, "sb:9:4"), Some(false), "a sift with no page after its own");
        assert_eq!(pages_left(&plans, "sb:9:7"), None, "no such sift");

        // Page 2 was fetched before: named by its step.
        let mut named = vec![page(1, None), page(2, Some("c2")), first(json!({"fetched_by_step": 2}))];
        assert_eq!(left(&named), Some(true));
        named.push(second(2, "an invoice"));
        assert_eq!(left(&named), Some(false));
        let inside = sift_record(over(1, "an invoice"), json!({"scrapbook": "sb:9:2", "more_pages": true, "next_from": 3}));
        assert_eq!(left(&[page(1, None), inside]), Some(true), "stopped inside its page");
    }

    #[test]
    fn a_link_loop_ends() {
        let plans = vec![
            sift_record(params(0, "x"), json!({"scrapbook": "sb:9:2", "continues": "sb:9:3"})),
            sift_record(params(0, "x"), json!({"scrapbook": "sb:9:3", "continues": "sb:9:2"})),
        ];
        assert_eq!(expand(&plans, &[], "sb:9:3"), ["sb:9:2", "sb:9:3"]);
    }
}
