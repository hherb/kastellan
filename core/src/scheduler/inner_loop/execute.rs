//! Review and dispatch of one formulated plan — moved verbatim out of the
//! classic loop (retired in #993) so the notebook loop (#922) runs every
//! call through the **same** floor raise, ceiling resolution, audit rows,
//! invoke expansion, method qualification, CASSANDRA review, verdict
//! handling, terminal check and dispatch.
//!
//! What was a `return finish!(…)` in the loop is [`Executed::Finished`];
//! what was a `continue` is [`Executed::Again`]; falling off the end (the
//! record pushed onto `ctx.plans`) is [`Executed::Dispatched`].

use std::collections::BTreeSet;

use sqlx::PgPool;

use super::*;
use crate::cassandra::types::{Plan, PythonSkillCandidate};
use crate::memory::l3py_invoke::PY_EXEC_TOOL;
use crate::scheduler::agent::FormulationMeta;

/// How a rejected invoke's block begins; read by `notebook::run::again_code`.
pub(crate) const INVOKE_REJECTED_BLOCK: &str = "invoke_rejected: ";

/// The loop counters the moved code reads and bumps.
#[derive(Debug, Default)]
pub(crate) struct ExecState {
    /// Every `StepDispatcher::dispatch_step` call this task makes (success
    /// or failure). Reported back in `InnerLoopResult` for the spec §7
    /// `task.finalize` summary row.
    pub dispatch_count: u32,
    /// Set once an invoked skill's steps are dispatched (not when it is
    /// expanded: an invoke that review blocks ran nothing, #1011). ANDed
    /// into the terminal skill capture so an invoke-driven task never
    /// re-crystallises the skill it just ran (forecloses a crystallise →
    /// pin → invoke → re-crystallise cycle).
    pub invoke_used: bool,
    /// Whether a resumed run made ≥ 1 call before its pause (issue 1006):
    /// those calls ground a skill as this run's own `dispatch_count` does,
    /// which restarts at 0.
    pub dispatched_before: bool,
    /// Set once the agent gathers ≥1 successful tool observation. Gates the
    /// forced-synthesis fallback: with nothing gathered there is nothing to
    /// synthesize, so the cap fails hard.
    pub gathered: bool,
}

impl ExecState {
    /// A resumed run's state, from the plans it brings back (C3): each
    /// record is a plan whose steps ran before the pause, except a sift's own
    /// record, which holds its summary (its reads have their own record).
    /// Pure; empty `plans` (a fresh run) gives the default.
    pub(crate) fn resumed(plans: &[PlanRecord]) -> Self {
        let ran = |r: &&PlanRecord| !crate::scheduler::notebook::sift::is_sift_summary(&r.plan);
        ExecState {
            gathered: plans.iter().any(|r| r.outcomes().iter().any(|o| matches!(o, StepOutcome::Ok(_)))),
            dispatched_before: plans.iter().filter(ran).any(|r| !r.outcomes().is_empty()),
            invoke_used: plans.iter().any(|r| r.plan.invoke_skill.is_some()),
            ..ExecState::default()
        }
    }

    /// The grounding gate on a completed answer's `l3_skill` / `python_skill`:
    /// kept only when the task ran ≥ 1 tool call (a pure-text answer teaches
    /// no procedure), invoked no skill, and the answer is not the forced
    /// one (a best-effort wrap-up under the cap is no demonstrated procedure).
    pub(crate) fn may_crystallise(&self, synth_turn: bool) -> bool {
        (self.dispatch_count >= 1 || self.dispatched_before) && !self.invoke_used && !synth_turn
    }
}

/// Did a `python-exec` call in `plans` run exactly `py.code`, with `params`
/// holding exactly the names `py` declares, and exit 0 (#1004, #1065)? An
/// answer's `python_skill` is kept only then: an operator reads an
/// agent-raised Python skill as code the agent ran, so code written on the
/// spot, code that raised (a Python exception is a successful call with a
/// nonzero `exit_code`), or a declaration other than the inputs it ran with
/// (which every later invoke would then be held to) is dropped. `plans`
/// includes a resumed run's restored records, so a run before the pause
/// counts. Pure.
///
/// shortcut: an output over the handoff cap is stashed and its placeholder
/// has no `exit_code`, so that run grounds nothing; read the stash if a
/// skill printing > 64 KiB ever needs keeping.
pub(crate) fn ran_by_python_exec(plans: &[PlanRecord], py: &PythonSkillCandidate) -> bool {
    let clean = |o: &StepOutcome| {
        matches!(o, StepOutcome::Ok(v) if v.get("exit_code").and_then(serde_json::Value::as_i64) == Some(0))
    };
    // Trimmed as validation will store them; absent, `null` or `{}` is none.
    let declared: BTreeSet<&str> = py.parameters.iter().map(|p| p.name.trim()).collect();
    fn sent(step: &PlannedStep) -> BTreeSet<&str> {
        let params = step.parameters.get("params").and_then(serde_json::Value::as_object);
        params.into_iter().flat_map(|o| o.keys().map(String::as_str)).collect()
    }
    plans.iter().any(|r| {
        r.plan.steps.iter().zip(r.outcomes()).any(|(step, outcome)| {
            step.tool == PY_EXEC_TOOL
                && step.parameters.get("code").and_then(serde_json::Value::as_str) == Some(py.code.as_str())
                && sent(step) == declared
                && clean(outcome)
        })
    })
}

/// How a plan's steps are dispatched.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StepPolicy {
    /// Any plan: at most [`MAX_STEPS_PER_PLAN`] steps, and the first failed
    /// step ends the plan (the next one may depend on it).
    Plan,
    /// A sift's reads (#922, K3): independent reads of one item each, so a
    /// failed read is counted and the rest still run; capped by the
    /// operator's `KASTELLAN_SIFT_MAX_READS` instead (K3c).
    SiftReads { cap: usize },
}

impl StepPolicy {
    /// The most steps one plan may carry under this policy.
    pub(crate) fn cap(self) -> usize {
        match self {
            StepPolicy::Plan => MAX_STEPS_PER_PLAN,
            StepPolicy::SiftReads { cap } => cap,
        }
    }

    /// Does a failed step end the plan?
    pub(crate) fn stops_on_error(self) -> bool {
        match self {
            StepPolicy::Plan => true,
            StepPolicy::SiftReads { .. } => false,
        }
    }
}

/// How one plan ended.
pub(crate) enum Executed {
    /// The task ends with this outcome. Boxed: a `Finished` is far larger
    /// than the other variants (`clippy::large_enum_variant`).
    Finished(Box<Finished>),
    /// The plan was blocked or its invoke refused; formulate again.
    Again,
    /// The plan's steps ran; their record is the last of `ctx.plans`.
    Dispatched,
}

/// A task's end, with what a `Completed` plan raised for memory.
pub(crate) struct Finished {
    pub outcome: Outcome,
    pub insight: Option<String>,
    pub skill: Option<crate::cassandra::types::L3SkillCandidate>,
    pub python_skill: Option<crate::cassandra::types::PythonSkillCandidate>,
}

impl Executed {
    fn finished(outcome: Outcome) -> Self {
        Executed::Finished(Box::new(Finished { outcome, insight: None, skill: None, python_skill: None }))
    }
}

/// Review `plan` and, when it is approved and not terminal, dispatch its
/// steps under `policy`. `synth_turn` and `exhausted` are the loop's: on a
/// forced-synthesis turn a non-terminal plan fails instead of running.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn review_and_dispatch(
    pool: &PgPool,
    review: &ChainReviewStage,
    dispatcher: &dyn StepDispatcher,
    ctx: &mut TaskContext,
    mut plan: Plan,
    meta: &FormulationMeta,
    synth_turn: bool,
    exhausted: Option<ceiling::Exhausted>,
    st: &mut ExecState,
    outbox: Option<&crate::channel::outbox::ChannelOutbox>,
    policy: StepPolicy,
) -> Result<Executed, InnerLoopError> {
    use kastellan_db::tasks;

    // Agent-side floor-raise: if the plan requests a higher floor than
    // the producer set, elevate ctx BEFORE the audit row is written
    // (so the row reflects the elevated floor + AgentRaised source)
    // and BEFORE the reviewer chain runs (so DP sees the new floor
    // for I1 + I2 checks).
    if apply_floor_raise(ctx, &plan) {
        tracing::info!(
            task_id = ctx.task_id,
            plan_count = ctx.plan_count,
            new_floor = ctx.classification_floor.as_pascal_str(),
            "agent raised classification floor"
        );
    }

    // Resolve an absent `data_ceiling` against the task floor (#506).
    //
    // Position is load-bearing on all three sides:
    //   * AFTER `apply_floor_raise`, so an agent-raised floor is the one
    //     resolved against — resolving first would pin the ceiling to the
    //     producer's lower floor and let I1 pass on a plan the agent itself
    //     said needed a higher one.
    //   * BEFORE the audit write, so the `plan.formulate` row records the
    //     value policy actually enforced, together with its provenance.
    //   * BEFORE L3 expansion and review, which are the two readers of the
    //     resolved value (expansion stamps it onto generated steps; the
    //     deterministic screen enforces I1/I3 with it).
    //
    // Written back into `plan` so there is exactly ONE resolved value in
    // play. Recomputing it per reader is how a numerator and a denominator
    // end up disagreeing with no way to tell which is wrong.
    let resolved = resolve_data_ceiling(plan.data_ceiling, ctx.classification_floor);
    plan.data_ceiling = Some(resolved.ceiling);
    if resolved.source == DataCeilingSource::FloorResolved {
        tracing::warn!(
            task_id = ctx.task_id,
            plan_count = ctx.plan_count,
            resolved_to = resolved.ceiling.as_pascal_str(),
            "plan omitted `data_ceiling`; resolved to the task classification floor. \
             The model should emit the field explicitly."
        );
    }

    write_audit_plan_formulate(pool, ctx, &plan, meta, resolved.source).await?;

    // 1b. L3 autonomous invoke expansion (before review, so the
    // reviewer governs the concrete steps). Presence of `invoke_skill`
    // triggers this branch; a malformed directive or a refused gate is
    // audited + fed back as a block so the agent replans — never a
    // silent fall-through to dispatching co-supplied steps. `plan` is
    // `mut`; we resolve the directive to OWNED data first so the borrow
    // from `validate_invoke` ends before we assign `plan.steps`.
    let mut current_invoke: Option<(i64, String)> = None;
    if plan.invoke_skill.is_some() {
        match expand_invoke_skill(pool, dispatcher, &plan, resolved.ceiling).await? {
            InvokeExpansion::Refused(reasons) => {
                for r in &reasons {
                    ctx.blocks.push(format!("{INVOKE_REJECTED_BLOCK}{r}"));
                }
                return Ok(Executed::Again); // bounded by plan_count cap on next iter
            }
            InvokeExpansion::Expanded { steps, memory_id, name } => {
                plan.steps = steps;
                current_invoke = Some((memory_id, name));
            }
        }
    }

    // 1c. Complete an omitted method namespace (`get_attachment_text` →
    // `mail.get_attachment_text`) on the plan itself, once.
    //
    // Placed after invoke expansion so expanded steps are covered too, and
    // before review so CASSANDRA, the plan digest, the per-step output cap
    // and both audit payloads all see the method that will actually be put
    // on the wire. The planner's own wording is not lost: `plan.formulate`
    // was already written above, from the plan as it arrived.
    //
    // The dispatcher re-checks at the chokepoint, which is a no-op once a
    // name is qualified (an exactly-advertised method is never rewritten) —
    // kept because the chokepoint, not this loop, is what every dispatch
    // path goes through.
    qualify_plan_methods(dispatcher, ctx.task_id, &mut plan.steps);

    // 2. CASSANDRA review
    let rctx = ReviewStageContext {
        task_id: ctx.task_id,
        instruction: &ctx.instruction,
        classification_floor: ctx.classification_floor,
        plan_count: ctx.plan_count,
    };
    let verdict_start = std::time::Instant::now();
    let verdict = review.review(&plan, &rctx).await;
    write_audit_verdict(pool, ctx, &verdict, verdict_start.elapsed().as_millis() as u64).await?;

    // Precedence (issue #23 spec §2):
    //   Verdict CB                       → Outcome::Blocked   (reviewer wins)
    //   Escalate, no CB, no refusal      → Outcome::AwaitingOperator (#564 slice 1b),
    //                                      unless the operator already approved
    //                                      this exact plan, which proceeds.
    //                                      With a refusal present the row below
    //                                      wins — Escalate does NOT suspend a
    //                                      refusal plan (see the arm's else).
    //   plan.refused.is_some(), no CB    → Outcome::Refused   (agent's refusal stands)
    //   plan terminal, neither           → Outcome::Completed
    //   non-terminal                     → execute steps
    match &verdict {
        Verdict::ConstitutionalBlock { principle, reason } =>
            return Ok(Executed::finished(Outcome::Blocked { principle: *principle, reason: reason.clone() })),
        Verdict::Block(reason) => {
            // When the agent self-refused, Block does not loop back —
            // the refusal is already terminal. Fall through to the
            // if-let-Some check below. For normal (non-refusal) plans,
            // continue so the agent can revise.
            if plan.refused.is_none() {
                ctx.blocks.push(reason.clone());
                return Ok(Executed::Again);  // bounded by plan_count cap on next iter
            }
        }
        Verdict::Escalate(reason, sev) => {
            // Same rationale as Block: a refusal plan must not loop.
            //
            // For a non-refusal plan the reviewer said a human must
            // decide, so this raises an operator ask and suspends the
            // task — unless the operator already approved *this exact
            // plan*, in which case it proceeds.
            if plan.refused.is_none() {
                if let Some(end) = escalate::escalate(pool, ctx, &plan, reason, *sev, outbox).await {
                    return Ok(end);
                }
            } else {
                // Escalate on a refusal plan: refusal stands and no
                // degradation happens (the loop terminates). Surface
                // a journal line so operators grepping for Escalate
                // events don't silently miss this case.
                tracing::info!(
                    task_id = ctx.task_id,
                    plan_count = ctx.plan_count,
                    severity = ?sev,
                    reason = %reason,
                    "Verdict::Escalate on refusal plan — refusal stands, no degradation"
                );
            }
        }
        Verdict::Advisory(c) => {
            // Only record advisory when the plan is not a refusal;
            // no point accumulating advisories we are about to discard.
            if plan.refused.is_none() {
                ctx.advisories.push(c.clone());
            }
            // proceed in both cases — falls through to the refusal check
        }
        Verdict::Approve => { /* proceed */ }
    }

    // Agent self-declared a constitutional refusal. Reviewer's non-CB
    // verdict (Approve / Advisory / Block / Escalate) does NOT override —
    // refusal is terminal. The verdict row is already audit-logged above.
    // Steps (if any) are dropped: execution is unsafe under a self-declared
    // violation, and looping would spin until the plan cap (wrong).
    if let Some(refused) = plan.refused.clone() {
        let body = plan.result.as_ref()
            .and_then(|v| v.get("body"))
            .and_then(|b| b.as_str())
            .map(String::from)
            .unwrap_or_default();
        return Ok(Executed::finished(Outcome::Refused {
            principle: refused.principle,
            reason: refused.reason,
            body,
        }));
    }

    // 3. Terminal check
    if plan.is_terminal() {
        let result = plan.result.clone()
            .unwrap_or_else(|| serde_json::json!({"kind": "text", "body": ""}));
        // Capture the agent-raised l1_insight on the EXACT iteration where
        // Outcome::Completed will fire. We use plan.completion_insight()
        // which encapsulates the gate (is_terminal && l1_insight.is_some()).
        let captured_l1_insight: Option<String> = plan.completion_insight().map(|s| s.to_string());
        let keep = st.may_crystallise(synth_turn);
        let captured_l3_skill = plan.completion_skill().filter(|_| keep).cloned();
        let captured_python_skill = plan
            .completion_python_skill()
            .filter(|py| keep && ran_by_python_exec(&ctx.plans, py))
            .cloned();
        return Ok(Executed::Finished(Box::new(Finished {
            outcome: Outcome::Completed(result),
            insight: captured_l1_insight,
            skill: captured_l3_skill,
            python_skill: captured_python_skill,
        })));
    }

    // Forced-synthesis turn: the model was told to answer now. A
    // terminal plan already returned `Outcome::Completed` above (and a
    // self-refusal returned `Outcome::Refused`). If it STILL returned a
    // non-terminal plan, do NOT execute more tool steps — fail at the
    // cap rather than spending another gather round.
    if synth_turn {
        // A synthesis turn that a TIMEOUT forced (#774) never reached the
        // cap, so it must not say it did — operators count cap rows.
        let Some(which) = exhausted else {
            return Ok(Executed::finished(Outcome::Failed(llm_failure::forced_synthesis_no_answer_detail(
                &llm_failure::GatheredWork::from_plans(&ctx.plans),
            ))));
        };
        // `ctx.plan_count` is now `max_plans + 1` (the synthesis turn spent
        // one extra formulation), so the detail prints `max_plans` twice
        // rather than read as an off-by-one (`6>=5`).
        return Ok(Executed::finished(Outcome::Failed(ceiling::exhausted_detail(which, ctx.max_plans, true))));
    }

    // 4. Execute steps
    // Per-plan step budget (security audit 2026-09-02, F5): nothing bounded
    // how many tool dispatches ONE plan could carry — only the number of
    // plan iterations (`max_plans`) — so a planner steered by injected
    // content could enqueue hundreds of fetches/sends in a single turn,
    // each retained in the plan record. A plan over the cap is refused
    // whole, like an iteration-cap overrun, rather than truncated (a
    // truncated plan would execute a prefix the planner never reviewed).
    let cap = policy.cap();
    if plan.steps.len() > cap {
        return Ok(Executed::finished(Outcome::Failed(format!(
            "plan_step_cap_exceeded ({} > {cap}); refusing to execute a plan with more than \
             {cap} steps in one iteration",
            plan.steps.len(),
        ))));
    }

    // Only now is an invoked skill about to run (#1011): any return above
    // (a block, an ask, a refusal, a forced answer, the step cap) ran nothing.
    if current_invoke.is_some() {
        st.invoke_used = true;
    }
    let mut outcomes: Vec<StepOutcome> = Vec::with_capacity(plan.steps.len());
    for step in &plan.steps {
        if tasks::observe_state(pool, ctx.task_id).await? == "cancelled" {
            return Ok(Executed::finished(Outcome::Cancelled));
        }
        let outcome = dispatcher.dispatch_step(ctx.task_id, step).await;
        st.dispatch_count = st.dispatch_count.saturating_add(1);
        let is_err = outcome.is_err();
        outcomes.push(outcome);
        if is_err && policy.stops_on_error() { break; }
    }

    let steps_total = plan.steps.len();
    let steps_executed = outcomes.len();
    let any_err = outcomes.iter().any(|o| o.is_err());
    // Arm the forced-synthesis fallback once any step actually succeeds:
    // there is now a real observation to synthesize an answer from.
    if outcomes.iter().any(|o| matches!(o, StepOutcome::Ok(_))) {
        st.gathered = true;
    }
    write_audit_plan_outcome(
        pool, ctx, steps_executed, steps_total, any_err,
    ).await?;

    if let Some((memory_id, skill_name)) = &current_invoke {
        let payload = build_l3_invoke_outcome_payload(
            *memory_id, skill_name, steps_executed, steps_total, any_err,
        );
        kastellan_db::audit::insert(
            pool, SCHEDULER_AUDIT_ACTOR, ACTION_L3_INVOKE_OUTCOME, payload,
        ).await?;
    }

    let record = PlanRecord::new(plan, outcomes);
    // A block only the planner-summary sink made is otherwise invisible:
    // the planner sees `withheld` and no source screen wrote a row (#702
    // review). Written here, at the one live append point, and never on
    // resume, which rebuilds records it already recorded. Best-effort, like
    // `post_process`'s rows: losing the forensic row must not fail the task.
    for payload in record.sink_block_audit_payloads(ctx.task_id, ctx.plan_count) {
        if let Err(e) = kastellan_db::audit::insert(pool, "policy", "injection.blocked", payload).await {
            tracing::error!(task_id = ctx.task_id, error = %e, "sink injection.blocked audit insert failed");
        }
    }
    ctx.plans.push(record);
    Ok(Executed::Dispatched)
}

mod escalate;

#[cfg(test)]
pub(crate) mod tests;
