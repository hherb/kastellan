//! What an operator approval binds to (#564, spec D1/D2).
//!
//! Wired since slice 1b: the inner loop's `Verdict::Escalate` arm digests
//! the plan it is about to escalate, `scheduler::asks::raise_and_suspend`
//! writes that digest to `asks.plan_digest`, and `scheduler::asks::decide`
//! is the consult-the-resolved-ask path described below.
//!
//! When CASSANDRA escalates a plan, the ask records a **digest** of that
//! plan rather than the plan itself. On resume the agent replans from
//! scratch — `run_one` restores the plans the run had completed and its
//! floor (`scheduler::asks::resume`), but not the escalated plan itself,
//! which never ran — and goes through review again as normal. If the new
//! plan's digest matches the approved one, the `Escalate` arm consults the
//! resolved ask instead of raising a second one. A *different* plan
//! escalates afresh.
//!
//! That keeps "every plan is reviewed" intact with no bypass carve-out, and
//! closes the approve-plan-P-run-plan-P′ gap by construction.
//!
//! # What the digest covers, and why it is written as an exclusion
//!
//! **Excluded** — exactly four fields: plan-level `context` and
//! `rationale`, per-step `returns` and `done_when`. These are narration the
//! planner regenerates differently on every call, and none is read by
//! anything that acts: `dispatch_step` uses `tool`/`method`/`parameters`,
//! and `cassandra::deterministic` reads `classification` and
//! `data_ceiling`.
//!
//! **`decision` counts only on a plan with no steps**, where it is what
//! makes the plan terminal (`Plan::is_terminal`). On a plan with steps its
//! wording is narration too: a notebook call's plan copies the call's
//! `returns` into it (`notebook::reply::call_plan`), and a sift's reads copy
//! the sift's criterion. Counting it there asked the operator again for every
//! rewording (issue 1082).
//!
//! **One thing in it still counts there: the code-written prefix of a sift's
//! reads** (`SIFT_READS_DECISION`), without the criterion after it. A sift's
//! reads go to its sorter and the planner never sees their text; the same
//! call made directly puts that text in the planner's view. An approval of
//! one must not cover the other.
//!
//! **Included** — everything else, including fields whose relevance is not
//! obvious: `floor_request` (feeds `apply_floor_raise`, so it changes the
//! floor the whole plan is reviewed against; the `Escalate` arm clears it
//! once applied, see `inner_loop::execute::escalate`), `result` (on a
//! terminal plan with no steps, the result IS what the operator approved),
//! `refused`, and the four agent-emitted candidate fields `l1_insight`,
//! `l3_skill`, `invoke_skill`, and `python_skill` — none of these is
//! narration either, and a replan that keeps the same steps but swaps in a
//! different crystallisation candidate or skill invocation is not the plan
//! that was approved.
//!
//! **Stating it as an exclusion list is load-bearing.** An earlier draft
//! named the included fields and had already silently dropped
//! `floor_request`. An inclusion list makes *forgetting* the failure mode,
//! and forgetting fails unsafely — an approval carrying to a plan that
//! differs in the forgotten field. As an exclusion list, a new `Plan` field
//! defaults to counted, so a future omission merely re-escalates a plan
//! that did not need it.
//!
//! The trade-off still cuts both ways. Digest everything including prose
//! and it never matches on replan, so approvals never carry and the binding
//! is decorative. Digest too little and an approval covers a plan that does
//! something else.
//!
//! ⚠️ **This selection is PROVISIONAL and has to prove itself in real use.**
//! The revisit trigger is the first real escalation that re-escalates on a
//! semantically identical replan — boundary too wide, and with an exclusion
//! list that is the expected direction to be wrong in. The opposite signal,
//! an approval carrying to a plan the operator would not recognise, is far
//! more serious. Whichever fires first, re-derive this list from what
//! `dispatch_step` and `cassandra::deterministic` read *at that time*, not
//! from this comment.
//!
//! ⚠️ **Canonical serialization is a property of one build, not an eternal
//! one, and that matters because the digest outlives the process that
//! computed it.** `asks.plan_digest` is written to Postgres and a raised
//! ask can survive a daemon restart — it sits `pending` for up to its
//! `deadline_at`, which is measured in hours, not the seconds a process
//! lives for. So a digest computed by build N and a digest computed by
//! build N+1 for what a human would call "the same plan" can be compared
//! against each other for real, not just hypothetically. Any change to
//! `canonical_form` between those builds — a field added or removed from
//! the constructed `json!`, one reordered inside a nested structure that
//! is not itself a `serde_json::Map` — makes the two digests disagree.
//! This still fails SAFE: a mismatch only re-escalates, and the operator
//! sees what looks like a duplicate ask rather than a stale approval
//! silently carrying over to a different plan. That is why this is
//! recorded as a caveat rather than fixed — there is nothing here to fix,
//! only a property future readers should not assume holds across a
//! deploy.
//!
//! # Canonicality
//!
//! The digest is SHA-256 over `serde_json`'s serialization of a reduced
//! `Value`. This is canonical **because `serde_json::Map` is a `BTreeMap`**
//! — the `preserve_order` feature is not enabled anywhere in this workspace
//! — so object keys serialize in sorted order regardless of how the planner
//! happened to emit them. `parameter_key_insertion_order_does_not_change_the_digest`
//! is the tripwire that fires if anyone ever turns that feature on.

use sha2::{Digest, Sha256};

use super::types::Plan;
use crate::scheduler::notebook::sift::SIFT_READS_DECISION;

/// Version of the reduction rule [`canonical_form`] applies. Bump on any
/// change to which fields are included or how they are shaped.
const CANONICAL_FORM_VERSION: u32 = 2;

/// Lowercase hex SHA-256 (64 chars) over the plan's executable surface.
///
/// See the module docs for exactly which fields count and why. Two plans
/// that would execute identically produce the same digest even if their
/// prose differs entirely.
pub fn plan_digest(plan: &Plan) -> String {
    // `to_vec` on a Value built from owned data cannot fail: there are no
    // non-string map keys and no NaN/Inf floats can reach here from a
    // parsed plan (serde_json rejects them at parse time). `expect` rather
    // than a silent fallback — a digest that quietly became a constant
    // would make every approval match every plan.
    let bytes = serde_json::to_vec(&canonical_form(plan))
        .expect("canonical_form yields plain JSON values, which always serialize");

    let mut h = Sha256::new();
    h.update(&bytes);
    let digest = h.finalize();

    let mut s = String::with_capacity(64);
    for b in digest {
        use std::fmt::Write;
        write!(s, "{b:02x}").expect("write to String cannot fail");
    }
    s
}

/// Reduce a plan to what the digest covers: everything except the four
/// narration fields, and the wording of `decision` where the plan has steps.
///
/// Written as an explicit construction rather than a serialize-then-delete
/// so the compiler names any new `Plan` field here — a missing field is a
/// compile error at the destructuring below, not a silent exclusion.
fn canonical_form(plan: &Plan) -> serde_json::Value {
    // Destructured, so adding a field to `Plan` fails to compile until
    // someone decides whether it counts. `..` is deliberately NOT used.
    let Plan {
        context: _,   // narration — excluded
        rationale: _, // narration — excluded
        decision,
        steps,
        result,
        data_ceiling,
        refused,
        floor_request,
        l1_insight,
        l3_skill,
        invoke_skill,
        python_skill,
    } = plan;

    // The terminal marker on a plan without steps. On one with steps it is
    // narration, apart from the prefix that marks a sift's reads.
    let decision = if steps.is_empty() {
        Some(decision.as_str())
    } else {
        decision.starts_with(SIFT_READS_DECISION).then_some(SIFT_READS_DECISION)
    };

    let steps: Vec<serde_json::Value> = steps
        .iter()
        .map(|s| {
            // Same treatment for PlannedStep.
            let crate::cassandra::types::PlannedStep {
                tool,
                method,
                parameters,
                returns: _,   // narration — excluded
                done_when: _, // narration — excluded
                classification,
            } = s;
            serde_json::json!({
                "tool":           tool,
                "method":         method,
                "parameters":     parameters,
                "classification": classification,
            })
        })
        .collect();

    serde_json::json!({
        // Domain separation + a deliberate bump point. Without a tag this
        // is a bare SHA-256 over a JSON object, indistinguishable in
        // principle from every other SHA-256-over-JSON in the system, and
        // a change to the field selection below moves every digest with
        // no marker saying which rule produced which value. Bump this
        // whenever the selection changes; a mismatch across the bump then
        // re-escalates (the safe direction) for a nameable reason.
        "v":             CANONICAL_FORM_VERSION,
        // Every Option serializes to `null` when absent, deliberately:
        // absence must not digest the same as any present value (#506's
        // "absence is not a value" lesson, applied here to `data_ceiling`
        // and `floor_request` alike).
        "decision":      decision,
        "steps":         steps,
        "result":        result,
        "data_ceiling":  data_ceiling,
        "refused":       refused,
        "floor_request": floor_request,
        "l1_insight":    l1_insight,
        "l3_skill":      l3_skill,
        "invoke_skill":  invoke_skill,
        "python_skill":  python_skill,
    })
}

#[cfg(test)]
mod tests;
