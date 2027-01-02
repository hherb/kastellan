//! One notebook turn's model call, checked, with its recoveries ([`ask`]).

use kastellan_llm_router::{messages::is_blank, ThinkingPolicy};
use sqlx::PgPool;

use super::formulator::NotebookFormulator;
use super::reply::{mend, parse_reply, require_answer, validate, NotebookReply, MUST_ANSWER};
use super::sift;
use super::state::NotebookState;
use super::thinking::{self, TurnKind};
use crate::scheduler::agent::{for_log, AgentError, FormulationMeta};
use crate::scheduler::inner_loop::{ceiling, ceiling::Exhausted, llm_failure, llm_failure::{Attempt, CallFacts}, TaskContext};

/// What a notebook turn produced.
pub(super) enum Asked {
    Reply(Box<(NotebookReply, FormulationMeta)>),
    /// The call timed out, or was cut off at `max_tokens`, after gathering:
    /// spend the forced-answer turn next.
    ForceAnswer,
    Failed(String),
}

#[derive(Clone, Copy)]
pub(super) struct TurnGuard {
    pub gathered: bool,
    pub answer_attempted: bool,
    pub answer_turn: bool,
    /// The limit that forced this answer turn, if one did (else a timeout did).
    pub exhausted: Option<Exhausted>,
    pub kind: TurnKind,
}

/// Ask the model for one turn and check the reply, with its recoveries
/// (the decisions are `llm_failure`'s, but for #1047's): an empty answer is
/// asked again once, and so, with thinking suppressed, is a thinking turn
/// that said nothing because it thought until `max_tokens` (#1047) or that
/// was cut off at the operator's think limit (issue 1172) — if that
/// re-ask fails too, the turn is out of room as the first call was; a call
/// the backend answered 5xx because it could not read what the model wrote is
/// asked again once, with thinking suppressed (issue 1113), and any other 5xx
/// fails the task at once; a reply
/// that does not parse or breaks a rule is shown back once with the reason
/// (#945), but first the slips that `reply::mend` mends are mended; an
/// answer with no table after a sift that kept rows (#960), or whose table
/// names no scrapbook ref (#973), is shown back once and kept if that fails;
/// every failed call is counted and audited once.
pub(super) async fn ask(
    pool: &PgPool,
    nb: &dyn NotebookFormulator,
    ctx: &TaskContext,
    state: &NotebookState,
    msg: &super::formulator::UserMessage<'_>,
    guard: TurnGuard,
    failed_llm_calls: &mut u32,
) -> Asked {
    let wants_table = thinking::shows_back_a_missing_table(guard.kind, nb.thinks_by_default());
    let check = |sent: Result<(String, FormulationMeta), AgentError>| {
        let (raw, meta) = sent?;
        let answer_only = matches!(guard.kind, TurnKind::ForcedAnswer | TurnKind::WriteAnswer);
        let checked = parse_reply(&raw)
            .map(|mut r| {
                // The rewrite turn only writes: its findings were ticked on the
                // turn before, so a repeated tick or step list is dropped.
                if guard.kind == TurnKind::WriteAnswer {
                    r.tick = None;
                    r.steps = None;
                }
                mend(&mut r, state);
                r
            })
            // An answer turn's call is refused first, as that, even if it would
            // not validate either: the reply is still a plan (#1019 review).
            .and_then(|r| if answer_only { require_answer(&r).map(|()| r) } else { Ok(r) })
            .and_then(|r| validate(&r, state).map(|()| r));
        match checked {
            Ok(reply) => Ok((reply, meta, raw)),
            Err(detail) => Err(AgentError::Decode { detail, raw, usage: meta.usage, latency_ms: meta.latency_ms }),
        }
    };
    // Which turns think, and a routine turn how hard: `thinking::turn_thinking`.
    // The forced-answer turn never does (DGX task 269 lost 408 s and its
    // answer that way), nor does any re-ask below but the empty answer's.
    let thinking = thinking::turn_thinking(guard.kind, nb.routine_effort());
    // `call` is always the latest call's facts: each `record` below is of
    // the call just made.
    let (sent, mut call) = send(nb, ctx, msg, None, thinking).await;
    let mut first = check(sent);
    let mut retried = false;
    let mut reasked = false;
    let mut ran_away = false;
    let mut cut = false;
    // #960/#973/#981: a first reply that answers with no table after a sift
    // that kept rows, or whose table names no ref it can show, is shown back once.
    // It passed every check, so it is no failed call, and a re-ask that fails
    // keeps it: a missing table never fails a turn.
    if let (true, Ok((reply, _, raw))) = (wants_table, &first) {
        if let Err(reason) = sift::answer::table_left_out(reply, ctx) {
            tracing::info!(task_id = ctx.task_id, %reason, "notebook answer's table is missing or names nothing it can show; shown back once");
            let (sent, facts) = send(nb, ctx, msg, Some((raw, &reason)), ThinkingPolicy::Suppress).await;
            call = facts;
            match check(sent) {
                Ok(again) => {
                    // Info, not warn: #960's reason invites sending the same answer again.
                    if let Err(still) = sift::answer::table_left_out(&again.0, ctx) {
                        tracing::info!(task_id = ctx.task_id, reason = %still, "the re-asked answer's table is still missing or names nothing it can show; used as it is");
                    }
                    first = Ok(again);
                    retried = true;
                }
                Err(e) => {
                    record(pool, ctx, guard, failed_llm_calls, call, &e, Attempt::SuppressedRetry).await;
                    tracing::warn!(task_id = ctx.task_id, error = %for_log(&e.to_string()), "the table re-ask failed; the first answer is kept");
                }
            }
        }
    }
    let result = match first {
        Err(e) if e.is_empty_completion() => {
            record(pool, ctx, guard, failed_llm_calls, call, &e, Attempt::First).await;
            tracing::warn!(task_id = ctx.task_id, "notebook turn returned an empty completion; asking again once");
            retried = true;
            let (sent, facts) = send(nb, ctx, msg, None, thinking).await;
            call = facts;
            check(sent)
        }
        // #1047: the whole budget went to thinking. Without it the same turn
        // has room to reply; asked with thinking on again, it runs out again.
        Err(e) if e.is_blank_cut_off() && call.thinking => {
            record(pool, ctx, guard, failed_llm_calls, call, &e, Attempt::First).await;
            tracing::warn!(task_id = ctx.task_id, "notebook turn thought until max_tokens and said nothing; asking again once without thinking");
            retried = true;
            reasked = true;
            ran_away = true;
            let (sent, facts) = send(nb, ctx, msg, None, ThinkingPolicy::Suppress).await;
            call = facts;
            check(sent)
        }
        // Issue 1172: the turn thought until the operator's think limit. How
        // long a turn thinks is mostly chance (the same prompt took 37 s to
        // 485 s), and without thinking the same turn replies in seconds. Not
        // past the task's deadline: there the forced answer is next anyway.
        Err(e) if ceiling::cut_at_think_limit(e.is_request_timeout(), call.think_limit(), call.elapsed(), ctx.deadline, std::time::Instant::now()) => {
            record(pool, ctx, guard, failed_llm_calls, call, &e, Attempt::First).await;
            tracing::warn!(task_id = ctx.task_id, elapsed_ms = call.elapsed_ms, "notebook turn thought until its time limit; asking again once without thinking");
            retried = true;
            reasked = true;
            ran_away = true;
            cut = true;
            let (sent, facts) = send(nb, ctx, msg, None, ThinkingPolicy::Suppress).await;
            call = facts;
            check(sent)
        }
        // Issue 1113: the backend answered 5xx because it could not read what
        // the model wrote (a malformed native tool call), so no reply arrived
        // to show back. The model is not sampled greedily: the same request
        // can come back readable. Any other 5xx falls through and fails.
        Err(e) if llm_failure::backend_could_not_read_reply(&e) => {
            record(pool, ctx, guard, failed_llm_calls, call, &e, Attempt::First).await;
            tracing::warn!(task_id = ctx.task_id, "the backend could not read the model's reply (a 5xx); asking again once without thinking");
            retried = true;
            reasked = true;
            let (sent, facts) = send(nb, ctx, msg, None, ThinkingPolicy::Suppress).await;
            call = facts;
            check(sent)
        }
        Err(e) if e.non_plan_answer().is_some() => {
            record(pool, ctx, guard, failed_llm_calls, call, &e, Attempt::First).await;
            let reply = e.non_plan_answer().unwrap_or_default().to_string();
            let (detail, line) = match &e {
                AgentError::Decode { detail, raw, .. } => (detail.clone(), llm_failure::line_at_error(detail, raw)),
                other => (other.to_string(), None),
            };
            // Log the error, not the quoted line: model text goes to the audit row,
            // not the daemon log (see FAILED_ROW_RAW_HEAD_CHARS).
            tracing::warn!(task_id = ctx.task_id, %detail, "notebook reply could not be used; re-asked once");
            // A decode error's position alone is uncountable: quote its line (#1024).
            let reason = match line {
                Some(line) => format!("{detail}. That line reads: {line}"),
                None => detail,
            };
            retried = true;
            reasked = true;
            let (sent, facts) = send(nb, ctx, msg, Some((&reply, &reason)), ThinkingPolicy::Suppress).await;
            call = facts;
            check(sent)
        }
        other => other,
    };
    match result {
        Ok((reply, mut meta, _)) => {
            if retried {
                meta.retry_count = meta.retry_count.saturating_add(1);
            }
            Asked::Reply(Box::new((reply, meta)))
        }
        Err(e) => {
            // `first` failed, so the only second call was one of the retries above.
            let attempt = match (retried, reasked) {
                (false, _) => Attempt::First,
                (true, false) => Attempt::Retry,
                (true, true) => Attempt::SuppressedRetry,
            };
            record(pool, ctx, guard, failed_llm_calls, call, &e, attempt).await;
            let timed_out = e.is_request_timeout();
            // A reply cut off by `max_tokens` (#941) ran out of room the way a
            // timeout runs out of time: the same request fails the same way,
            // so after gathering it spends the forced-answer turn too. So does
            // a failed re-ask of a turn that thought until `max_tokens` (#1047)
            // or its time limit (issue 1172), however it failed: the first call ran out.
            let out_of_room = timed_out || e.ran_out_of_tokens() || ran_away;
            if llm_failure::should_force_synthesis(out_of_room, guard.gathered, guard.answer_attempted) {
                return Asked::ForceAnswer;
            }
            let detail = if timed_out {
                llm_failure::timeout_failure_detail(&llm_failure::GatheredWork::from_plans(&ctx.plans), &e.to_string())
            } else if e.ran_out_of_tokens() {
                llm_failure::token_cap_failure_detail(&e.to_string())
            } else if matches!(&e, AgentError::Decode { detail, .. } if detail == MUST_ANSWER) {
                let work = llm_failure::GatheredWork::from_plans(&ctx.plans);
                llm_failure::answer_turn_call_detail(guard.exhausted, guard.answer_turn, &work, ctx.max_plans, &e.to_string())
            } else if let Some(key) = e.sent_instead_of_text() {
                llm_failure::no_text_failure_detail(key, &e.to_string())
            } else if let AgentError::Decode { raw, .. } = &e {
                llm_failure::decode_failure_detail(is_blank(raw), &e.to_string())
            } else if llm_failure::backend_could_not_read_reply(&e) {
                llm_failure::unread_reply_failure_detail(&e.to_string())
            } else {
                format!("llm: {e}")
            };
            Asked::Failed(if cut {
                format!("The language model thought past its time limit, so it was asked again without thinking. {detail}")
            } else if reasked && e.non_plan_answer().is_none() {
                format!("The language model's first reply could not be used, so it was asked again. {detail}")
            } else {
                detail
            })
        }
    }
}

/// One model call, timed, with whether it let the model think (#1047).
async fn send(
    nb: &dyn NotebookFormulator,
    ctx: &TaskContext,
    msg: &super::formulator::UserMessage<'_>,
    prior: Option<(&str, &str)>,
    thinking: ThinkingPolicy,
) -> (Result<(String, FormulationMeta), AgentError>, CallFacts) {
    let start = std::time::Instant::now();
    let sent = nb.notebook_turn(ctx, msg, prior, thinking).await;
    let elapsed_ms = u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX);
    let thinks = !thinking.suppresses(!nb.thinks_by_default());
    let think_limit_ms = nb.think_limit().filter(|_| thinks).map(|l| u64::try_from(l.as_millis()).unwrap_or(u64::MAX));
    (sent, CallFacts { elapsed_ms, thinking: thinks, think_limit_ms })
}

/// Count one failed model call and write its `plan.formulate_failed` row.
async fn record(pool: &PgPool, ctx: &TaskContext, guard: TurnGuard, failed: &mut u32, call: CallFacts, e: &AgentError, attempt: Attempt) {
    *failed = failed.saturating_add(1);
    llm_failure::record_failed_formulation(pool, ctx.task_id, ctx.plan_count, guard.answer_turn, attempt, call, e).await;
}
