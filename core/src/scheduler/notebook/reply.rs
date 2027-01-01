//! One notebook turn's reply (#922): parse it, check it against the
//! notebook, and turn it into the `Plan` the review chain sees.
//!
//! A reply is one JSON object with up to five keys:
//!
//! * `tick` — the current step (or a failed one, found another way) is
//!   done: a 1–2 line note, the facts found (each naming its source), and
//!   the new progress summary; with a `call` for the same step it is
//!   progress and the step stays open. A tick of a step that is already done
//!   is kept as a *late* one: it adds to that step, which stays done
//!   (issue 1162);
//! * `steps` — a step list: required with the first `call`, a replan after
//!   (a first reply that ends the task needs none);
//! * exactly one of `call` (the next tool call), `answer` (the final answer,
//!   written from the findings) or `infeasible` (why the task cannot be
//!   done).
//!
//! A reply that breaks a rule is refused by [`validate`] with a reason, and
//! the loop treats that exactly like a reply that is not JSON: one re-ask
//! (#945), then the task fails in words. Two slips are mended instead of
//! refused, before the check: a replan that leaves out the step it calls
//! ([`keep_called_step`]) and a tick in a reply that ends the task before
//! any step is listed ([`drop_unlisted_closing_tick`]).
//!
//! Every `call` becomes a one-step [`Plan`] ([`call_plan`]) and goes through
//! the same review and dispatch as a classic plan. An `answer` becomes a
//! terminal plan ([`answer_plan`]) whose data ceiling covers every step's
//! data the task touched, whatever the model declares ([`answer_ceiling`],
//! C1).

use serde::{Deserialize, Serialize};

use super::state::{FindingSpec, NotebookState, StepSpec, StepStatus, TickPayload};
use crate::cassandra::types::{
    DataClass, InvokeDirective, L3SkillCandidate, Plan, PlannedStep, PythonSkillCandidate, RefusedReason, DECISION_TERMINAL,
};
use crate::scheduler::plan_parser::parse_json_lenient;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct NotebookReply {
    #[serde(default)]
    pub tick: Option<TickSpec>,
    #[serde(default)]
    pub steps: Option<Vec<StepSpec>>,
    #[serde(default)]
    pub call: Option<CallSpec>,
    #[serde(default)]
    pub answer: Option<AnswerSpec>,
    #[serde(default)]
    pub infeasible: Option<InfeasibleSpec>,
}

/// The model's half of a tick. The loop adds the classification.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TickSpec {
    pub step: u32,
    pub note: String,
    #[serde(default)]
    pub findings: Vec<FindingSpec>,
    pub summary: String,
}

/// The tool call for step `step`, in the fields a [`PlannedStep`] carries —
/// or, with `invoke_skill`, a pinned skill run in its place (then `tool`,
/// `method` and `parameters` stay empty: [`validate`] checks it is one or
/// the other).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct CallSpec {
    pub step: u32,
    #[serde(default)]
    pub tool: String,
    #[serde(default)]
    pub method: String,
    #[serde(default)]
    pub parameters: serde_json::Value,
    pub returns: String,
    pub done_when: String,
    pub classification: DataClass,
    /// An agent-raised classification floor (#996): the task touches data
    /// above `classification_floor`. `execute`'s `apply_floor_raise` raises
    /// the task's floor before this call is reviewed, for this and every
    /// later turn (a repeated call, never dispatched, still raises it: see
    /// `run`); a request at or below the floor changes nothing.
    #[serde(default)]
    pub floor_request: Option<DataClass>,
    /// Run an operator-pinned L3 skill (#996) instead of one tool call:
    /// `execute` expands it into the skill's steps before review (refusing
    /// an unknown, unpinned or mis-argued one, which the next turn sees in
    /// `blocks`), and a task that ran one never crystallises a new skill.
    #[serde(default)]
    pub invoke_skill: Option<InvokeDirective>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct AnswerSpec {
    pub body: String,
    #[serde(default)]
    pub data_ceiling: Option<DataClass>,
    /// A constitutional refusal, as on a classic plan: the answer then
    /// explains it, and the task ends `Refused`.
    #[serde(default)]
    pub refused: Option<RefusedReason>,
    /// A scrapbook to show after `body` as a table rendered by code (#922,
    /// K10): the model never retypes the rows.
    #[serde(default)]
    pub table: Option<TableSpec>,
    /// An agent-raised L1 insight (#996): one generalizable lesson for later
    /// tasks. Kept only when the task ends `Completed` (`execute` reads
    /// `Plan::completion_insight`, which excludes a refusal); the runner
    /// promotes it, and that write validates and screens it.
    #[serde(default)]
    pub l1_insight: Option<String>,
    /// An agent-raised L3 skill (#996): the task's calls abstracted into a
    /// reusable template, stored untrusted for the operator to review. Kept
    /// only by `execute`'s grounding gate (`ExecState::may_crystallise`:
    /// completed, ≥ 1 call dispatched, no invoked skill ran, not the forced
    /// answer); the runner validates and dedups it on write. A mis-shaped
    /// one is dropped with a WARN rather than failing the reply: it must not
    /// cost the answer it rides on.
    #[serde(default, deserialize_with = "skill_or_drop")]
    pub l3_skill: Option<L3SkillCandidate>,
    /// An agent-raised Python skill (#996): the code of a `python-exec` call
    /// kept verbatim, stored untrusted for the operator to read and approve.
    /// The same grounding gate and the same lenient parse as `l3_skill`, and
    /// kept only when a `python-exec` call of the task ran exactly this code
    /// and exited 0 (`execute::ran_by_python_exec`, #1004).
    #[serde(default, deserialize_with = "skill_or_drop")]
    pub python_skill: Option<PythonSkillCandidate>,
}

/// Parse an optional skill, or drop a mis-shaped one with a WARN: a skill is
/// optional and operator-reviewed, while the answer it rides on is the
/// task's result (and on the forced turn there is no re-ask left).
fn skill_or_drop<'de, D, T>(d: D) -> Result<Option<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: serde::de::DeserializeOwned,
{
    let v = serde_json::Value::deserialize(d)?;
    Ok(serde_json::from_value(v).unwrap_or_else(|e| {
        // The bare type name (`L3SkillCandidate`, `PythonSkillCandidate`) names the key: one type per field.
        let ty = std::any::type_name::<T>().rsplit("::").next().unwrap_or_default();
        tracing::warn!("notebook answer's {ty} is mis-shaped, dropped: {e}");
        None
    }))
}

/// `answer.table`: one scrapbook ref or a list of them (one per sift of the
/// same criterion; their rows are joined), the columns (default: the sift's
/// fields, then `source`), an optional order, and an optional `limit` on
/// the rows shown (the first, after the order and the merge; 0 is no
/// limit).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct TableSpec {
    pub scrapbook: Refs,
    #[serde(default)]
    pub columns: Option<Vec<String>>,
    #[serde(default)]
    pub order_by: Option<super::sift::table::OrderBy>,
    #[serde(default)]
    pub limit: Option<usize>,
}

/// One ref or a list: models write both.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub(crate) enum Refs {
    One(String),
    Many(Vec<String>),
}

impl Refs {
    pub(crate) fn refs(&self) -> &[String] {
        match self {
            Refs::One(r) => std::slice::from_ref(r),
            Refs::Many(rs) => rs,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct InfeasibleSpec {
    pub reason: String,
}

impl NotebookReply {
    /// The `tick` entry this reply writes, with the classification the loop
    /// knows. `state` is the notebook before the reply: a tick for a step
    /// done there is `late` (issue 1162). A tick for the step the reply also
    /// calls is progress (`partial`): the step stays open for that call
    /// (never both: [`validate`] refuses a call for a done step).
    pub(crate) fn tick_payload(&self, state: &NotebookState, classification: DataClass) -> Option<TickPayload> {
        let t = self.tick.as_ref()?;
        Some(TickPayload {
            step: t.step,
            note: t.note.clone(),
            findings: t.findings.clone(),
            summary: t.summary.clone(),
            classification,
            partial: self.call.as_ref().is_some_and(|c| c.step == t.step),
            late: state.is_done(t.step),
        })
    }
}

/// The fields of a [`CallSpec`]: the ones a model writes at a reply's top
/// level when it leaves out the `call` wrapper (#980).
const CALL_FIELDS: [&str; 9] = [
    "step", "tool", "method", "parameters", "returns", "done_when", "classification", "floor_request", "invoke_skill",
];

/// Parse a raw reply, tolerating a fence or a preamble like a classic plan.
///
/// A reply with no `call` key that names a `tool` and a `method` at its top
/// level is a call written without its wrapper (DGX tasks 350 and 371,
/// #980): the model mirrors the shapes it is shown, so its call fields are
/// read as `call` and the other keys (`steps`, `tick`) stay. Any other
/// refusal over a stray field only a call has (not `tool` or `done_when`,
/// which a step has too) names the fix, which the re-ask passes on to the
/// model.
pub(crate) fn parse_reply(raw: &str) -> Result<NotebookReply, String> {
    let refused = |e: &dyn std::fmt::Display, hint: bool| {
        let hint = if hint {
            " (a tool call or `invoke_skill` goes inside `call`: {\"call\": {\"step\": …, \"tool\": …}})"
        } else {
            ""
        };
        format!("not a notebook reply: {e}{hint}")
    };
    let strict = match parse_json_lenient::<NotebookReply>(raw) {
        Ok(reply) => return Ok(reply),
        Err(e) => e,
    };
    let Ok(serde_json::Value::Object(mut top)) = parse_json_lenient::<serde_json::Value>(raw) else {
        return Err(refused(&strict, false));
    };
    // `tool` and `done_when` are step fields too: a step left out of its list is not told to use `call`.
    let stray = CALL_FIELDS.iter().any(|f| !matches!(*f, "tool" | "done_when") && top.contains_key(*f));
    if top.contains_key("call") || !top.contains_key("tool") || !top.contains_key("method") {
        return Err(refused(&strict, stray));
    }
    let call: serde_json::Map<_, _> = CALL_FIELDS.iter().filter_map(|f| top.remove_entry(*f)).collect();
    top.insert("call".into(), call.into());
    let reply: NotebookReply = serde_json::from_value(top.into()).map_err(|e| refused(&e, false))?;
    // The audit row keeps the plan, not the raw reply: this line is the only record that the lift fired.
    tracing::info!("notebook reply wrote its call without the `call` wrapper; read as `call` (#980)");
    Ok(reply)
}

/// What [`validate`] adds to "the first reply must list the `steps`" when
/// that reply also ticks: no step was listed yet, so no tick can stand.
const FIRST_REPLY_TICK: &str = ", and it must leave out the `tick`: a `tick` names only a step an earlier reply listed";

/// Check `reply` against the notebook it answers. `Ok` means every entry it
/// becomes will fold, and its call (if any) names a step that is pending.
pub(crate) fn validate(reply: &NotebookReply, state: &NotebookState) -> Result<(), String> {
    let ends = [reply.call.is_some(), reply.answer.is_some(), reply.infeasible.is_some()];
    if ends.iter().filter(|e| **e).count() != 1 {
        return Err("a reply must hold exactly one of `call`, `answer` or `infeasible`".into());
    }
    // Only a call needs a step list (issue 1105): a first reply that ends
    // the task, with an `answer` or `infeasible`, has no step to run, and
    // refusing it for its missing list failed tasks whose reply was right.
    if state.steps.is_empty() && reply.steps.is_none() && reply.call.is_some() {
        // Name both faults of a reply that has two: there is one re-ask, and
        // a model told only of the `steps` adds them, keeps its tick, and is
        // refused again for the tick.
        let tick = if reply.tick.is_some() { FIRST_REPLY_TICK } else { "" };
        return Err(format!("the first reply must list the `steps`{tick}"));
    }
    // Apply the reply to a copy, in the order the loop writes it: tick, then
    // steps. The classification is the loop's, not the model's; any value
    // checks the same rules.
    let mut after = state.clone();
    if let Some(tick) = &reply.tick {
        check_tick(tick.step, reply.call.as_ref().is_some_and(|c| c.step == tick.step), state)?;
        if let Some(payload) = reply.tick_payload(state, DataClass::Public) {
            after.apply_tick(payload)?;
        }
    }
    if let Some(steps) = &reply.steps {
        after.apply_steps(steps.clone())?;
    }
    if let Some(call) = &reply.call {
        let pending = after.steps.iter().any(|s| s.spec.id == call.step && s.status == StepStatus::Pending);
        if !pending {
            return Err(not_pending(call.step, &after));
        }
        // `returns` becomes the call plan's `decision`, and that prefix is
        // what marks a sift's own reads: the repeat guard and the turn
        // record skip such a plan.
        if call.returns.trim_start().starts_with(super::sift::SIFT_READS_DECISION.trim_end()) {
            return Err(format!("`call.returns` may not begin `{}`", super::sift::SIFT_READS_DECISION.trim_end()));
        }
        // One or the other: a skill's steps come from the skill, and a
        // tool beside one would be dropped unseen (`validate_invoke`).
        let names_tool = !call.tool.is_empty() || !call.method.is_empty() || !call.parameters.is_null();
        match (&call.invoke_skill, names_tool) {
            (Some(_), true) => {
                return Err("`invoke_skill` goes in place of `tool`, `method` and `parameters`: the skill supplies them".into())
            }
            // `parameters` defaults only so an invoke may leave it out: a
            // tool call without one would reach its worker as `null`.
            (None, _) if call.tool.is_empty() || call.method.is_empty() || call.parameters.is_null() => {
                return Err("a `call` names its `tool`, `method` and `parameters` (or an `invoke_skill`)".into())
            }
            _ => {}
        }
        // A sift builds its own reads plan from the call (`sift::run`), so a
        // request on it would be dropped unseen.
        if call.tool == super::sift::SIFT_TOOL && call.floor_request.is_some() {
            return Err("`floor_request` goes on a tool call, not on a `sift`".into());
        }
    }
    Ok(())
}

/// Why `step` cannot be called, and how to replan it. DGX task 337 called a
/// done search again; told only "is not a pending step", the re-ask sent the
/// same reply and the task failed (#964). A done step is never reopened:
/// a later `{"step": n}` would then name two results. Pure.
fn not_pending(step: u32, after: &NotebookState) -> String {
    let next = after.steps.iter().map(|s| s.spec.id).max().unwrap_or(0) + 1;
    let how = match after.steps.iter().find(|s| s.spec.id == step).map(|s| &s.status) {
        Some(StepStatus::Done) => format!(
            "it is done, and a done step is never run again: use its result (a `sift` can go `over` it), or \
to make the call again with other parameters, list it in `steps` under a new id (e.g. {next}) and call that id"
        ),
        Some(StepStatus::Failed) => "it failed. To retry it, list it in `steps` again".into(),
        _ => "it is not listed. List it in `steps` first".into(),
    };
    format!("`call.step` {step} is not a pending step: {how}")
}

/// Whether a tick for `step` can stand, or why not and what to send instead.
/// `progress`: the same reply calls that step.
///
/// It can on the current step; on a **failed** one that it closes (the model
/// found what it was for another way); and on a **done** one, where it is a
/// late tick (issue 1162): refusing those cost 37 replies and 21 minutes in
/// six mail campaigns, and the re-asked reply mostly came back without any
/// tick, so what the first one had found was lost.
///
/// The reason is the re-ask's only explanation, so it must name the step's
/// state: told "not the current step 4 (nor a failed one)" about a step that
/// had failed (DGX task 447), the model sent the same reply back.
fn check_tick(step: u32, progress: bool, state: &NotebookState) -> Result<(), String> {
    let status = state.steps.iter().find(|s| s.spec.id == step).map(|s| &s.status);
    let current = state.current_step();
    let why = match status {
        Some(StepStatus::Done) => return Ok(()),
        Some(StepStatus::Failed) if !progress => return Ok(()),
        Some(StepStatus::Pending) if current.is_some_and(|c| c.id == step) => return Ok(()),
        Some(StepStatus::Failed) => "it failed, and a failed step takes only a full tick that closes it, with no \
call on it. To retry it, leave out the `tick`: list it in `steps` again and call it",
        Some(StepStatus::Pending) => "it is pending but not the current step: tick the current step instead, or \
leave out the `tick`",
        // The tick is checked before the same reply's `steps` are added.
        None => "it is not listed: a `tick` names only a step an earlier reply listed, so leave out the `tick`",
    };
    let at = match current {
        Some(cur) => format!("the current step is {}", cur.id),
        None => {
            let other_failed = status != Some(&StepStatus::Failed)
                && state.steps.iter().any(|s| s.status == StepStatus::Failed);
            let retry = if other_failed { " (to retry a failed step, list it in `steps` again and call it)" } else { "" };
            format!("there is no current step to tick{retry}")
        }
    };
    Err(format!("`tick.step` {step}: {why}; {at}"))
}

/// [`require_answer`]'s reason; `ask` matches it to word the failure (#1019).
pub(crate) const MUST_ANSWER: &str = "this turn must end the task: reply with `answer` (or `infeasible`), not `call`";

/// On the forced-answer turn a `call` is not a usable reply: the turn
/// budget is spent. Refusing it here sends it through the same re-ask as any
/// unusable reply, with the reason, instead of failing the task outright (DGX
/// task 273 called again on that turn, with 17 turns of findings in hand).
pub(crate) fn require_answer(reply: &NotebookReply) -> Result<(), String> {
    match reply.call {
        Some(_) => Err(MUST_ANSWER.into()),
        None => Ok(()),
    }
}

/// What a notebook call's plan says in `rationale`, before its step id. The
/// plan digest leaves `rationale` out (`plan_digest`), so this changes no
/// approval; the reviewer reads it as what it is.
pub(crate) const NOTEBOOK_STEP_RATIONALE: &str = "notebook step ";

/// The notebook step a call's plan was made for (`call_plan`'s stamp), so a
/// `sift` over `{"step": n}` can find that step's result. `None` for any
/// other plan.
pub(crate) fn notebook_step_of(plan: &Plan) -> Option<u32> {
    plan.rationale.strip_prefix(NOTEBOOK_STEP_RATIONALE)?.parse().ok()
}

/// The one-step plan for `call`, reviewed and dispatched like any plan. Its
/// `data_ceiling` is the call's classification, raised to the task's
/// `floor` (and to a `floor_request`, which `execute` applies before review):
/// left unset, it would resolve to the floor alone, and a call that touches
/// more than the floor would then be refused as touching more than its own
/// plan declared; below a requested floor, I1 would refuse the very plan
/// that raised it. A call that invokes a skill has no step of its own:
/// `execute` installs the skill's.
pub(crate) fn call_plan(reply: &NotebookReply, call: &CallSpec, floor: DataClass) -> Plan {
    let floor = call.floor_request.map_or(floor, |r| r.max(floor));
    let step = PlannedStep {
        tool: call.tool.clone(),
        method: call.method.clone(),
        parameters: call.parameters.clone(),
        returns: call.returns.clone(),
        done_when: call.done_when.clone(),
        classification: call.classification,
    };
    Plan {
        context: reply.tick.as_ref().map(|t| t.summary.clone()).unwrap_or_default(),
        decision: call.returns.clone(),
        rationale: format!("{NOTEBOOK_STEP_RATIONALE}{}", call.step),
        steps: if call.invoke_skill.is_some() { vec![] } else { vec![step] },
        result: None,
        data_ceiling: Some(call.classification.max(floor)),
        refused: None,
        floor_request: call.floor_request,
        l1_insight: None,
        l3_skill: None,
        invoke_skill: call.invoke_skill.clone(),
        python_skill: None,
    }
}

/// The terminal plan carrying the final answer (and a refusal, if any).
pub(crate) fn answer_plan(body: &str, ceiling: DataClass, refused: Option<RefusedReason>) -> Plan {
    Plan {
        context: String::new(),
        decision: DECISION_TERMINAL.into(),
        rationale: String::new(),
        steps: vec![],
        result: Some(serde_json::json!({"kind": "text", "body": body})),
        data_ceiling: Some(ceiling),
        refused,
        floor_request: None,
        l1_insight: None,
        l3_skill: None,
        invoke_skill: None,
        python_skill: None,
    }
}

/// The answer's data ceiling: the highest of the task's floor, every step's
/// data it touched, and what the model declared (C1). An answer that leaves
/// a sensitive finding out still carries its class.
pub(crate) fn answer_ceiling(floor: DataClass, touched: &[DataClass], declared: Option<DataClass>) -> DataClass {
    touched.iter().copied().chain(declared).fold(floor, DataClass::max)
}

mod mend;
pub(crate) use mend::{drop_unlisted_closing_tick, keep_called_step};

#[cfg(test)]
mod tests;
