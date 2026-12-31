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

use serde_json::{json, Value};

use crate::cassandra::types::PlannedStep;
use crate::handoff::{self, HandoffRef};
use crate::scheduler::inner_loop::{PlanRecord, StepOutcome};
use crate::scheduler::notebook::repeat::{call_key, key_of, CallKey};
use crate::scheduler::notebook::reply::notebook_step_of;
use crate::scheduler::notebook::sift::chain::{list_index, sifts};

/// The key a tool's result holds the next page's token in, and the parameter
/// the same call takes it back in. The mail worker's words
/// (`docs/workers/mail.md`), today the only tool that pages a list.
const NEXT_CURSOR: &str = "next_cursor";
const CURSOR: &str = "cursor";

/// The key that names the step a page was already fetched for.
pub(super) const FETCHED_BY_STEP: &str = "fetched_by_step";

/// What a sift's summary says of the page after `result`, which `step`
/// returned: the call that fetches it, or `{"fetched_by_step": n}` when
/// it is what a sift `over` notebook step `n` goes through. `held` says whether
/// a stashed result is still held; one that is gone can be fetched again, as
/// for the repeat guard. `None` when there is no next page.
pub(super) fn next_page(result: &Value, step: &PlannedStep, plans: &[PlanRecord], held: impl Fn(&HandoffRef) -> bool) -> Option<Value> {
    let call = next_call(result, step)?;
    Some(match fetched_by(plans, &call, held) {
        Some(n) => json!({ FETCHED_BY_STEP: n }),
        None => json!({"tool": call.tool, "method": call.method, "parameters": call.parameters}),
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
        super::next_page(result, step, &[], |_| true)
    }

    /// Step 1's page and the one after it, fetched for step 2 with `outcome`,
    /// and what the summary of a sift over step 1 then says.
    fn after_fetching(outcome: StepOutcome, held: bool) -> Value {
        let page_1 = search_record(1, StepOutcome::Ok(json!({"next_cursor": "c2"})));
        let mut page_2 = search_record(2, outcome);
        page_2.plan.steps[0].parameters["cursor"] = json!("c2");
        let step_1 = page_1.plan.steps[0].clone();
        super::next_page(&json!({"next_cursor": "c2"}), &step_1, &[page_1, page_2], |_| held).expect("there is a next page")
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
        super::next_page(&json!({"next_cursor": "c2"}), &plans[0].plan.steps[0], plans, held).expect("there is a next page")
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

    #[test]
    fn a_call_without_an_object_of_parameters_has_none() {
        assert_eq!(next_page(&json!({"next_cursor": "c2"}), &step(Value::Null)), None);
    }
}
