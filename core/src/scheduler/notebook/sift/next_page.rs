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
//! time, so the summary then names the step that holds the page. In kbench's
//! `mail.list_since` 1301 (campaign 20261230T104808) the planner sifted page 1
//! a second time, was offered page 2's call again, and made that refused call
//! until the deadline.

use serde_json::{json, Value};

use crate::cassandra::types::PlannedStep;
use crate::handoff::{self, HandoffRef};
use crate::scheduler::inner_loop::{PlanRecord, StepOutcome};
use crate::scheduler::notebook::repeat::call_key;
use crate::scheduler::notebook::reply::notebook_step_of;

/// The key a tool's result holds the next page's token in, and the parameter
/// the same call takes it back in. The mail worker's words
/// (`docs/workers/mail.md`), today the only tool that pages a list.
const NEXT_CURSOR: &str = "next_cursor";
const CURSOR: &str = "cursor";

/// The key that names the step a page was already fetched for.
pub(super) const FETCHED_BY_STEP: &str = "fetched_by_step";

/// What a sift's summary says of the page after `result`, which `step`
/// returned: the call that fetches it, or `{"fetched_by_step": n}` when
/// `plans` already hold it as notebook step `n`'s result. `held` says whether
/// a stashed result is still held; one that is gone can be fetched again, as
/// for the repeat guard. `None` when there is no next page.
pub(super) fn next_page(result: &Value, step: &PlannedStep, plans: &[PlanRecord], held: impl Fn(&HandoffRef) -> bool) -> Option<Value> {
    let call = next_call(result, step)?;
    Some(match fetched_by(plans, &call, held) {
        Some(n) => json!({ FETCHED_BY_STEP: n }),
        None => json!({"tool": call.tool, "method": call.method, "parameters": call.parameters}),
    })
}

/// The notebook step whose result `call` already was, the newest when
/// several made it, if that result is still to hand.
fn fetched_by(plans: &[PlanRecord], call: &PlannedStep, held: impl Fn(&HandoffRef) -> bool) -> Option<u32> {
    let key = call_key(call);
    plans.iter().rev().find_map(|rec| match (rec.plan.steps.last(), rec.outcomes().last()) {
        (Some(s), Some(StepOutcome::Ok(v))) if call_key(s) == key && handoff::placeholder_ref(v).map_or(true, |h| held(&h)) => {
            notebook_step_of(&rec.plan)
        }
        _ => None,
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
