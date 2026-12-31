//! Tests of [`super`], and the records other modules' tests build a run from.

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

/// Review of the paging sift: "a sift of the question began the next page" is
/// not "the search was gone through". That sift may itself have left pages, or
/// part of its own, and the answer's table does not name it when it kept
/// nothing: so its word on the pages after it is taken.
#[test]
fn the_sift_that_began_the_next_page_speaks_for_what_is_after_it() {
    let page = |step: u32, cursor: &str| {
        let mut r = search_record(step, StepOutcome::Ok(json!({"results": []})));
        r.plan.steps[0].parameters["cursor"] = json!(cursor);
        r
    };
    let over = |step: u32, from: usize| json!({"over": {"step": step}, "keep_if": "an invoice", "fields": ["amount"], "from": from});
    let next = |cursor: &str| json!({"tool": "web-search", "method": "sift.run", "parameters": {"q": "invoices", "cursor": cursor}});
    let run = |second: Vec<PlanRecord>| {
        let mut plans = vec![page(1, "c1"), sift_record(over(1, 0), json!({"scrapbook": "sb:9:2", "more_pages": true, "next_page": next("c2")})), page(2, "c2")];
        plans.extend(second);
        pages_left(&plans, "sb:9:2")
    };
    let to_its_end = |more: Option<&str>| {
        let mut s = json!({"scrapbook": "sb:9:4", "remaining": 0});
        if let Some(c) = more {
            s["more_pages"] = json!(true);
            s["next_page"] = next(c);
        }
        sift_record(over(2, 0), s)
    };
    let part_way = || sift_record(over(2, 0), json!({"scrapbook": "sb:9:4", "remaining": 6, "next_from": 44}));

    assert_eq!(run(vec![to_its_end(None)]), Some(false), "it was the last page");
    assert_eq!(run(vec![to_its_end(Some("c3"))]), Some(true), "it left page 3");
    assert_eq!(run(vec![part_way()]), Some(true), "it left the end of page 2");
    let rest = sift_record(over(2, 44), json!({"scrapbook": "sb:9:5", "remaining": 0}));
    assert_eq!(run(vec![part_way(), rest]), Some(false), "and another took it");
    // Page 2's next page is page 1 again: no page is after the two.
    assert_eq!(run(vec![to_its_end(Some("c1"))]), Some(false), "a search that leads back ends");
}

/// A sift that goes on inside a page asks what its chain kept, not only what
/// its own few items did.
#[test]
fn what_a_chain_kept_before_a_sift_is_its_last_links_total() {
    let mut plans = chain_of_three();
    assert_eq!(kept_before(&plans, &params(30, "an invoice"), 30), 0, "a summary with no count");
    plans.push(sift_record(params(60, "an invoice"), json!({"scrapbook": "sb:9:5", "next_from": 90, "kept": 2})));
    assert_eq!(kept_before(&plans, &params(90, "an invoice"), 90), 2);
    plans.push(sift_record(params(90, "an invoice"), json!({"scrapbook": "sb:9:6", "next_from": 99, "kept": 0, "chain": {"kept": 2}})));
    assert_eq!(kept_before(&plans, &params(99, "an invoice"), 99), 2, "of the whole chain");
    assert_eq!(kept_before(&plans, &params(99, "a receipt"), 99), 0, "another question");
    assert_eq!(kept_before(&plans, &params(0, "an invoice"), 0), 0);
}
