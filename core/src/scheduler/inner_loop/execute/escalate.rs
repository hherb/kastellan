//! `Verdict::Escalate` on a plan that is not a refusal: proceed when the
//! operator already approved this exact plan, otherwise raise an operator ask
//! and suspend the task. Moved out of [`super::review_and_dispatch`] to keep
//! that function readable; the body moved verbatim apart from de-indentation,
//! `plan`/`sev` taken by value, and a task end returned as `Some` (the caller
//! wraps it in `Ok`).

use sqlx::PgPool;

use super::*;
use crate::cassandra::types::{Plan, Severity};

/// `Some` when the task ends here (suspended on a new ask, or failed because
/// the ask could not be raised); `None` when a resolved approval covers this
/// exact plan and the caller proceeds as for an `Approve` verdict.
pub(super) async fn escalate(
    pool: &PgPool,
    ctx: &TaskContext,
    plan: &Plan,
    reason: &str,
    sev: Severity,
    outbox: Option<&crate::channel::outbox::ChannelOutbox>,
) -> Option<Executed> {
    // Digest the plan as it stands — after the floor raise,
    // the `data_ceiling` resolution, invoke expansion and
    // namespace completion — because that is what would
    // execute, and the replan runs the same normalisations
    // so the two digests are comparable.
    //
    // Without its `floor_request`: the raise is applied by now and the
    // resumed run starts at the raised floor (#713), where the planner has no
    // reason to ask for it again. ⚠️ So the digest does NOT tell two floors
    // apart (`data_ceiling` shows the floor only where it is above the plan's
    // own class). It need not: a resumed run's floor comes from
    // `resume_state` and is never below the one the plan was approved at.
    let digested = Plan { floor_request: None, ..plan.clone() };
    let digest = crate::cassandra::plan_digest::plan_digest(&digested);
    // ANY resolved ask may carry the approval, not just the
    // newest: a task that escalated at an earlier plan and
    // then at a later one holds two approvals, and this plan
    // is covered by whichever one names its digest.
    let approved = ctx.resolved_asks.iter().find(|a| {
        matches!(asks::decide(a, &digest), asks::AskDecision::Approved)
    });
    if let Some(approval) = approved {
        tracing::info!(
            task_id = ctx.task_id,
            ask_id = approval.id,
            plan_count = ctx.plan_count,
            severity = ?sev,
            "Verdict::Escalate covered by a resolved operator approval for this \
             exact plan; proceeding"
        );
        // The audit trail otherwise reads
        // `cassandra.verdict{kind=escalate}` → step dispatch
        // with nothing in between, and the digest of the plan
        // that RAN appears only in the much earlier
        // `ask.raised` row. This row is what lets a reader
        // show that the plan which executed is the plan that
        // was approved — the single property the digest
        // binding exists to provide.
        asks::emit_approval_applied(
            pool, approval.id, ctx.task_id, &digest,
        ).await;
        // Returns `None`: the caller goes on to the terminal
        // check and step dispatch, exactly as for an
        // `Approve` verdict.
    } else {
        // The run's history travels with the suspension
        // (spec D11). Without it the resumed task rebuilds
        // an EMPTY context and re-formulates every
        // iteration it already ran — re-executing their
        // steps, so an escalation the operator APPROVED
        // would send the same email twice.
        let resume_state = asks::resume_state_from(
            &ctx.plans, &ctx.advisories, &ctx.blocks,
            (ctx.classification_floor, ctx.classification_floor_source),
        );
        match asks::raise_and_suspend(
            pool, ctx.task_id, &digested, reason, sev, Some(&resume_state),
            outbox, ctx.origin.as_ref(),
        )
        .await
        {
            Ok(ask_id) => {
                tracing::info!(
                    task_id = ctx.task_id,
                    ask_id,
                    plan_count = ctx.plan_count,
                    severity = ?sev,
                    reason = %reason,
                    "Verdict::Escalate raised an operator ask; task suspended"
                );
                return Some(Executed::finished(Outcome::AwaitingOperator { ask_id }));
            }
            // Fail the task; do NOT fall back to Block.
            // Degrading silently is the behaviour this slice
            // deletes, and doing it on the one path where the
            // reviewer said a human must decide is the worst
            // place to keep it. If the ask row really was
            // cancelled underneath us, `finalize` is a no-op
            // for it anyway.
            //
            // COVERAGE, stated plainly so nobody assumes more
            // than there is: the *precondition* that makes this
            // arm fire is pinned by
            // `scheduler_asks_e2e::raising_against_a_task_that_is_not_running_is_an_error`
            // — `raise_and_suspend` really does return `Err`
            // rather than orphaning an ask. **This arm itself is
            // not exercised end-to-end**, because reaching it
            // through the lane runner needs the task to stop
            // being `running` between the claim and the review,
            // which no test stages. So a regression that returned
            // `None` here (the caller would then DISPATCH the
            // unapproved plan) or degraded to a Block — the
            // degrade #564 slice 1b deletes — would go green.
            // Keep the `Failed` return.
            Err(e) => {
                tracing::error!(
                    task_id = ctx.task_id,
                    error = %e,
                    "Verdict::Escalate could not raise an operator ask"
                );
                return Some(Executed::finished(Outcome::Failed(format!(
                    "escalation could not be raised: {e}"
                ))));
            }
        }
    }
    None
}
