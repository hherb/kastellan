//! The data classes a notebook task has touched (C1), and the class a tick is
//! written with. Pure.

use super::{DataClass, LastCall, NotebookState, PlanRecord, TaskContext};

/// The class of the data a tick for `step` tells about: the class the last
/// call ran at, when that call was for this step; else the task's floor.
///
/// A late tick (its step is already done, issue 1162) gets the highest class
/// the task has touched. Its number does not say which call it tells about:
/// in the campaigns it was mostly the current step's, so the class of the
/// named step would be a guess, and one that can be too low. The
/// answer's ceiling already covers every class in [`touched`], so this
/// raises no answer; it keeps the label the operator sees on the finding
/// (`task.status`) from understating it.
pub(super) fn tick_class(step: u32, state: &NotebookState, last_call: Option<LastCall>, ctx: &TaskContext) -> DataClass {
    let floor = ctx.classification_floor;
    if state.is_done(step) {
        return touched(state, &ctx.plans).into_iter().fold(floor, DataClass::max);
    }
    last_call.filter(|l| l.step == step).map_or(floor, |l| l.classification)
}

/// Every class of data the task touched (C1): each ticked or failed step's,
/// and every dispatched call's — a further call for one step, or a step later
/// replanned away, included.
pub(super) fn touched(state: &NotebookState, plans: &[PlanRecord]) -> Vec<DataClass> {
    let dispatched = plans.iter().flat_map(|r| r.plan.steps.iter().take(r.outcomes().len()).map(|s| s.classification));
    state.touched.iter().copied().chain(dispatched).collect()
}
