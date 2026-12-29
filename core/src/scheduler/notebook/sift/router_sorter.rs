//! The sorter on the local LLM (#922, S3, K5): a fixed system prompt
//! (`prompts/sift_sorter.md`), the item or items as the user message, thinking off,
//! a short reply (capped with room for hidden thinking). No recall and no
//! prompt assembly: the sorter sees the criterion and the item, nothing else.

use async_trait::async_trait;
use kastellan_llm_router::messages::{ChatMessage, ChatRequest};
use kastellan_llm_router::ThinkingPolicy;

use super::sorter::{sorter_reply, ReplyEnd, Sorter, SorterReply};
use crate::scheduler::agent::{AgentError, RouterAgent};
use crate::scheduler::inner_loop::{ceiling, TaskContext};

/// The sorter's prompt file (`prompts/sift_sorter.md`).
pub const SORTER_PROMPT: &str = "sift_sorter";

/// A reply is `{"keep": false}` or up to [`super::params::MAX_FIELDS`]
/// short fields: room for all of them, since a reply cut off mid-object
/// does not parse and its item is lost as undecided. Room for hidden
/// thinking too: asked not to think, inkling-2-mini still spends 650–850
/// tokens it never returns (DGX 2026-12-08), and 1024 cut 11 items off.
pub(crate) const SORTER_MAX_TOKENS: u32 = 4096;

/// What each further item of a call adds to the cap: a kept item's entry is
/// its number and up to [`super::params::MAX_FIELDS`] short fields.
const TOKENS_PER_FURTHER_ITEM: u32 = 512;

/// The cap of a reply about `items` items. Pure.
fn max_tokens(items: usize) -> u32 {
    let further = u32::try_from(items.saturating_sub(1)).unwrap_or(u32::MAX);
    SORTER_MAX_TOKENS.saturating_add(further.saturating_mul(TOKENS_PER_FURTHER_ITEM))
}

#[async_trait]
impl Sorter for RouterAgent {
    async fn sort(&self, ctx: &TaskContext, user_msg: String, items: usize) -> Result<SorterReply, AgentError> {
        let max_tokens = max_tokens(items);
        let prompt = self.prompts.get(SORTER_PROMPT).ok_or_else(|| AgentError::PromptMissing(SORTER_PROMPT.into()))?;
        let req = ChatRequest {
            model: self.router.config().local_model.clone(),
            messages: vec![ChatMessage::system(prompt.content.clone()), ChatMessage::user(user_msg)],
            max_tokens: Some(max_tokens),
            // None: the model's own sampling, as the planner's (`agent.rs`).
            temperature: None,
            // The router writes the switch in its configured dialect (#773).
            chat_template_kwargs: None,
            reasoning_effort: None,
            thinking: ThinkingPolicy::Suppress,
            logprobs: None,
            top_logprobs: None,
            timeout: Some(ceiling::call_timeout(self.router.timeout(), ctx.deadline, std::time::Instant::now())),
        };
        let resp = self.router.send(&req).await?;
        let first = resp.choices.first();
        let mut reply = sorter_reply(first.map(|c| (c.message.content.as_str(), c.finish_reason.as_deref())));
        // What came in the text's place (`refusal`, `tool_calls`; issue 1074)
        // is the reason: its name only, as the reply's words stay out of the
        // log and the row. It says more than a `content_filter` ending, so it
        // wins over one. A blank reply that was cut off stays `CutOff`.
        if let (ReplyEnd::Empty | ReplyEnd::Instead(_), Some((what, _))) =
            (reply.end, first.and_then(|c| c.message.instead_of_text()))
        {
            reply.end = ReplyEnd::Instead(what);
        }
        // No choice, no text, or a reply cut off at `max_tokens`: none stops
        // the sift. `sift.finished` counts them (`undecided_reasons`, #1037).
        // The line carries what tells two blanks apart (issue 1077): how the
        // backend ended the reply, and how much it reasoned (a count, never
        // the text).
        if reply.end != ReplyEnd::Whole {
            tracing::warn!(
                task_id = ctx.task_id,
                end = ?reply.end,
                finish_reason = first.and_then(|c| c.finish_reason.as_deref()).unwrap_or("none"),
                reasoning_chars = first.and_then(|c| c.message.reasoning_text()).map_or(0, |t| t.chars().count()),
                max_tokens,
                items,
                "sift: the sorter gave no whole reply"
            );
        }
        Ok(reply)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One item's cap is what it was before calls held several (the wire
    /// test in `router_agent_mock_e2e.rs` pins it too); each further item
    /// adds its share, or a group that keeps everything would be cut off.
    #[test]
    fn the_reply_cap_grows_with_the_items() {
        assert_eq!([0, 1, 2, 8].map(max_tokens), [4096, 4096, 4608, 7680]);
    }
}
