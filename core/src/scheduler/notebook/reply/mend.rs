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

/// A tick the notebook cannot place, in a reply that ends the task (an
/// `answer` or `infeasible`), is dropped (issue 1105). A model that can
/// answer at once, from what its prompt already holds, ticks "step 1" and
/// answers in one reply, with or without listing that step in the same
/// reply (four DGX tasks failed that way). [`validate`](super::validate)
/// checks a tick against the notebook as it stood *before* the reply, so it
/// would refuse that tick as "not listed". The tick is dropped instead,
/// because nothing reads it: no call ran for the step, so it carries no
/// data class, and the reply ends the task, so no later turn reads its
/// findings. Applied before [`validate`](super::validate), like
/// [`keep_called_step`], so what is checked is what is written.
///
/// The tick is dropped only when the notebook does not list its step and
/// either the notebook lists no step at all or the same reply lists that
/// step. Three ticks are left alone on purpose:
///
/// * a tick beside a `call`: the task goes on, and the step would stand in
///   the notebook as done with no call behind it;
/// * a tick on a step the notebook already lists: the notebook can judge
///   that one, and its findings belong there;
/// * once steps are listed, a tick on a step that nobody lists: a wrong id
///   for a real step, whose findings a rewrite turn may still need. The
///   re-ask names it.
pub(crate) fn drop_unlisted_closing_tick(reply: &mut NotebookReply, state: &NotebookState) {
    let Some(tick) = &reply.tick else { return };
    if reply.call.is_some() {
        return;
    }
    let in_notebook = state.steps.iter().any(|s| s.spec.id == tick.step);
    let in_reply = reply.steps.as_ref().is_some_and(|steps| steps.iter().any(|s| s.id == tick.step));
    if !in_notebook && (state.steps.is_empty() || in_reply) {
        // The step number only: the tick's words are the model's, and model
        // text does not go to the daemon log.
        tracing::info!(step = tick.step, "a notebook reply that ends the task ticks a step the notebook does not list; the tick is dropped (issue 1105)");
        reply.tick = None;
    }
}
