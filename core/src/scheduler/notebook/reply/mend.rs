//! Two slips a model makes in a reply that are mended, not refused.
//!
//! Each is applied by `ask` before [`validate`](super::validate), so the
//! reply that is checked is the reply that is written to the notebook. Both
//! are pure but for the one INFO line the second writes: they change the
//! reply in place and read the notebook as it stood before the reply.
//!
//! A mend is for a slip whose meaning is not in doubt and whose refusal has
//! cost real tasks. Anything else is refused with a reason, and the loop's
//! one re-ask passes that reason on.

use super::NotebookReply;
use crate::scheduler::notebook::state::{NotebookState, StepStatus};

/// A replan that leaves out the pending step the same reply calls keeps it,
/// first: the model meant "these come after the one I am on" (DGX task 292
/// listed only the new steps while calling the current one). Applied before
/// [`validate`], so the step list written is the one checked.
pub(crate) fn keep_called_step(reply: &mut NotebookReply, state: &NotebookState) {
    let (Some(call), Some(steps)) = (&reply.call, &mut reply.steps) else { return };
    if steps.iter().any(|s| s.id == call.step) {
        return;
    }
    if let Some(kept) = state.steps.iter().find(|s| s.spec.id == call.step && s.status == StepStatus::Pending) {
        steps.insert(0, kept.spec.clone());
    }
}

/// An `answer`'s tick on a step that only the same reply lists is dropped
/// (issue 1105). A model that can answer at once, from what its prompt
/// already holds, lists one step, ticks it and answers, all in one reply
/// (three DGX tasks failed that way). [`validate`](super::validate) checks
/// a tick against the notebook as it stood *before* the reply, so it would
/// refuse that tick as "not listed"; and the tick says nothing the answer
/// needs, because the answer is in the same reply and ends the task. Applied
/// before [`validate`](super::validate), like [`keep_called_step`], so what
/// is checked is what is written.
///
/// Three things are left alone on purpose:
///
/// * a tick beside a `call`: the task goes on, and the step would stand in
///   the notebook as done with no call behind it;
/// * a tick on a step the notebook already lists: the notebook can judge
///   that one, and its findings belong there;
/// * a tick on a step that nobody lists: a slip, which the re-ask names.
pub(crate) fn drop_tick_on_own_step(reply: &mut NotebookReply, state: &NotebookState) {
    let (Some(tick), Some(steps), Some(_)) = (&reply.tick, &reply.steps, &reply.answer) else { return };
    let in_notebook = state.steps.iter().any(|s| s.spec.id == tick.step);
    if !in_notebook && steps.iter().any(|s| s.id == tick.step) {
        // The step number only: the tick's words are the model's, and model
        // text does not go to the daemon log.
        tracing::info!(step = tick.step, "notebook answer ticks a step its own reply lists; the tick is dropped (issue 1105)");
        reply.tick = None;
    }
}
