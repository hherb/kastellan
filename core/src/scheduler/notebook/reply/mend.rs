//! Three slips a model makes in a reply that are mended, not refused.
//!
//! Each is applied by `ask` before [`validate`](super::validate), so the
//! reply that is checked is the reply that is written to the notebook. They
//! are pure but for the one INFO line the last two write: they change the
//! reply in place and read the notebook as it stood before the reply. A slip
//! that can be seen without the notebook is read past in `reply/parse.rs`.
//!
//! A mend is for a slip whose meaning is not in doubt and whose refusal has
//! cost real tasks. Anything else is refused with a reason, and the loop's
//! one re-ask passes that reason on.

use super::NotebookReply;
use crate::scheduler::notebook::state::{NotebookState, StepSpec, StepStatus};

/// Every mend, in the order they apply. `state` is the notebook as it stood
/// before the reply.
pub(crate) fn mend(reply: &mut NotebookReply, state: &NotebookState) {
    keep_called_step(reply, state);
    list_called_step(reply, state);
    drop_unlisted_closing_tick(reply, state);
}

/// A replan that leaves out the pending step the same reply calls keeps it,
/// first: the model meant "these come after the one I am on" (DGX task 292
/// listed only the new steps while calling the current one). Applied before
/// [`validate`], so the step list written is the one checked.
pub(super) fn keep_called_step(reply: &mut NotebookReply, state: &NotebookState) {
    let (Some(call), Some(steps)) = (&reply.call, &mut reply.steps) else { return };
    if steps.iter().any(|s| s.id == call.step) {
        return;
    }
    if let Some(kept) = state.steps.iter().find(|s| s.spec.id == call.step && s.status == StepStatus::Pending) {
        steps.insert(0, kept.spec.clone());
    }
}

/// A call for a step that nothing lists, in a reply without `steps`, lists
/// it (issue 1165): the model ticks the current step 1 and calls step 2,
/// which it never listed. The call says all that a step says (what it brings,
/// its tool, when it is done), so the step is written from it.
///
/// It goes **before** the steps still pending: a call's result is shown while
/// its step is the current one (issue 1168).
///
/// Left to [`validate`](super::validate), which refuses the first four and
/// judges the last by its own rule:
///
/// * a reply that leaves the current step open: that step's last result would
///   not be shown again, although no tick recorded it, and when the repeat
///   guard stops the call nothing is shown in its place;
/// * a reply with its own `steps` that leave the called one out: the number or
///   the list could be the mistake;
/// * a first call without `steps`: the first list is the plan of the whole task;
/// * a call that runs a skill: it names no tool to write into the step;
/// * a call for a step that is listed, whatever its status: a pending one
///   runs, a done or failed one is refused.
fn list_called_step(reply: &mut NotebookReply, state: &NotebookState) {
    let Some(call) = &reply.call else { return };
    let listed = state.steps.iter().any(|s| s.spec.id == call.step);
    let finished = reply.tick.as_ref().map(|t| t.step);
    let leaves_open = state.current_step().is_some_and(|c| Some(c.id) != finished);
    if leaves_open || reply.steps.is_some() || state.steps.is_empty() || listed || call.tool.is_empty() {
        return;
    }
    let new = StepSpec {
        id: call.step,
        purpose: call.returns.clone(),
        tool: call.tool.clone(),
        done_when: call.done_when.clone(),
        echoed_status: None,
        echoed_note: None,
    };
    let pending = state.steps.iter().filter(|s| s.status == StepStatus::Pending && Some(s.spec.id) != finished);
    tracing::info!(step = call.step, "a notebook reply calls a step that is not listed; the step is listed from the call (issue 1165)");
    reply.steps = Some(std::iter::once(new).chain(pending.map(|s| s.spec.clone())).collect());
}

/// A tick in a reply that ends the task (an `answer` or `infeasible`),
/// before the notebook lists any step, is dropped (issue 1105). A model that
/// can answer at once, from what its prompt already holds, ticks "step 1"
/// and answers in one reply, with or without listing that step in the same
/// reply (four DGX tasks failed that way). [`validate`](super::validate)
/// checks a tick against the notebook as it stood *before* the reply, so it
/// would refuse that tick as "not listed". The tick is dropped instead,
/// because nothing reads it: no step is listed, so no call's result is
/// waiting on a tick (it carries no data class, and its findings are what
/// the prompt already holds), and the answer of a turn with no step listed
/// is never set aside for a rewrite (that turn thinks). Applied before
/// [`validate`](super::validate), like [`keep_called_step`], so what is
/// checked is what is written.
///
/// Two ticks are left alone on purpose:
///
/// * a tick beside a `call`: the task goes on, and the step would stand in
///   the notebook as done with no call behind it;
/// * any tick once the notebook lists a step, even on a step the same reply
///   lists. A later turn's answer does not always end the task: on a backend
///   that does not think it is set aside and written again from the
///   notebook (`thinking::rewrite_answer`), and a reviewer may send it
///   back. The findings of a dropped tick would then be missing from the
///   answer the user gets, and the called step's result may no longer be
///   shown either (a reply's `steps` replace every pending step). The
///   notebook judges that tick, and the re-ask names the step to tick
///   instead.
pub(super) fn drop_unlisted_closing_tick(reply: &mut NotebookReply, state: &NotebookState) {
    let Some(tick) = &reply.tick else { return };
    if reply.call.is_some() || !state.steps.is_empty() {
        return;
    }
    // The step number only: the tick's words are the model's, and model
    // text does not go to the daemon log.
    tracing::info!(step = tick.step, "a notebook reply that ends the task ticks a step the notebook does not list; the tick is dropped (issue 1105)");
    reply.tick = None;
}
