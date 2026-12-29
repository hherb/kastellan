//! A sorter call about one item, with its one recovery (issue 1117).
//!
//! A sorter that fails stops the sift: "a sorter that cannot be reached will
//! not be reached for the next item either". That is true of a backend that
//! is down. It is not true of a backend that answered 5xx because it could
//! not read what the model wrote (a malformed native tool call, see
//! `inner_loop/llm_failure/unread_reply.rs`): that is one bad sample, and the
//! model is not sampled greedily, so the same call can come back readable.
//! Seen once: DGX task 558 (`qwen4:35b-a3b`, 2026-12-07) lost the rest of its
//! list to one such reply.
//!
//! So such a call is made again once (the operator's decision, 2026-12-26,
//! the same rule as the planner's turn since issue 1113). The sorter never
//! thinks, so the second call is the first one again, word for word. Any
//! other failure, and a second failure of any kind, stops the sift as before.

use std::time::Instant;

use super::super::sorter::{Sorter, SorterReply};
use crate::scheduler::agent::AgentError;
use crate::scheduler::inner_loop::{llm_failure, TaskContext};

/// What one item's sorter call came to.
pub(super) struct SortCall {
    /// The reply that decides the item, or the error of the last call made.
    pub reply: Result<SorterReply, AgentError>,
    /// The first call's error, when the call was made again because of it.
    /// Kept for `sift.finished`: when the second call succeeds, nothing else
    /// says what the backend answered.
    pub unread: Option<AgentError>,
}

impl SortCall {
    /// How many calls were made: 1, or 2 when the first was asked again. Pure.
    pub(super) fn calls(&self) -> u32 {
        1 + u32::from(self.unread.is_some())
    }

    /// How many of those calls failed (0, 1 or 2). Pure.
    pub(super) fn failed(&self) -> u32 {
        u32::from(self.unread.is_some()) + u32::from(self.reply.is_err())
    }
}

/// Is a sorter call that failed with `e` made again? Pure.
///
/// Only when the backend said it could not read the model's reply
/// ([`llm_failure::backend_could_not_read_reply`]), and only while the task
/// has time left: a call that fails past the deadline is the deadline's stop
/// (PR #1036's review), and a second call would run past it.
fn asks_again(e: &AgentError, past_deadline: bool) -> bool {
    !past_deadline && llm_failure::backend_could_not_read_reply(e)
}

/// Ask `sorter` about one item (`msg`, the sorter's user message), and once
/// more if [`asks_again`] says so.
pub(super) async fn sort_item(sorter: &dyn Sorter, ctx: &TaskContext, msg: String) -> SortCall {
    let first = sorter.sort(ctx, msg.clone(), 1).await;
    match first {
        Err(e) if asks_again(&e, ctx.deadline.is_some_and(|d| Instant::now() >= d)) => {
            // The error is not logged: a parser's message can quote what the
            // model wrote, and that goes to the audit row (`sift.finished`,
            // `sorter_retry_error`), not the daemon log.
            tracing::warn!(task_id = ctx.task_id, "sift: the backend could not read the sorter's reply (a 5xx); asking again once");
            SortCall { reply: sorter.sort(ctx, msg, 1).await, unread: Some(e) }
        }
        first => SortCall { reply: first, unread: None },
    }
}

#[cfg(test)]
mod tests {
    use kastellan_llm_router::RouterError;

    use super::super::super::sorter::ReplyEnd;
    use super::*;

    fn http_500(message: &str) -> AgentError {
        let body = format!("{{\"error\":{{\"message\":\"{message}\",\"type\":\"api_error\"}}}}");
        AgentError::Router(RouterError::HttpStatus { status: 500, body })
    }

    /// The rule itself is `unread_reply.rs`'s; this pins that the sorter's
    /// second call rests on it and on nothing else.
    #[test]
    fn only_a_reply_the_backend_could_not_read_is_asked_again() {
        assert!(asks_again(&http_500("XML syntax error on line 4"), false));
        assert!(asks_again(&http_500("invalid tool call arguments"), false));
        // A backend that is down will be down for the second call too.
        assert!(!asks_again(&http_500("llama runner process has terminated"), false));
        assert!(!asks_again(&AgentError::Router(RouterError::Config("invalid tool call".into())), false));
        assert!(!asks_again(&AgentError::PromptMissing("sift_sorter".into()), false));
    }

    #[test]
    fn nothing_is_asked_again_past_the_deadline() {
        assert!(!asks_again(&http_500("XML syntax error on line 4"), true));
        assert!(!asks_again(&http_500("llama runner process has terminated"), true));
    }

    /// Every call made is counted, and every failed one: the first call of
    /// a pair failed even when the second one's reply decides the item.
    #[test]
    fn a_call_made_again_counts_twice_and_its_first_failure_once() {
        let ok = || Ok(SorterReply { text: "{\"keep\": false}".into(), end: ReplyEnd::Whole });
        let err = || AgentError::PromptMissing("x".into());
        let counts = |c: SortCall| (c.calls(), c.failed());
        assert_eq!(counts(SortCall { reply: ok(), unread: None }), (1, 0));
        assert_eq!(counts(SortCall { reply: Err(err()), unread: None }), (1, 1));
        assert_eq!(counts(SortCall { reply: ok(), unread: Some(err()) }), (2, 1));
        assert_eq!(counts(SortCall { reply: Err(err()), unread: Some(err()) }), (2, 2));
    }
}
