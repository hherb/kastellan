//! Classification-floor provenance for the inner loop.
//!
//! A task's `classification_floor` can be set five ways (operator flag, CLI
//! keyword inference, an agent mid-task raise, inheritance from an earlier
//! turn of the same conversation, or the default). [`ClassificationFloorSource`]
//! records *which*, and [`raise_floor`] is the one place the agent-raise path
//! is taken (by way of [`apply_floor_raise`] for a request on a plan). All
//! three are re-exported from [`super`] so existing paths
//! (`scheduler::inner_loop::ClassificationFloorSource`) keep resolving.

use serde::{Deserialize, Serialize};

use crate::cassandra::types::{DataClass, Plan};

use super::TaskContext;

/// Provenance of the current `classification_floor` value.
///
/// Carried in [`TaskContext`] and emitted into the
/// `agent/plan.formulate` audit-row payload so operators can trace
/// any DP-blocked plan back to how the floor was set.
///
/// Wire form (lowercase snake_case via serde) matches the
/// operator-visible audit-log token — renaming any branch is an
/// audit-trail contract break. Mirrors the `as_pascal_str` shape on
/// `DataClass`.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClassificationFloorSource {
    /// Operator explicitly passed `--classification-floor X`.
    Operator,
    /// CLI keyword classifier elevated above Public.
    CliInferred,
    /// Agent raised the floor mid-task via `Plan.floor_request`, or via the
    /// `floor_request` of a `sift` call (issue 1165) — or, on a
    /// resume that lost its plan history, the class the agent's steps had
    /// touched became the floor (`asks::resume`).
    AgentRaised,
    /// No inference matched and no operator flag was set.
    Default,
    /// Raised from the classification an earlier turn of this conversation
    /// touched (#701). A follow-up carries that turn's data, so it inherits
    /// that turn's floor.
    ConversationInherited,
}

impl ClassificationFloorSource {
    /// Canonical lowercase snake_case string, identical to the serde wire
    /// form. Used by audit-log payload emitters so the rendered tag is a
    /// formal contract instead of relying on the de-facto stability of
    /// `Debug`. Renaming any branch is an audit-trail contract break.
    pub fn as_snake_str(self) -> &'static str {
        match self {
            ClassificationFloorSource::Operator    => "operator",
            ClassificationFloorSource::CliInferred => "cli_inferred",
            ClassificationFloorSource::AgentRaised => "agent_raised",
            ClassificationFloorSource::Default     => "default",
            ClassificationFloorSource::ConversationInherited => "conversation_inherited",
        }
    }
}

/// Apply `plan.floor_request` to `ctx` if it raises the current floor.
/// Pure side-effect on `ctx`. Returns true iff `ctx` was mutated.
///
/// Never lowers the floor: a `floor_request` whose rank is ≤ the
/// current floor is a no-op (pinned by
/// `agent_floor_request_lower_than_producer_is_ignored`).
///
/// On a successful raise, also flips
/// `ctx.classification_floor_source` to `AgentRaised` and clears
/// `ctx.classification_floor_signals` (the signals explained the
/// original CLI inference, not the elevated floor).
pub(crate) fn apply_floor_raise(ctx: &mut TaskContext, plan: &Plan) -> bool {
    raise_floor(ctx, plan.floor_request)
}

/// [`apply_floor_raise`] for a request that is not on a plan: a `sift`'s call
/// becomes its reads and its pages, several plans or none, so the request on
/// the call itself is what counts (issue 1165).
pub(crate) fn raise_floor(ctx: &mut TaskContext, request: Option<DataClass>) -> bool {
    match request {
        Some(req) if req.rank() > ctx.classification_floor.rank() => {
            ctx.classification_floor = req;
            ctx.classification_floor_source = ClassificationFloorSource::AgentRaised;
            ctx.classification_floor_signals.clear();
            true
        }
        _ => false,
    }
}
