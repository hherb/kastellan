//! The repeated-call guard (#922).
//!
//! A notebook turn sees only its step's last result, so a model that does
//! not think can lose track and make the same call again and again: DGX task
//! 291 (thinking off on routine turns) alternated between two
//! `mail.get_message` calls for 20 turns. A call identical to one this task
//! already made **successfully** returns the same result, so it is not
//! dispatched; the next turn is told why and replans, thinking. A call that
//! failed may be made again: the failure may be transient, and it gave no
//! facts to continue from.
//!
//! "Identical" is the same tool, method and parameters with every scalar
//! read as text, because the model writes a message id as `"38996"` one turn
//! and `38996` the next. A new page (`offset`) is a different call. So is a
//! sift `over` a step that has fetched a new list since: its parameters are
//! the same words, but they name the step's newest result. And a call a sift
//! has offered since it was last made (`next_page`, a page its step replaced
//! with another) may be made again: once for each offer.
//!
//! A call whose result was handoff-stashed and is no longer held (purged at
//! a suspend, or evicted) is not a repeat: its result is gone, so making it
//! again is the only way back to it (#964). One still held is named in the
//! reason: the model saw only its placeholder, so "its facts belong in your
//! findings" would send it looking for facts it never had (DGX Q6 discarded
//! 35 turns that way, #956).

use serde_json::Value;

use crate::cassandra::types::{InvokeDirective, PlannedStep};
use crate::handoff::{self, HandoffRef};
use crate::scheduler::inner_loop::{PlanRecord, StepOutcome};
use crate::scheduler::notebook::sift::{chain::same_list, next_page::offered_since, params::parse_params, SIFT_READS_DECISION, SIFT_TOOL};

/// The block reason shown to the model for a repeated call: a result
/// stashed whole is named, since the model saw only its placeholder.
pub(crate) fn repeated_call_reason(method: &str, made: &Made) -> String {
    let head = format!("repeated call: `{method}` with these exact parameters was already made in this task, so it was not run again");
    match made {
        Made::Shown => format!("{head} — its facts belong in your findings; continue from them, or make a different call"),
        Made::Stashed(h) => format!(
            "{head} — its result was too big to show and is stashed whole as handoff_ref `{}`: read the rest as \
             the <handoff> block describes, or sift over that step's result",
            h.as_str()
        ),
    }
}

/// How an earlier identical call's result reached the model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Made {
    /// Its result was shown.
    Shown,
    /// Its result was stashed whole and is still held: the model saw only
    /// the placeholder.
    Stashed(HandoffRef),
}

/// Was `step` already dispatched in this task, and did it succeed with a
/// result still to hand? `held` says whether a stash is still held. `None`
/// means the call may be made. Pure.
pub(crate) fn already_made(plans: &[PlanRecord], step: &PlannedStep, held: impl Fn(&HandoffRef) -> bool) -> Option<Made> {
    let key = call_key(step);
    // The list a sift goes over, if `step` is one that parses.
    let over = (step.tool == SIFT_TOOL).then(|| parse_params(&step.parameters).ok()).flatten().map(|p| p.over);
    // A sift's reads reached the planner only as the sift's counts, so they
    // do not count: reading one of those items is a first read. Nor does a
    // sift made before its step fetched a new list, the next page of a search,
    // or a call a later sift offered again.
    plans
        .iter()
        .enumerate()
        .filter(|(_, r)| !r.plan.decision.starts_with(SIFT_READS_DECISION))
        .filter(|(i, _)| over.as_ref().map_or(true, |o| same_list(plans, o, *i)))
        .flat_map(|(i, r)| r.plan.steps.iter().zip(r.outcomes()).map(move |(s, o)| (i, s, o)))
        .find_map(|(i, s, o)| match o {
            StepOutcome::Ok(v) if call_key(s) == key && !offered_since(plans, i, &key) => match handoff::placeholder_ref(v) {
                None => Some(Made::Shown),
                Some(h) => held(&h).then_some(Made::Stashed(h)),
            },
            _ => None,
        })
}

/// Did this task already run skill `d` with the same args, every step
/// succeeding with a result still to hand (#996)? An invoke plan has no step
/// of its own to compare until `execute` expands it, so it is compared by
/// its directive; one that failed partway may be run again. A step stashed
/// whole makes it `Made::Stashed` (the first such ref). Pure.
pub(crate) fn already_invoked(plans: &[PlanRecord], d: &InvokeDirective, held: impl Fn(&HandoffRef) -> bool) -> Option<Made> {
    let same = |p: &InvokeDirective| p.name == d.name && p.args == d.args && textual(&p.params) == textual(&d.params);
    plans.iter().filter(|r| r.plan.invoke_skill.as_ref().is_some_and(same)).find_map(|r| {
        let outcomes = r.outcomes();
        if outcomes.is_empty() || outcomes.len() != r.plan.steps.len() {
            return None;
        }
        let mut stash = None;
        for o in outcomes {
            let StepOutcome::Ok(v) = o else { return None };
            if let Some(h) = handoff::placeholder_ref(v) {
                if !held(&h) {
                    return None;
                }
                stash.get_or_insert(h);
            }
        }
        Some(stash.map_or(Made::Shown, Made::Stashed))
    })
}

/// What makes two calls the same one: the tool, the method and the parameters as text.
pub(crate) type CallKey = (String, String, Value);

pub(crate) fn call_key(step: &PlannedStep) -> CallKey {
    key_of(&step.tool, &step.method, &step.parameters)
}

pub(crate) fn key_of(tool: &str, method: &str, parameters: &Value) -> CallKey {
    (tool.to_string(), method.to_string(), textual(parameters))
}

/// `v` with every number and boolean turned into its text, so `38996` and
/// `"38996"` compare equal. Object keys already compare by value.
fn textual(v: &Value) -> Value {
    match v {
        Value::Number(n) => Value::String(n.to_string()),
        Value::Bool(b) => Value::String(b.to_string()),
        Value::Array(a) => Value::Array(a.iter().map(textual).collect()),
        Value::Object(o) => Value::Object(o.iter().map(|(k, v)| (k.clone(), textual(v))).collect()),
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cassandra::types::{DataClass, Plan};
    use serde_json::json;

    fn made(plans: &[PlanRecord], step: &PlannedStep) -> bool {
        already_made(plans, step, |_| true).is_some()
    }

    fn step(method: &str, params: Value) -> PlannedStep {
        PlannedStep {
            tool: "mail".into(),
            method: method.into(),
            parameters: params,
            returns: "r".into(),
            done_when: "d".into(),
            classification: DataClass::Personal,
        }
    }

    fn record(s: PlannedStep, ran: bool) -> PlanRecord {
        record_with(s, if ran { vec![StepOutcome::Ok(json!({}))] } else { vec![] })
    }

    fn record_with(s: PlannedStep, outcomes: Vec<StepOutcome>) -> PlanRecord {
        let plan = Plan {
            context: String::new(),
            decision: "d".into(),
            rationale: String::new(),
            steps: vec![s],
            result: None,
            data_ceiling: Some(DataClass::Personal),
            refused: None,
            floor_request: None,
            l1_insight: None,
            l3_skill: None,
            invoke_skill: None,
            python_skill: None,
        };
        PlanRecord::new(plan, outcomes)
    }

    fn invoked(name: &str, q: &str, outcomes: Vec<StepOutcome>) -> PlanRecord {
        let mut plan = record(step("mail.a", json!({"q": q})), false).plan;
        plan.steps.push(step("mail.b", json!({"id": q})));
        plan.invoke_skill = Some(directive(name, q));
        PlanRecord::new(plan, outcomes)
    }

    fn directive(name: &str, q: &str) -> InvokeDirective {
        InvokeDirective { name: name.into(), args: [("q".to_string(), q.to_string())].into(), params: Value::Null }
    }

    /// The same skill with the same args is a repeat once every step ran,
    /// while its results are held; other args, another skill, a run that
    /// failed partway, or a purged stash are not.
    #[test]
    fn a_skill_run_whole_is_a_repeat() {
        let ok = || StepOutcome::Ok(json!({}));
        let plans = vec![invoked("s", "x", vec![ok(), ok()])];
        assert!(already_invoked(&plans, &directive("s", "x"), |_| true).is_some());
        assert!(!already_invoked(&plans, &directive("s", "y"), |_| true).is_some());
        assert!(!already_invoked(&plans, &directive("t", "x"), |_| true).is_some());
        let failed = StepOutcome::Err { code: "E".into(), detail: "d".into() };
        assert!(!already_invoked(&[invoked("s", "x", vec![ok(), failed])], &directive("s", "x"), |_| true).is_some());
        let cache = crate::handoff::HandoffCache::new();
        let placeholder = cache.stash_if_oversized(1, &json!({"results": []}), 0).expect("cap 0").placeholder;
        let h = crate::handoff::placeholder_ref(&placeholder).expect("a placeholder");
        let stashed = vec![invoked("s", "x", vec![ok(), StepOutcome::Ok(placeholder)])];
        // #956: a held stash is named, as for a single call.
        assert_eq!(already_invoked(&stashed, &directive("s", "x"), |_| true), Some(Made::Stashed(h)));
        assert_eq!(already_invoked(&plans, &directive("s", "x"), |_| true), Some(Made::Shown));
        assert!(!already_invoked(&stashed, &directive("s", "x"), |_| false).is_some());
    }

    #[test]
    fn the_same_call_is_caught_whatever_the_ids_spelling() {
        let plans = vec![record(step("mail.get_message", json!({"message_id": "38996"})), true)];
        assert!(made(&plans, &step("mail.get_message", json!({"message_id": 38996}))));
        assert!(made(&plans, &step("mail.get_message", json!({"message_id": "38996"}))));
    }

    #[test]
    fn a_different_page_message_or_method_is_a_new_call() {
        let first = json!({"message_id": 38996, "filename": "a.pdf"});
        let plans = vec![record(step("mail.get_attachment_text", first.clone()), true)];
        let mut next_page = first.clone();
        next_page["offset"] = json!(8000);
        assert!(!made(&plans, &step("mail.get_attachment_text", next_page)));
        assert!(!made(&plans, &step("mail.get_attachment_text", json!({"message_id": 38983, "filename": "a.pdf"}))));
        assert!(!made(&plans, &step("mail.get_message", first)));
    }

    #[test]
    fn a_call_that_never_ran_does_not_count() {
        let plans = vec![record(step("mail.get_message", json!({"message_id": 1})), false)];
        assert!(!made(&plans, &step("mail.get_message", json!({"message_id": 1}))));
    }

    #[test]
    fn a_call_that_failed_may_be_retried() {
        let failed = StepOutcome::Err { code: "TIMEOUT".into(), detail: "worker timed out".into() };
        let plans = vec![record_with(step("mail.get_message", json!({"message_id": 1})), vec![failed])];
        assert!(!made(&plans, &step("mail.get_message", json!({"message_id": 1}))));
    }

    /// A sift's reads were never shown to the planner (it saw only the
    /// sift's counts), so reading one of those items again is not a repeat.
    #[test]
    fn a_read_a_sift_made_is_not_a_repeat() {
        let read = step("mail.get_message", json!({"message_id": 1}));
        let mut r = record(read.clone(), true);
        r.plan.decision = format!("{}an invoice", crate::scheduler::notebook::sift::SIFT_READS_DECISION);
        assert!(!made(&[r], &read));
    }

    /// `over: {"step": 1}` names step 1's newest result, so once step 1 has
    /// fetched the next page, the same sift goes over another list: kept as a
    /// repeat, the planner could not sift the second page of a search. The
    /// same sift over the same page is still a repeat.
    #[test]
    fn a_sift_over_a_steps_new_page_is_not_a_repeat() {
        use crate::scheduler::notebook::sift::chain::tests::{params, search_record, sift_record};
        let mut plans = vec![
            search_record(1, StepOutcome::Ok(json!([]))),
            sift_record(params(0, "an invoice"), json!({"scrapbook": "sb:9:2"})),
        ];
        let again = plans[1].plan.steps[0].clone();
        assert!(made(&plans, &again), "the same page");
        plans.push(search_record(2, StepOutcome::Ok(json!([]))));
        assert!(made(&plans, &again), "another step's list changes nothing");
        let mut next_page = search_record(1, StepOutcome::Ok(json!([])));
        next_page.plan.steps[0].parameters["cursor"] = json!("c2");
        plans.push(next_page);
        assert!(!made(&plans, &again), "step 1's next page");
        plans.push(sift_record(params(0, "an invoice"), json!({"scrapbook": "sb:9:5"})));
        assert!(made(&plans, &again), "which has now been sifted");
        plans.push(search_record(1, StepOutcome::Ok(json!([]))));
        assert!(!made(&plans, &again), "the first page fetched again is step 1's list again");
    }

    /// #964: a stashed result the planner saw only as its placeholder is a
    /// repeat while the stash is held (a sift can read it), and not once it
    /// is gone (purged at a suspend): then the call is the way back to it.
    #[test]
    fn a_stashed_call_is_a_repeat_only_while_its_stash_is_held() {
        let cache = crate::handoff::HandoffCache::new();
        let search = step("mail.search", json!({"query": "invoice"}));
        let placeholder = cache.stash_if_oversized(1, &json!({"results": []}), 0).expect("cap 0").placeholder;
        let h = crate::handoff::placeholder_ref(&placeholder).expect("a placeholder");
        let plans = vec![record_with(search.clone(), vec![StepOutcome::Ok(placeholder)])];
        assert_eq!(already_made(&plans, &search, |_| true), Some(Made::Stashed(h)), "held");
        assert_eq!(already_made(&plans, &search, |_| false), None, "gone");
    }

    /// Made, purged, made again (#964): the gone stash is passed over and
    /// the later call decides how the reason reads.
    #[test]
    fn a_gone_stash_gives_way_to_a_later_identical_call() {
        let cache = crate::handoff::HandoffCache::new();
        let search = step("mail.search", json!({"query": "invoice"}));
        let stash = |n: u64| cache.stash_if_oversized(1, &json!({"results": [n]}), 0).expect("cap 0").placeholder;
        let (gone, later) = (stash(1), stash(2));
        let h2 = crate::handoff::placeholder_ref(&later).expect("a placeholder");
        let only_h2 = |h: &HandoffRef| *h == h2;
        let shown_after = vec![record_with(search.clone(), vec![StepOutcome::Ok(gone.clone())]), record(search.clone(), true)];
        assert_eq!(already_made(&shown_after, &search, only_h2), Some(Made::Shown));
        let stashed_after = vec![record_with(search.clone(), vec![StepOutcome::Ok(gone)]), record_with(search.clone(), vec![StepOutcome::Ok(later)])];
        assert_eq!(already_made(&stashed_after, &search, only_h2), Some(Made::Stashed(h2.clone())));
    }

    /// #956: a held stash is named in the reason, because the model saw only
    /// its placeholder and has no facts from it to continue from.
    #[test]
    fn the_reason_names_a_held_stash() {
        let h = HandoffRef::of(b"x");
        let stashed = repeated_call_reason("mail.search", &Made::Stashed(h.clone()));
        assert!(stashed.contains(h.as_str()) && stashed.contains("<handoff>"), "{stashed}");
        assert!(!stashed.contains("findings"), "{stashed}");
        let shown = repeated_call_reason("mail.search", &Made::Shown);
        assert!(shown.contains("findings") && !shown.contains("handoff"), "{shown}");
    }
}
