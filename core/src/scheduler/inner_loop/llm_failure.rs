//! What the loop does when a planning call to the model fails (issue #774).
//!
//! Before this, any error out of the formulator ended the task with
//! `llm: <router error>`. On the DGX that threw away whole tasks: a mail
//! question gathered 13 tool results correctly, then the forced-synthesis
//! call — the one meant to *write the answer* — ran past
//! `KASTELLAN_LLM_TIMEOUT_MS`, and the user got a raw transport error after
//! nine minutes and nothing else.
//!
//! The notebook's `super::super::notebook::ask` is the thin async shell the
//! loop calls (it talks to the model and writes audit rows); every
//! *decision* it makes is a pure function here, testable without a model or
//! a database:
//!
//! 1. **A timed-out planning call after tools have gathered results jumps
//!    straight to the forced-answer turn** ([`should_force_synthesis`])
//!    instead of failing: the work is in hand, so ask for an answer from it.
//!    A reply cut off at `max_tokens` (#941) gets the same recovery, and
//!    with nothing gathered fails in its own words ([`token_cap_failure_detail`]).
//!    A thinking turn cut off having said nothing is first asked again once
//!    with thinking suppressed (#1047, decided in `ask` on
//!    [`CallFacts::thinking`]), and so is a thinking turn cut off at the
//!    operator's think limit while the task has time left (issue 1172,
//!    `ceiling::cut_at_think_limit`); only if that fails too does this apply.
//! 2. **A timeout that still ends the task says so in words**
//!    ([`timeout_failure_detail`]): the model ran out of time, what had been
//!    gathered, and what to try. The raw router error stays on the end, both
//!    for the operator and so the existing `detail like '%timed out%'` query
//!    keeps finding these rows.
//!
//! An **empty completion** (#923: no content, and not cut off at `length`)
//! is asked again once; a decode failure that still ends the task says so in
//! words ([`decode_failure_detail`]). A reply with a **refusal or a tool
//! call in the text's place** (issue 1076) is not asked again and has its
//! own words ([`no_text_failure_detail`]). A **reply that cannot be used** (#945)
//! is shown back to the model once with the reason, thinking suppressed. A
//! call the **backend answered 5xx because it could not read what the model
//! wrote** (issue 1113, [`backend_could_not_read_reply`]) is asked again
//! once, thinking suppressed. At
//! most one retry of any kind per turn: a retry's own failure is never
//! retried. Every other model error (any other HTTP status, a refused
//! connection, a missing prompt) is `llm: <error>`: the loop does not retry
//! it. Every failed call writes one `plan.formulate_failed` row
//! ([`record_failed_formulation`]).

use std::collections::BTreeMap;

use super::{PlanRecord, StepOutcome};

/// Should a failed planning call be answered by spending the
/// forced-synthesis turn now, rather than failing the task?
///
/// Only for a **request timeout** (the model was reached and was slow —
/// the case a shorter "just answer" request can beat), only once there is
/// something to synthesize from (`gathered`: at least one successful tool
/// observation), and only if the synthesis turn has not been spent — a
/// timeout on the forced-answer turn itself fails the task. Pure.
pub(crate) fn should_force_synthesis(timed_out: bool, gathered: bool, synth_attempted: bool) -> bool {
    timed_out && gathered && !synth_attempted
}

/// Longest method name the failure message repeats verbatim.
///
/// Method names are *model-emitted* (a plan step's `method`), so this
/// message is one of the few places planner text reaches the user outside
/// the synthesized answer. Anything that is not a plausible method name is
/// counted under [`OTHER_METHOD`] instead of being echoed.
const MAX_METHOD_CHARS: usize = 64;

/// The bucket for method names too long or too odd to repeat.
const OTHER_METHOD: &str = "other";

/// The tool calls a task made before it failed, for telling the user what
/// the timeout threw away.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct GatheredWork {
    /// Tool calls actually dispatched (steps after a failing one never are).
    pub calls: usize,
    /// How many of them returned a result.
    pub succeeded: usize,
    /// Dispatched calls per method, sorted by name for a stable message.
    pub by_method: BTreeMap<String, usize>,
}

impl GatheredWork {
    /// Count the dispatched calls in `plans`. Pure.
    ///
    /// A record's outcomes are index-aligned with its plan's steps and never
    /// outnumber them; a step with no outcome was never dispatched.
    pub(crate) fn from_plans(plans: &[PlanRecord]) -> Self {
        let mut work = GatheredWork::default();
        for record in plans {
            for (step, outcome) in record.plan.steps.iter().zip(record.outcomes()) {
                work.calls += 1;
                if matches!(outcome, StepOutcome::Ok(_)) {
                    work.succeeded += 1;
                }
                *work.by_method.entry(displayable_method(&step.method)).or_default() += 1;
            }
        }
        work
    }
}

/// `method` if it looks like a method name (`mail.get_message`), else
/// [`OTHER_METHOD`]. Pure.
fn displayable_method(method: &str) -> String {
    let plausible = !method.is_empty()
        && method.chars().count() <= MAX_METHOD_CHARS
        && method.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'));
    if plausible { method.to_string() } else { OTHER_METHOD.to_string() }
}

/// The task's failure detail when a planning call ran out of time and
/// nothing more can be done. Pure.
///
/// This text reaches the user (a Matrix or email reply), so it leads with
/// what happened in plain words; `router_error` goes last, in brackets,
/// for the operator.
pub(crate) fn timeout_failure_detail(work: &GatheredWork, router_error: &str) -> String {
    let what = if work.calls == 0 {
        "The language model ran out of time before it finished planning, so no tool was \
         called and no answer was produced."
            .to_string()
    } else {
        let methods = work
            .by_method
            .iter()
            .map(|(m, n)| format!("{m} ×{n}"))
            .collect::<Vec<_>>()
            .join(", ");
        format!(
            "The language model ran out of time before it could write an answer, so this task \
             produced none. It had already made {} tool call{} ({} succeeded): {methods}.",
            work.calls,
            if work.calls == 1 { "" } else { "s" },
            work.succeeded,
        )
    };
    format!(
        "{what} Asking for less at once (fewer items, a narrower question) usually fits; the \
         operator can also raise KASTELLAN_LLM_TIMEOUT_MS (a fast-lane task's time ceiling bounds \
         each call too). [llm: {router_error}]"
    )
}

/// The task's failure detail when the model's answer could not be read as a
/// plan (#923). Pure.
///
/// `empty`: the answer had no content — retried once if it was
/// [`AgentError::is_empty_completion`], not if it was cut off at `length`. Like
/// [`timeout_failure_detail`], plain words first and the decode error last,
/// in brackets, for the operator.
pub(crate) fn decode_failure_detail(empty: bool, decode_error: &str) -> String {
    let what = if empty {
        "The language model returned an empty answer, so this task produced none."
    } else {
        "The language model answered with something that is not a plan, so this task produced none."
    };
    format!("{what} You can ask again. [llm: {decode_error}]")
}

/// The task's failure detail when the reply held no text but a refusal or a
/// tool call in its place (issue 1076). Pure.
///
/// `key` is [`AgentError::sent_instead_of_text`]'s. Such a reply is not asked
/// again, and neither wording invites the user to: a refusal is the model's
/// answer to this request, and a tool call nobody asked for comes from the
/// backend's chat template, which the same request meets again. The refusal's
/// own words are in `decode_error`, last and in brackets.
pub(crate) fn no_text_failure_detail(key: &str, decode_error: &str) -> String {
    let what = if key == "refusal" {
        "The language model refused to answer, so this task produced none."
    } else {
        "The language model's backend sent a tool call where its answer should be, so this task \
         produced none. The operator should check the backend's chat template."
    };
    format!("{what} [llm: {decode_error}]")
}

/// The task's failure detail when the model's reply was cut off at
/// [`super::ceiling::PLANNER_MAX_TOKENS`] (#941) with nothing gathered to
/// answer from. Pure.
pub(crate) fn token_cap_failure_detail(decode_error: &str) -> String {
    format!(
        "The language model used its whole reply budget ({} tokens) without finishing, so this task \
         produced none. Asking for less at once (fewer items, a narrower question) usually fits. \
         [llm: {decode_error}]",
        super::ceiling::PLANNER_MAX_TOKENS,
    )
}

/// The task's failure detail when a synthesis turn that a **timeout**
/// forced (not the plan cap) still returned tool steps instead of an answer.
/// Pure.
///
/// Distinct from the cap's `plan_iteration_cap_exceeded` wording on
/// purpose: the cap was never reached, and operators count cap-exceeded
/// rows (#774 review).
pub(crate) fn forced_synthesis_no_answer_detail(work: &GatheredWork) -> String {
    format!(
        "A planning call ran out of time, so the task asked the language model to answer from \
         the {} tool result{} already gathered — and it asked for more tools instead of \
         answering. No answer was produced. Asking for less at once usually fits; the operator \
         can also raise KASTELLAN_LLM_TIMEOUT_MS (a fast-lane task's time ceiling bounds each \
         call too). [llm: forced synthesis after a timeout did not \
         produce a final answer]",
        work.succeeded,
        if work.succeeded == 1 { "" } else { "s" },
    )
}

/// The task's failure detail when a turn that had to answer (the notebook's
/// forced-answer or rewrite turn) still asked for a tool, on the re-ask too
/// (#1019). Pure. The reply was a valid plan, so never "not a plan":
///
/// - `exhausted` (the cap or the deadline forced the turn) keeps the cap row
///   wording operators count, the decode error last in brackets;
/// - a forced turn with no `exhausted` was forced by a timeout;
/// - otherwise (the rewrite turn) plain words. The notebook loop uses the
///   draft instead (#1023), so this wording reaches only the fallback's WARN
///   log, not the task's outcome, unless that changes.
///
/// shortcut: a turn forced by a `max_tokens` cut-off (#941) also reads as a
/// timeout here, as it did in the classic loop; split when that is seen live.
pub(crate) fn answer_turn_call_detail(
    exhausted: Option<super::ceiling::Exhausted>,
    forced: bool,
    work: &GatheredWork,
    max_plans: u32,
    decode_error: &str,
) -> String {
    match (exhausted, forced) {
        (Some(which), _) => format!("{} [llm: {decode_error}]", super::ceiling::exhausted_detail(which, max_plans, true)),
        (None, true) => forced_synthesis_no_answer_detail(work),
        (None, false) => format!(
            "The language model asked for more tools when it had to write its answer, so this task \
             produced none. You can ask again. [llm: {decode_error}]"
        ),
    }
}

/// Audit action for a formulator call that produced no plan.
pub(super) const ACTION_FORMULATE_FAILED: &str = "plan.formulate_failed";

/// Longest router-error text an `agent/plan.formulate_failed` row, or a
/// `sift.finished` row's `sorter_error`, carries. The error can embed a
/// backend's response body (already capped at 1 KiB by the router); the row
/// needs the kind of failure, not the body.
pub(crate) const FAILED_ROW_ERROR_CHARS: usize = 512;

/// Longest head of the model's own reply an `agent/plan.formulate_failed`
/// row carries (#945). Enough to tell a prose answer from a refusal or a
/// preamble. It is model output and can restate tool data (on a mail task,
/// the user's mail): accepted, with eyes open, as the agent's own data at the
/// agent user's boundary. The row lands in `audit_log` **and** its plaintext
/// JSONL mirror (`audit_mirror`, mode 0600) — the same OS-user protection as
/// the daemon log, no stronger. It goes to the row rather than a `warn!` so
/// "what did the model say?" is a query against the task, not a log grep.
const FAILED_ROW_RAW_HEAD_CHARS: usize = 512;

/// Chars of the model's reply an `agent/plan.formulate_failed` row keeps on
/// each side of a decode error's position (`raw_at_error`, #1024). The same
/// data caveat as [`FAILED_ROW_RAW_HEAD_CHARS`] applies.
const FAILED_ROW_RAW_WINDOW_CHARS: usize = 120;

/// The byte offset in `raw` of the position a JSON decode error names
/// (serde's `… at line L column C`), or `None` when the error names none or
/// a line `raw` does not have. Pure.
///
/// The position counts from the reply's first `{`, because
/// [`parse_json_lenient`](crate::scheduler::plan_parser::parse_json_lenient)
/// decodes from there (a reply with no `{` is decoded whole). serde counts
/// the column in bytes, so the offset is moved back to a character boundary;
/// a column past the end clamps to it. Column 0 of a later line means the
/// byte serde last read was the line break itself (a raw newline inside a
/// string), so the offset is that `\n`: the end of the line the slip is on.
fn error_offset(error: &str, raw: &str) -> Option<usize> {
    let (_, pos) = error.rsplit_once(" at line ")?;
    let (line, rest) = pos.split_once(" column ")?;
    // serde lines are 1-based; line 0 means "no position" (its Display omits it).
    let line_index = line.parse::<usize>().ok()?.checked_sub(1)?;
    let column: usize = rest.split(|c: char| !c.is_ascii_digit()).next()?.parse().ok()?;
    let base = raw.find('{').unwrap_or(0);
    let line_start = match line_index {
        0 => 0,
        n => raw[base..].match_indices('\n').nth(n - 1)?.0 + 1,
    };
    let back = usize::from(column == 0 && line_index > 0);
    let mut at = (base + line_start + column - back).min(raw.len());
    while !raw.is_char_boundary(at) {
        at -= 1;
    }
    Some(at)
}

/// The stretch of `raw` around the position a JSON decode error names
/// ([`error_offset`]), or `None` when it names none. Pure.
///
/// `raw_head` shows only the start of the reply. DGX task 429's syntax error
/// sat at line 25 of an 1852-char reply, past it, so the row could not show
/// what the model wrote there (#1024).
fn raw_at_error(error: &str, raw: &str) -> Option<String> {
    let at = error_offset(error, raw)?;
    let start = raw[..at].char_indices().rev().nth(FAILED_ROW_RAW_WINDOW_CHARS - 1).map_or(0, |(i, _)| i);
    let end = raw[at..].char_indices().nth(FAILED_ROW_RAW_WINDOW_CHARS).map_or(raw.len(), |(i, _)| at + i);
    Some(raw[start..end].to_string())
}

/// Chars of the erroring line the re-ask quotes before the decode error's
/// position ([`line_at_error`]).
const REASK_LINE_BEFORE: usize = 160;
/// Chars of the erroring line the re-ask quotes after the position.
const REASK_LINE_AFTER: usize = 40;

/// The line of `raw` a JSON decode error points into, trimmed, for the
/// re-ask to quote (#1024), or `None` when the error names no position or
/// the line is blank. At most [`REASK_LINE_BEFORE`] chars before the
/// position and [`REASK_LINE_AFTER`] after it are kept; each side's cut is
/// marked `…`. Pure.
///
/// The re-ask used to pass only serde's "expected `:` at line 20 column
/// 132": a model cannot count to a column, and in DGX tasks 429 and 457 the
/// re-ask came back the same length, still unusable. Shown the line (457's:
/// a sift read's `parameters` ending `"attachments.*"}}`, a key with no
/// value), it can see the slip.
pub(crate) fn line_at_error(error: &str, raw: &str) -> Option<String> {
    let at = error_offset(error, raw)?;
    let line_start = raw[..at].rfind('\n').map_or(0, |i| i + 1);
    let line_end = raw[at..].find('\n').map_or(raw.len(), |i| at + i);
    let before = &raw[line_start..at];
    let after = &raw[at..line_end];
    let start = before.char_indices().rev().nth(REASK_LINE_BEFORE - 1).map_or(0, |(i, _)| i);
    let end = after.char_indices().nth(REASK_LINE_AFTER).map_or(after.len(), |(i, _)| i);
    let text = format!("{}{}", &before[start..], &after[..end]);
    let text = text.trim();
    if text.is_empty() {
        return None;
    }
    let cut = |yes: bool| if yes { "…" } else { "" };
    Some(format!("{}{text}{}", cut(start > 0), cut(end < after.len())))
}

/// What a failed call itself cost and asked for (#1047), written on every
/// `plan.formulate_failed` row. A timed-out call gets no body back, so no
/// `llm_usage`: these are all its row can say about it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct CallFacts {
    /// Wall-clock time of the whole turn call, recall and prompt assembly
    /// included (a completion's `latency_ms` times the model alone).
    pub elapsed_ms: u64,
    /// Whether the call let the model think (its policy against the
    /// router's configured default).
    pub thinking: bool,
    /// The think limit the call ran under (issue 1172), in milliseconds;
    /// `None` when it did not think or the operator set none.
    pub think_limit_ms: Option<u64>,
}

impl CallFacts {
    /// [`Self::elapsed_ms`] as a duration.
    pub(crate) fn elapsed(&self) -> std::time::Duration {
        std::time::Duration::from_millis(self.elapsed_ms)
    }

    /// [`Self::think_limit_ms`] as a duration.
    pub(crate) fn think_limit(&self) -> Option<std::time::Duration> {
        self.think_limit_ms.map(std::time::Duration::from_millis)
    }
}

/// Which call of its turn a failed call was. A turn makes at most two, so a
/// retry's own failure is never retried.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Attempt {
    /// The turn's first call.
    First,
    /// The plain retry of an empty answer (#923): the same request again,
    /// thinking as it was.
    Retry,
    /// A re-ask with thinking suppressed: an unusable reply shown back
    /// (#945), a missing table shown back (#960/#973), a thinking runaway
    /// asked again (#1047), or a call asked again because the backend could
    /// not read the model's reply (issue 1113).
    SuppressedRetry,
}

/// Payload for one `agent/plan.formulate_failed` row. Pure.
///
/// A timed-out call writes no `plan.formulate` row (there is no plan), so
/// without this the minutes it cost are visible only in the daemon log —
/// and #774's point is that "why was this task slow?" is a query.
/// `plan_count` is the count *before* the call (a failed call adds no
/// plan). `attempt` writes two keys: `retry`, true for the turn's second
/// call of either kind (#939: a failed plain retry used to be its first
/// call's twin), and `thinking_suppressed_retry`, true only for
/// [`Attempt::SuppressedRetry`]. `call` adds `elapsed_ms` and `thinking`
/// ([`CallFacts`]) to every row, and `think_limit_ms` to the row of a call
/// that thought under the operator's limit (issue 1172; absent otherwise).
///
/// `completion` is the cost of the answer that failed to decode, when one
/// came back ([`AgentError::completion`](crate::scheduler::agent::AgentError::completion)).
/// It is written under the `plan.formulate` row's own keys (`llm_usage`,
/// `latency_ms`), so one query reads the cost of every planning call that got
/// a completion back. Unlike that row, the keys are absent (not null) when
/// none did: a router failure, timeouts included, records no latency, and
/// `elapsed_ms` is the time its row has.
/// With it go `raw_head`, the first [`FAILED_ROW_RAW_HEAD_CHARS`] chars of
/// what the model said, and `raw_chars`, the reply's whole length (#945).
/// When the error names a position, `raw_at_error` holds the text around it
/// ([`raw_at_error`], #1024); the position is read from the whole error,
/// before `error` is cut to [`FAILED_ROW_ERROR_CHARS`].
#[allow(clippy::too_many_arguments)] // one flat row: each argument is one key
pub(super) fn formulate_failed_payload(
    task_id: i64,
    plan_count: u32,
    synth_turn: bool,
    attempt: Attempt,
    request_timeout: bool,
    call: CallFacts,
    error: &str,
    completion: Option<(&kastellan_llm_router::CompletionStats, u64, &str)>,
) -> serde_json::Value {
    let mut v = serde_json::json!({
        "task_id": task_id,
        "plan_count": plan_count,
        "synth_turn": synth_turn,
        "retry": attempt != Attempt::First,
        "thinking_suppressed_retry": attempt == Attempt::SuppressedRetry,
        "request_timeout": request_timeout,
        "elapsed_ms": call.elapsed_ms,
        "thinking": call.thinking,
        "error": error.chars().take(FAILED_ROW_ERROR_CHARS).collect::<String>(),
    });
    if let Some(limit_ms) = call.think_limit_ms {
        v["think_limit_ms"] = serde_json::json!(limit_ms);
    }
    if let Some((usage, latency_ms, raw)) = completion {
        v["llm_usage"] = serde_json::to_value(usage)
            .expect("CompletionStats serialisation cannot fail (integers, a string, no maps)");
        v["latency_ms"] = serde_json::json!(latency_ms);
        v["raw_head"] = serde_json::json!(raw.chars().take(FAILED_ROW_RAW_HEAD_CHARS).collect::<String>());
        v["raw_chars"] = serde_json::json!(raw.chars().count());
        // An empty reply has no text around the position: no key, not `""`.
        if let Some(window) = raw_at_error(error, raw).filter(|w| !w.is_empty()) {
            v["raw_at_error"] = serde_json::json!(window);
        }
    }
    v
}

/// The `agent/plan.formulate_failed` row for `error`: what
/// [`formulate_failed_payload`] makes of the error's own facts. Pure, so the
/// row's wiring is tested without Postgres (#926).
pub(super) fn failed_row(
    task_id: i64,
    plan_count: u32,
    synth_turn: bool,
    attempt: Attempt,
    call: CallFacts,
    error: &crate::scheduler::agent::AgentError,
) -> serde_json::Value {
    formulate_failed_payload(
        task_id,
        plan_count,
        synth_turn,
        attempt,
        error.is_request_timeout(),
        call,
        &error.to_string(),
        error.completion(),
    )
}

/// Write the `agent/plan.formulate_failed` row for one failed formulator
/// call. **Best-effort**: a lost forensic row must not fail a task the
/// loop may still rescue — logged at ERROR instead, like the sink-block rows.
pub(crate) async fn record_failed_formulation(
    pool: &sqlx::PgPool,
    task_id: i64,
    plan_count: u32,
    synth_turn: bool,
    attempt: Attempt,
    call: CallFacts,
    error: &crate::scheduler::agent::AgentError,
) {
    let payload = failed_row(task_id, plan_count, synth_turn, attempt, call, error);
    if let Err(e) = kastellan_db::audit::insert(pool, "agent", ACTION_FORMULATE_FAILED, payload).await {
        tracing::error!(task_id, error = %e, "plan.formulate_failed audit insert failed");
    }
}

mod unread_reply;
pub(crate) use unread_reply::{backend_could_not_read_reply, unread_reply_failure_detail};

#[cfg(test)]
mod tests;
