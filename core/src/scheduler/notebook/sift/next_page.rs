//! The page after the one a sift went over. Pure.
//!
//! A sift's list is often one page of a longer result (`mail.search` returns
//! at most `limit` hits and a `next_cursor`). After the sift the planner never
//! sees that result again, only the sift's summary, whose `remaining: 0` means
//! "no item of this page is left" and was read as "that was the whole search":
//! in kbench's `mail.currently_due` (2026-12-30) the planner sifted one page of
//! 50 invoices, kept three and answered from them. So the summary names the
//! next page itself, as the call that fetches it.
//!
//! Unless the task already fetched that page: the repeat guard
//! ([`crate::scheduler::notebook::repeat`]) refuses the same call a second
//! time, so the summary then names the step whose list the page is. A page
//! that step has replaced with another since can no longer be sifted there: its
//! call is offered, and the guard lets a call through that a sift offered
//! ([`offered_since`]). In kbench's
//! `mail.list_since` 1301 (campaign 20261230T104808) the planner sifted page 1
//! a second time, was offered page 2's call again, and made that refused call
//! until the deadline.
//!
//! Since 2026-12-31 a sift goes on to that page **by itself** while
//! [`why_not_on`] finds nothing against it: a planner turn between two pages
//! cost about twice what sifting one did. The call is then made by code
//! (`run/pages.rs`), and only for the methods in [`PAGED_METHODS`].

use std::time::Duration;

use serde_json::{json, Value};

use crate::cassandra::types::PlannedStep;
use crate::handoff::{self, HandoffRef};
use crate::scheduler::inner_loop::{PlanRecord, StepOutcome};
use crate::scheduler::notebook::repeat::{call_key, key_of, CallKey};
use crate::scheduler::notebook::reply::notebook_step_of;
use crate::scheduler::notebook::sift::chain::{list_index, sifts};
use crate::scheduler::notebook::sift::is_sift_plan;

/// The key a tool's result holds the next page's token in, and the parameter
/// the same call takes it back in. The mail worker's words
/// (`docs/workers/mail.md`), today the only tool that pages a list.
const NEXT_CURSOR: &str = "next_cursor";
const CURSOR: &str = "cursor";

/// The key that names the step a page was already fetched for.
pub(crate) const FETCHED_BY_STEP: &str = "fetched_by_step";

/// The calls a sift may make again by itself with a new cursor: each only
/// reads, and pages a list. The rule is a list, not "whatever answers with a
/// `next_cursor`": that key is tool output, and a tool that acts on something
/// would then be called again because its result said so.
const PAGED_METHODS: [&str; 2] = ["mail.search", "mail.list_messages"];

/// The page after the one a sift went over.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Next {
    /// The call that fetches it.
    Call(PlannedStep),
    /// It is this notebook step's list already.
    FetchedBy(u32),
}

impl Next {
    /// As the summary shows it.
    pub(super) fn shown(&self) -> Value {
        match self {
            Next::Call(c) => json!({"tool": c.tool, "method": c.method, "parameters": c.parameters}),
            Next::FetchedBy(n) => json!({ FETCHED_BY_STEP: n }),
        }
    }

    /// The call, if it is one a sift may make by itself.
    pub(super) fn followable(&self) -> Option<&PlannedStep> {
        match self {
            Next::Call(c) if PAGED_METHODS.contains(&c.method.as_str()) => Some(c),
            _ => None,
        }
    }
}

/// Why a sift did not begin the page after its last one, although it could
/// have fetched it. The words are the summary's `pages_stopped`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PagesStop {
    /// The last page kept no item, so the search is probably the wrong one:
    /// the pages after it are the same newsletters. The planner decides. Said
    /// of a search's first page only when the sift may take no second one.
    KeptNothing,
    /// The operator's `KASTELLAN_SIFT_MAX_PAGES`.
    PageLimit,
    /// Another page would not fit in the time the pages may take.
    Time,
    /// The page could not be fetched.
    Failed,
    /// Review blocked the search for it.
    Blocked,
}

impl PagesStop {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            PagesStop::KeptNothing => "kept_nothing",
            PagesStop::PageLimit => "page_limit",
            PagesStop::Time => "time",
            PagesStop::Failed => "failed",
            PagesStop::Blocked => "blocked",
        }
    }
}

/// What a sift has done so far, for the question whether it goes on.
#[derive(Debug, Clone, Copy)]
pub(super) struct SoFar {
    /// The pages it went through, and the most it may.
    pub pages: usize,
    pub max_pages: usize,
    /// How many items the last of them kept.
    pub kept_on_last: usize,
    /// Is the last of them the search's own first page ([`is_first_page`])?
    pub on_first_page: bool,
    /// The task's time left when the sift began; `None`: it has no deadline.
    pub left_at_start: Option<Duration>,
    /// The time taken since the first page ended.
    pub on_more_pages: Duration,
    /// The longest any page took: what the next one is expected to take.
    pub longest_page: Duration,
}

/// Does `step` list its search from the top? Not when it carries a `cursor`:
/// the planner then asked for a later page itself. Pure.
pub(super) fn is_first_page(step: &PlannedStep) -> bool {
    step.parameters.get(CURSOR).map_or(true, Value::is_null)
}

/// What speaks against beginning another page, if anything does. The pages
/// after the first may take half of the time that was left when the sift
/// began, so that the task can still look for something else (the receipts
/// of the invoices found) and answer.
///
/// A page that kept nothing ends the sift, but not the search's first page
/// alone when the sift may take a second (issue 1164): a search by rank puts
/// the newsletters *about* invoices before the invoices. In both of kbench's
/// worlds (seeds 1301 and 1302) the first 50 hits for "invoice" hold none, and
/// the next 50 hold 11 of the 14 received. Pure.
pub(super) fn why_not_on(s: &SoFar) -> Option<PagesStop> {
    let may_try_the_second = s.on_first_page && s.pages < s.max_pages;
    if s.kept_on_last == 0 && !may_try_the_second {
        Some(PagesStop::KeptNothing)
    } else if s.pages >= s.max_pages {
        Some(PagesStop::PageLimit)
    } else if s.left_at_start.is_some_and(|left| s.on_more_pages + s.longest_page > left / 2) {
        Some(PagesStop::Time)
    } else {
        None
    }
}

/// The record in which a sift of this run already fetched `call`'s page, if
/// its result is still to hand: used again instead of fetched again, so that
/// a second criterion over the same search costs no second search.
pub(super) fn fetched_by_a_sift<'a>(plans: &'a [PlanRecord], call: &PlannedStep, held: impl Fn(&HandoffRef) -> bool) -> Option<(&'a PlannedStep, &'a Value)> {
    let key = call_key(call);
    plans.iter().rev().filter(|rec| is_sift_plan(&rec.plan)).find_map(|rec| match (rec.plan.steps.last(), rec.outcomes().last()) {
        (Some(s), Some(StepOutcome::Ok(v))) if call_key(s) == key && handoff::placeholder_ref(v).map_or(true, |h| held(&h)) => Some((s, v)),
        _ => None,
    })
}

/// What a sift's summary says of the page after `result`, which `step`
/// returned: the call that fetches it, or `{"fetched_by_step": n}` when
/// it is what a sift `over` notebook step `n` goes through. `held` says whether
/// a stashed result is still held; one that is gone can be fetched again, as
/// for the repeat guard. `None` when there is no next page, or it is one of
/// `seen`, the pages gone through already: a cursor that leads back would be
/// followed for ever, its items counted again each time.
pub(super) fn next_page(result: &Value, step: &PlannedStep, plans: &[PlanRecord], seen: &[CallKey], held: impl Fn(&HandoffRef) -> bool) -> Option<Next> {
    let call = next_call(result, step).filter(|c| !seen.contains(&call_key(c)))?;
    Some(match fetched_by(plans, &call, held) {
        Some(n) => Next::FetchedBy(n),
        None => Next::Call(call),
    })
}

/// The notebook step whose list `call`'s result is, if that result is still to
/// hand. Not a step that fetched it and then another list: a sift `over` it
/// would go through the newer one, and this page would be skipped unseen.
fn fetched_by(plans: &[PlanRecord], call: &PlannedStep, held: impl Fn(&HandoffRef) -> bool) -> Option<u32> {
    let key = call_key(call);
    plans.iter().enumerate().rev().find_map(|(i, rec)| match (rec.plan.steps.last(), rec.outcomes().last()) {
        (Some(s), Some(StepOutcome::Ok(v))) if call_key(s) == key && handoff::placeholder_ref(v).map_or(true, |h| held(&h)) => {
            notebook_step_of(&rec.plan).filter(|n| list_index(plans, *n) == Some(i))
        }
        _ => None,
    })
}

/// Did a sift made after record `at` of `plans` offer the call `key` as its
/// `next_page`? The repeat guard lets such a call through, so that an offered
/// call is never a refused one. It cannot loop: once made, the call needs a
/// new offer, and a sift that is itself a repeat makes none.
pub(crate) fn offered_since(plans: &[PlanRecord], at: usize, key: &CallKey) -> bool {
    sifts(plans).take_while(|(i, ..)| *i > at).any(|(_, _, summary)| {
        let call = &summary["next_page"];
        matches!((call["tool"].as_str(), call["method"].as_str()), (Some(t), Some(m)) if key_of(t, m, &call["parameters"]) == *key)
    })
}

/// The call that fetches the page after `result`, which `step` returned:
/// `step`'s own call with the result's `next_cursor` as its `cursor`. Every
/// other parameter is kept, because a cursor does not hold the query or the
/// filters: without them the next page would be of another search. `None` when
/// the result names no next page (no `next_cursor`, `null` or empty), or the
/// call's parameters are not an object to put a cursor in.
fn next_call(result: &Value, step: &PlannedStep) -> Option<PlannedStep> {
    let cursor = result.get(NEXT_CURSOR)?.as_str().filter(|c| !c.is_empty())?;
    let mut parameters = step.parameters.as_object()?.clone();
    parameters.insert(CURSOR.into(), json!(cursor));
    Some(PlannedStep { parameters: Value::Object(parameters), ..step.clone() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cassandra::types::DataClass;
    use crate::handoff::HandoffCache;
    use crate::scheduler::notebook::sift::chain::tests::search_record;

    /// With nothing fetched before.
    fn next_page(result: &Value, step: &PlannedStep) -> Option<Value> {
        super::next_page(result, step, &[], &[], |_| true).map(|n| n.shown())
    }

    /// Step 1's page and the one after it, fetched for step 2 with `outcome`,
    /// and what the summary of a sift over step 1 then says.
    fn after_fetching(outcome: StepOutcome, held: bool) -> Value {
        let page_1 = search_record(1, StepOutcome::Ok(json!({"next_cursor": "c2"})));
        let mut page_2 = search_record(2, outcome);
        page_2.plan.steps[0].parameters["cursor"] = json!("c2");
        let step_1 = page_1.plan.steps[0].clone();
        super::next_page(&json!({"next_cursor": "c2"}), &step_1, &[page_1, page_2], &[], |_| held).expect("there is a next page").shown()
    }

    #[test]
    fn a_page_the_task_already_fetched_is_named_by_its_step() {
        assert_eq!(after_fetching(StepOutcome::Ok(json!({"results": []})), true), json!({"fetched_by_step": 2}));
    }

    /// The repeat guard lets both calls be made again, so both are offered.
    #[test]
    fn a_page_that_failed_or_is_no_longer_held_is_offered_again() {
        let failed = StepOutcome::Err { code: "E".into(), detail: "d".into() };
        assert_eq!(after_fetching(failed, true)["parameters"]["cursor"], "c2");
        let placeholder = HandoffCache::new().stash_if_oversized(1, &json!({"results": []}), 0).expect("cap 0").placeholder;
        assert_eq!(after_fetching(StepOutcome::Ok(placeholder.clone()), false)["parameters"]["cursor"], "c2");
        assert_eq!(after_fetching(StepOutcome::Ok(placeholder), true), json!({"fetched_by_step": 2}));
    }

    /// The page `cursor` names, fetched for notebook step `step`; the one after it is `next`.
    fn page(step: u32, cursor: Option<&str>, next: &str) -> PlanRecord {
        let mut r = search_record(step, StepOutcome::Ok(json!({"results": [], "next_cursor": next})));
        if let Some(c) = cursor {
            r.plan.steps[0].parameters["cursor"] = json!(c);
        }
        r
    }

    /// What a sift over page 1, the first of `plans`, says of page 2.
    fn after_page_1(plans: &[PlanRecord], held: impl Fn(&HandoffRef) -> bool) -> Value {
        super::next_page(&json!({"next_cursor": "c2"}), &plans[0].plan.steps[0], plans, &[], held).expect("there is a next page").shown()
    }

    /// Review finding: a sift `over` step 2 goes through step 2's newest list.
    /// Once step 2 fetched page 3 as well, naming it for page 2 would send the
    /// planner past page 2 without a word, so page 2's call is offered.
    #[test]
    fn a_step_that_has_fetched_another_page_since_is_not_named() {
        let plans = [page(1, None, "c2"), page(2, Some("c2"), "c3"), page(2, Some("c3"), "c4")];
        assert_eq!(after_page_1(&plans, |_| true)["parameters"]["cursor"], "c2");
        assert_eq!(after_page_1(&plans[..2], |_| true), json!({"fetched_by_step": 2}), "while page 2 is step 2's list");
    }

    /// A page gone through is not gone to again, whether its call would be
    /// offered or a step holds it: page 2 leads back to page 1, step 1's list.
    #[test]
    fn a_page_gone_through_already_is_no_next_page() {
        let plans = [page(1, Some("c1"), "c2"), page(2, Some("c2"), "c1")];
        let (first, second) = (&plans[0].plan.steps[0], &plans[1].plan.steps[0]);
        let after_2 = |seen: &[CallKey]| super::next_page(&json!({"next_cursor": "c1"}), second, &plans, seen, |_| true);
        assert_eq!(after_2(&[]), Some(Next::FetchedBy(1)));
        assert_eq!(after_2(&[call_key(first), call_key(second)]), None);
    }

    /// A cursor sent with another query fetched another search's page.
    #[test]
    fn the_same_cursor_with_another_query_is_not_this_page() {
        let mut other = page(2, Some("c2"), "c3");
        other.plan.steps[0].parameters["q"] = json!("receipts");
        assert_eq!(after_page_1(&[page(1, None, "c2"), other], |_| true)["parameters"]["cursor"], "c2");
    }

    /// The summary may offer only a call the repeat guard then lets through:
    /// an offered call that is refused is the loop of `mail.list_since` 1301.
    /// Once made, the call is a repeat again, until another sift offers it.
    #[test]
    fn a_call_a_sift_offered_may_be_made_once() {
        use crate::scheduler::notebook::repeat::already_made;
        use crate::scheduler::notebook::sift::chain::tests::{params, sift_record};
        let made = |plans: &[PlanRecord], call: &PlannedStep| already_made(plans, call, |_| true).is_some();
        let sifted = |n: u32, next: Value| {
            let mut s = json!({"scrapbook": format!("sb:9:{n}")});
            s["next_page"] = next;
            sift_record(params(0, &format!("wording {n}")), s)
        };
        let mut plans = vec![page(1, None, "c2"), page(2, Some("c2"), "c3"), page(2, Some("c3"), "c4")];
        let page_2 = plans[1].plan.steps[0].clone();
        let page_3 = plans[2].plan.steps[0].clone();
        assert!(made(&plans, &page_2), "no sift offered it");
        let offer = after_page_1(&plans, |_| true);
        plans.push(sifted(4, offer.clone()));
        assert!(!made(&plans, &page_2), "offered");
        assert!(made(&plans, &page_3), "another page was not");
        plans.push(page(3, Some("c2"), "c3"));
        assert!(made(&plans, &page_2), "made again: the offer is used up");
        assert_eq!(after_page_1(&plans, |_| true), json!({"fetched_by_step": 3}), "and the page is step 3's list");
        plans.push(sifted(6, json!({"fetched_by_step": 3})));
        assert!(made(&plans, &page_2), "a step named is no call offered");
    }

    /// A skill's earlier step fetched the page: it is no step's list, so the
    /// call is offered, and the guard, which sees every step, lets it through.
    #[test]
    fn a_page_a_skill_fetched_on_its_way_is_offered() {
        let mut skill = page(2, Some("c2"), "c3");
        let mut read = skill.plan.steps[0].clone();
        read.method = "mail.get_message".into();
        skill.plan.steps.push(read);
        let skill = PlanRecord::new(skill.plan, vec![StepOutcome::Ok(json!({})), StepOutcome::Ok(json!({}))]);
        assert_eq!(after_page_1(&[page(1, None, "c2"), skill], |_| true)["parameters"]["cursor"], "c2");
    }

    fn step(parameters: Value) -> PlannedStep {
        PlannedStep {
            tool: "mail".into(),
            method: "mail.search".into(),
            parameters,
            returns: String::new(),
            done_when: String::new(),
            classification: DataClass::Personal,
        }
    }

    #[test]
    fn the_next_page_is_the_same_call_with_the_new_cursor() {
        let asked = json!({"query": "invoice", "filters": {"from_me": false}, "limit": 50});
        let next = next_page(&json!({"results": [], "next_cursor": "c2"}), &step(asked));
        let parameters = json!({"query": "invoice", "filters": {"from_me": false}, "limit": 50, "cursor": "c2"});
        assert_eq!(next, Some(json!({"tool": "mail", "method": "mail.search", "parameters": parameters})));
    }

    /// Page 2 was itself asked for with a cursor: page 3's takes its place.
    #[test]
    fn a_later_pages_cursor_replaces_the_earlier_one() {
        let next = next_page(&json!({"next_cursor": "c3"}), &step(json!({"query": "invoice", "cursor": "c2"}))).unwrap();
        assert_eq!(next["parameters"], json!({"query": "invoice", "cursor": "c3"}));
    }

    #[test]
    fn a_result_that_names_no_next_page_has_none() {
        for result in [json!({"results": []}), json!({"next_cursor": null}), json!({"next_cursor": ""}), json!({"next_cursor": 7}), json!([1])] {
            assert_eq!(next_page(&result, &step(json!({"query": "invoice"}))), None, "{result}");
        }
    }

    /// Three pages of three so far kept something, with time and pages to spare.
    fn so_far() -> SoFar {
        SoFar {
            pages: 3,
            max_pages: 5,
            kept_on_last: 2,
            on_first_page: false,
            left_at_start: Some(Duration::from_secs(600)),
            on_more_pages: Duration::from_secs(200),
            longest_page: Duration::from_secs(100),
        }
    }

    #[test]
    fn a_sift_goes_on_while_nothing_speaks_against_it() {
        assert_eq!(why_not_on(&so_far()), None, "200 s taken and 100 s more are just the half of 600 s");
        assert_eq!(why_not_on(&SoFar { longest_page: Duration::from_secs(101), ..so_far() }), Some(PagesStop::Time));
        assert_eq!(why_not_on(&SoFar { on_more_pages: Duration::from_secs(201), ..so_far() }), Some(PagesStop::Time));
        assert_eq!(why_not_on(&SoFar { pages: 5, ..so_far() }), Some(PagesStop::PageLimit));
        assert_eq!(why_not_on(&SoFar { kept_on_last: 0, ..so_far() }), Some(PagesStop::KeptNothing));
    }

    /// The first page of a search by rank can be all newsletters while the
    /// second holds the invoices (issue 1164), so an empty one is not yet the
    /// end. The page limit and the time still are.
    #[test]
    fn an_empty_first_page_does_not_end_the_sift() {
        let first = SoFar { pages: 1, kept_on_last: 0, on_first_page: true, on_more_pages: Duration::ZERO, ..so_far() };
        assert_eq!(why_not_on(&first), None);
        assert_eq!(why_not_on(&SoFar { pages: 2, on_first_page: false, ..first }), Some(PagesStop::KeptNothing), "the second is");
        assert_eq!(why_not_on(&SoFar { longest_page: Duration::from_secs(301), ..first }), Some(PagesStop::Time));
        // `page_limit` tells the planner to fetch the next page itself: with one
        // page a sift it would go through a poor search to its end that way.
        assert_eq!(why_not_on(&SoFar { max_pages: 1, ..first }), Some(PagesStop::KeptNothing));
        assert_eq!(why_not_on(&SoFar { max_pages: 1, kept_on_last: 1, ..first }), Some(PagesStop::PageLimit));
        assert_eq!(why_not_on(&SoFar { max_pages: 2, ..first }), None, "a limit of two leaves room for the second");
    }

    #[test]
    fn a_call_with_a_cursor_is_not_for_the_first_page() {
        assert!(is_first_page(&step(json!({"query": "invoice"}))) && is_first_page(&step(json!({"cursor": null}))));
        assert!(!is_first_page(&step(json!({"query": "invoice", "cursor": "c2"}))));
        // An empty cursor is a cursor the tool will judge (localmail refuses
        // it), not a way to ask for the top: unlike an empty `next_cursor` in
        // a result, which names no page.
        assert!(!is_first_page(&step(json!({"query": "invoice", "cursor": ""}))));
    }

    /// A long-running task has no deadline: only the page limit ends it.
    #[test]
    fn without_a_deadline_time_never_stops_the_pages() {
        let s = SoFar { left_at_start: None, on_more_pages: Duration::from_secs(9000), ..so_far() };
        assert_eq!(why_not_on(&s), None);
        assert_eq!(why_not_on(&SoFar { pages: 5, ..s }), Some(PagesStop::PageLimit));
    }

    /// Code repeats only a call it knows to read a list. `next_cursor` is the
    /// tool's word, so it alone must not get a call made again.
    #[test]
    fn only_a_known_paging_read_is_made_again_by_code() {
        let after = |method: &str| {
            let mut s = step(json!({"query": "invoice"}));
            s.method = method.into();
            super::next_page(&json!({"next_cursor": "c2"}), &s, &[], &[], |_| true).expect("offered either way")
        };
        assert!(after("mail.search").followable().is_some() && after("mail.list_messages").followable().is_some());
        assert!(after("mail.send").followable().is_none() && after("web.fetch").followable().is_none());
        assert!(Next::FetchedBy(2).followable().is_none(), "that step's list is the planner's to sift");
    }

    /// A page a sift fetched is no step's list, but a later sift finds it; one
    /// the planner fetched is not taken for it, nor one whose stash is gone.
    #[test]
    fn a_page_a_sift_fetched_is_found_again() {
        use crate::scheduler::notebook::sift::{SIFT_PAGE_DECISION, SIFT_READS_DECISION};
        assert!(SIFT_PAGE_DECISION.starts_with(SIFT_READS_DECISION), "or the repeat guard and the turn record would count it");
        let mut by_sift = page(1, Some("c2"), "c3");
        by_sift.plan.decision = SIFT_PAGE_DECISION.into();
        let call = by_sift.plan.steps[0].clone();
        let mut plans = vec![page(1, None, "c2"), by_sift];
        assert_eq!(fetched_by_a_sift(&plans, &call, |_| true).expect("found").1["next_cursor"], "c3");
        assert_eq!(after_page_1(&plans, |_| true)["parameters"]["cursor"], "c2", "and no planner step is named for it");
        let placeholder = HandoffCache::new().stash_if_oversized(1, &json!({"results": []}), 0).expect("cap 0").placeholder;
        plans[1] = PlanRecord::new(plans[1].plan.clone(), vec![StepOutcome::Ok(placeholder)]);
        assert!(fetched_by_a_sift(&plans, &call, |_| false).is_none(), "its stash is gone");
        assert!(fetched_by_a_sift(&[page(2, Some("c2"), "c3")], &call, |_| true).is_none(), "the planner's own");
    }

    #[test]
    fn a_call_without_an_object_of_parameters_has_none() {
        assert_eq!(next_page(&json!({"next_cursor": "c2"}), &step(Value::Null)), None);
    }
}
