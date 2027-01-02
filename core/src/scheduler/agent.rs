//! Agent LLM adapter — sends one planner turn for a `TaskContext` through
//! the existing `kastellan_llm_router::Router` and returns the model's raw
//! reply with its cost ([`RouterAgent::send_turn`]). Parsing the reply, and
//! the recoveries when it is unusable (an empty completion, #923; a reply
//! that is not the expected shape, #945), are the notebook loop's
//! (`super::notebook::ask`).
//!
//! The trait `super::notebook::formulator::NotebookFormulator` is the door
//! the loop calls, so its tests swap in a scripted stub without an LLM.

use thiserror::Error;

use kastellan_llm_router::messages::{is_blank, ChatMessage, ChatRequest};
use kastellan_llm_router::{Router, RouterError, ThinkingPolicy};

use super::inner_loop::{ceiling, TaskContext};
use super::prompts::PromptCache;

#[derive(Debug, Error)]
pub enum AgentError {
    #[error("router: {0}")]
    Router(#[from] RouterError),
    /// The model answered, but not with a plan. `usage` and `latency_ms`
    /// are that answer's cost, kept so the `plan.formulate_failed` row can
    /// say whether the tokens went to reasoning (an empty `raw` with
    /// `reasoning_chars > 0`) or to no reasoning the backend returned.
    #[error("plan decode failed: {detail}")]
    Decode {
        detail: String,
        raw: String,
        usage: kastellan_llm_router::CompletionStats,
        latency_ms: u64,
    },
    /// The named prompt (the notebook's or the sift sorter's) is not loaded.
    #[error("agent prompt ({0}) not found in cache")]
    PromptMissing(String),
    /// L0/L1 load failed under the [`SystemPromptBuilder`]; the scheduler's
    /// retry policy decides whether to retry or fail permanently.
    #[error("prompt assembly: {0}")]
    PromptAssembly(#[from] crate::prompt_assembly::PromptAssemblyError),
}

impl AgentError {
    /// The model was reached but did not finish within the request budget
    /// (`KASTELLAN_LLM_TIMEOUT_MS`) — the one failure a cheaper retry can
    /// fix. A connect timeout is excluded: see
    /// [`RouterError::is_request_timeout`].
    pub fn is_request_timeout(&self) -> bool {
        matches!(self, AgentError::Router(e) if e.is_request_timeout())
    }

    /// The model returned no content, and not because it ran out of room
    /// (#923 saw `stop` with thinking off). Unlike a non-JSON answer this may
    /// be transient, so it is worth one plain retry. Two blank answers are
    /// excluded. One cut off at `length` ran out of room, which a plain retry
    /// does not give it (on a thinking turn, #1047 asks it again without
    /// thinking). One with a refusal or a tool call in the text's place
    /// ([`Self::sent_instead_of_text`], issue 1076) is the model's, or its
    /// chat template's, answer to this request: the same request meets it
    /// again.
    pub fn is_empty_completion(&self) -> bool {
        matches!(self, AgentError::Decode { raw, usage, .. }
            if is_blank(raw) && usage.finish_reason.as_deref() != Some("length"))
            && self.sent_instead_of_text().is_none()
    }

    /// The backend cut the reply off at `max_tokens` (`finish_reason:
    /// length`, #941), blank or mid-reply: it ran out of room the way a
    /// timeout runs out of time, and the same request runs out the same way.
    pub fn ran_out_of_tokens(&self) -> bool {
        matches!(self, AgentError::Decode { usage, .. } if usage.finish_reason.as_deref() == Some("length"))
    }

    /// Cut off at `max_tokens` having said nothing (#1047). On a turn that
    /// thought, the whole budget went to thinking (DGX task 491: 16384
    /// tokens, 44 032 reasoning chars, no reply), so the same turn with
    /// thinking suppressed has the room [`Self::ran_out_of_tokens`] says the
    /// request lacks.
    pub fn is_blank_cut_off(&self) -> bool {
        matches!(self, AgentError::Decode { raw, usage, .. }
            if is_blank(raw) && usage.finish_reason.as_deref() == Some("length"))
    }

    /// The key a reply with no text carried in the text's place (`refusal`
    /// or `tool_calls`), read back from [`reply_text`]'s error. `None` for
    /// every other error, a response with no choices included.
    ///
    /// Read from the text, not a field: `AgentError::Decode` has no room for
    /// one under clippy's `result_large_err`.
    pub fn sent_instead_of_text(&self) -> Option<&str> {
        match self {
            AgentError::Decode { detail, .. } => detail.strip_prefix(NO_TEXT_BUT)?.split_once('`').map(|(key, _)| key),
            _ => None,
        }
    }

    /// The model's reply, when it is one the #945 re-ask can use: something
    /// was said (a blank answer is [`Self::is_empty_completion`]'s), and it
    /// was not cut off by `length` (asked again, it is cut off again).
    pub fn non_plan_answer(&self) -> Option<&str> {
        match self {
            AgentError::Decode { raw, usage, .. }
                if !is_blank(raw) && usage.finish_reason.as_deref() != Some("length") =>
            {
                Some(raw)
            }
            _ => None,
        }
    }

    /// The cost and text of the completion behind this error, when one came
    /// back. Only [`AgentError::Decode`] has one: a router error (a timeout, an
    /// HTTP status, a body that is not a `ChatResponse`) carries none, not even
    /// its latency. Read by the failed-call audit row.
    pub fn completion(&self) -> Option<(&kastellan_llm_router::CompletionStats, u64, &str)> {
        match self {
            AgentError::Decode { usage, latency_ms, raw, .. } => Some((usage, *latency_ms, raw.as_str())),
            _ => None,
        }
    }
}

/// Production adapter: calls the real `Router::send`.
pub struct RouterAgent {
    pub(crate) router: std::sync::Arc<Router>,
    pub(crate) prompts: std::sync::Arc<PromptCache>,
    prompt_builder: std::sync::Arc<dyn crate::prompt_assembly::SystemPromptBuilder>,
    recall_builder: std::sync::Arc<dyn crate::recall_assembly::RecallBuilder>,
    entity_extractor: std::sync::Arc<dyn crate::entity_extraction::EntityExtractor>,
    /// The advertised tools, for the current step's tool doc (#922), set by
    /// `with_notebook`. `None` (a bare `new`, as tests build it): the notebook
    /// runs with no tool docs, so production must call `with_notebook`.
    pub(crate) notebook_tools: Option<std::sync::Arc<[crate::prompt_assembly::AdvertisedTool]>>,
    /// The operator's sift knobs (#922), set by `with_notebook`.
    pub(crate) sift_cfg: super::notebook::sift::config::SiftConfig,
    /// The operator's time limit for a planner call that thinks (issue
    /// 1172), set by `with_think_limit`; `None`: there is none.
    pub(crate) think_limit: Option<std::time::Duration>,
    /// The operator's reasoning effort for routine notebook turns (issue
    /// 1172), set by `with_routine_effort`; `None` sends none.
    pub(crate) routine_effort: Option<kastellan_llm_router::ReasoningEffort>,
}

impl RouterAgent {
    pub fn new(
        router: std::sync::Arc<Router>,
        prompts: std::sync::Arc<PromptCache>,
        prompt_builder: std::sync::Arc<dyn crate::prompt_assembly::SystemPromptBuilder>,
        recall_builder: std::sync::Arc<dyn crate::recall_assembly::RecallBuilder>,
        entity_extractor: std::sync::Arc<dyn crate::entity_extraction::EntityExtractor>,
    ) -> Self {
        Self {
            router,
            prompts,
            prompt_builder,
            recall_builder,
            entity_extractor,
            notebook_tools: None,
            sift_cfg: Default::default(),
            think_limit: None,
            routine_effort: None,
        }
    }
}

impl RouterAgent {
    /// One planner request: entity seeds, recall, the assembled system
    /// prompt for `prompt_name`, the user message `user_msg(now)` builds,
    /// then `prior` (a re-ask's two messages), sent with both #941 bounds.
    /// Returns the raw reply and its cost; the caller (the notebook loop's
    /// [`super::notebook::formulator::NotebookFormulator`] door) parses it.
    pub(crate) async fn send_turn(
        &self,
        prompt_name: &str,
        ctx: &TaskContext,
        user_msg: impl FnOnce(Option<&str>) -> String + Send,
        prior: Option<[ChatMessage; 2]>,
        thinking: ThinkingPolicy,
    ) -> Result<(String, FormulationMeta), AgentError> {
        let entry = self.prompts.get(prompt_name)
            .ok_or_else(|| AgentError::PromptMissing(prompt_name.to_string()))?;

        let base = entry.content.clone();

        // Entity extraction. Degrade-and-warn on failure.
        let seeds = match self.entity_extractor.extract(&ctx.instruction).await {
            Ok(s) => s,
            Err(e) => {
                tracing::warn!(
                    target: "kastellan::scheduler::agent",
                    error = %e,
                    "entity extraction failed; continuing with empty seeds",
                );
                crate::entity_extraction::EntitySeeds::empty()
            }
        };

        // Per-iteration recall, now seeded. Asymmetric posture vs the
        // prompt assembler below: recall failure DEGRADES (we still want
        // the model to plan with L0/L1/base even if retrieval is
        // broken), while prompt-assembly failure is FAIL-CLOSED (a
        // degraded safety prompt would have the agent flying blind on
        // operator rules). See spec "Failure-mode matrix".
        let recalled = match self.recall_builder
            .build_with_seeds(&ctx.instruction, &seeds.ids).await
        {
            Ok(c) => c,
            Err(e) => {
                tracing::warn!(
                    target: "kastellan::scheduler::agent",
                    error = %e,
                    "recall failed; continuing with empty recall context",
                );
                crate::recall_assembly::RecalledContext::empty()
            }
        };

        let assembled = self.prompt_builder
            .build_with_recalled(&base, &recalled)
            .await
            .map_err(AgentError::PromptAssembly)?;
        let assembled_prompt_sha256 = {
            use sha2::{Digest, Sha256};
            let mut h = Sha256::new();
            h.update(assembled.system_prompt.as_bytes());
            format!("{:x}", h.finalize())
        };

        let user_msg = user_msg(assembled.now.as_deref());
        let local_model = self.router.config().local_model.clone();

        let mut messages = vec![ChatMessage::system(assembled.system_prompt), ChatMessage::user(user_msg)];
        if let Some(prior) = prior {
            messages.extend(prior);
        }
        // The call's timeout: the time the task has left (#941), and for a
        // call that thinks the operator's think limit, if shorter (issue 1172).
        let by_ceiling = ceiling::call_timeout(self.router.timeout(), ctx.deadline, std::time::Instant::now());
        let thinks = !thinking.suppresses(self.router.config().disable_thinking);
        let timeout = ceiling::think_timeout(by_ceiling, self.think_limit, thinks);
        let req = ChatRequest {
            model: local_model.clone(),
            messages,
            // Both bounds are #941: one reply cannot generate without end,
            // and one call cannot outlive the fast lane's ceiling by more
            // than the floor.
            max_tokens: Some(ceiling::PLANNER_MAX_TOKENS),
            // None: sampling is the model's, set on the backend to its
            // vendor's recommended values. A forced 0 is greedy decoding,
            // which vendors of reasoning models warn sends thinking into loops.
            temperature: None,
            // Left None so the router writes the thinking switch in its
            // configured dialect (#773). Whether to suppress is `thinking`,
            // chosen per turn by the notebook (`notebook::thinking`).
            chat_template_kwargs: None,
            reasoning_effort: None,
            thinking,
            // The planner is read from its *text*, so it asks for no
            // distribution. Logprobs are for classifier calls that are
            // read from the token distribution instead (see
            // `llm_router::logprob_score`); requesting them here would
            // enlarge every planner response for nothing.
            logprobs: None,
            top_logprobs: None,
            timeout: Some(timeout),
        };
        // The think limit is not logged per call: with one set it bounds
        // nearly every thinking call, and boot names it once. A call it cut
        // is logged where the turn is asked again (`notebook::ask`).
        if by_ceiling < self.router.timeout() && timeout == by_ceiling {
            tracing::info!(
                task_id = ctx.task_id,
                timeout_ms = by_ceiling.as_millis() as u64,
                "planner call bounded by the task's time ceiling, not KASTELLAN_LLM_TIMEOUT_MS"
            );
        }

        let start = std::time::Instant::now();
        let resp = self.router.send(&req).await?;
        let latency_ms = start.elapsed().as_millis() as u64;

        let usage = kastellan_llm_router::CompletionStats::from_response(&resp);
        // No text to read is still a blank reply to the loop (asked again as
        // any blank reply is), but its `plan.formulate_failed` row names what
        // came back.
        let raw = match reply_text(resp.choices.first()) {
            Ok(raw) => raw,
            Err(detail) => return Err(AgentError::Decode { detail, raw: String::new(), usage, latency_ms }),
        };

        // recall_count is `usize` → `u32` via `as`; the cap_and_split
        // helper bounds the row count to L_RECALL_CAP_BYTES/min-body
        // size = at most ~4096 rows in the pathological 1-byte case,
        // so a u32 has 6 orders of magnitude of headroom. Sourced from
        // RecalledContext::len() (bodies.len()) — the same field the
        // assembler renders and the prompt-builder records as
        // `recalled_count` — so the audit row, the assembled bytes, and
        // the AssembledPrompt all agree.
        let recall_count = recalled.len() as u32;

        // seeds.ids needs to be moved/cloned into the struct; capture
        // count + source first so we can read them after the move.
        let graph_seed_count = seeds.ids.len() as u32;
        let graph_seed_source = seeds.source;

        let meta = FormulationMeta {
            prompt_name: prompt_name.into(),
            prompt_sha256: entry.sha256.clone(),
            llm_model: local_model,
            llm_backend: "local".to_string(),
            latency_ms,
            retry_count: 0,
            assembled_prompt_sha256,
            l0_count: assembled.l0_count,
            l1_count: assembled.l1_count,
            skill_count: assembled.skill_count,
            recalled_memory_ids: recalled.ids,
            recall_count,
            recall_query_sha256: recalled.query_sha256,
            graph_seed_entity_ids: seeds.ids,
            graph_seed_count,
            graph_seed_source,
            usage,
        };
        Ok((raw, meta))
    }
}

/// The reply text of a response's first choice, or, as the `Err`, what the
/// backend sent in place of any text. Pure.
///
/// - No choice at all (#926): it used to read as one choice that said
///   nothing, and its failed row could not be told from that.
/// - A blank text beside a `refusal` or `tool_calls` (issue 1074): since
///   #939 a `null` content reads as `""`, so a refusal read as an empty
///   answer and no row or log line held its words. The `Err` carries the
///   key's name and the head of its value (model text, capped at
///   [`INSTEAD_OF_TEXT_HEAD_CHARS`](kastellan_llm_router::messages::INSTEAD_OF_TEXT_HEAD_CHARS)).
///   The head is for the audit row and the task's failure detail; a log line
///   takes the error through [`for_log`].
///
/// A blank text with neither is `Ok("")`: the loop's own empty answer.
fn reply_text(first: Option<&kastellan_llm_router::messages::ChatChoice>) -> Result<String, String> {
    let Some(first) = first else {
        return Err("the backend returned no choices".to_string());
    };
    match first.message.instead_of_text() {
        Some((what, head)) => Err(no_text_detail(what, &head)),
        None => Ok(first.message.content.clone()),
    }
}

/// [`reply_text`]'s error for a message with no text: `what` is the key
/// sent in its place, `head` the start of its value (model text). One
/// spelling, so the test harness's scripted refusal is the real one.
pub(crate) fn no_text_detail(what: &str, head: &str) -> String {
    format!("{NO_TEXT_BUT}{what}`: {head}")
}

/// Opens [`reply_text`]'s error for a message with no text. The key's name
/// follows it, then the model's words.
const NO_TEXT_BUT: &str = "the backend sent no text, but `";

/// `text` as the daemon log may hold it: a [`reply_text`] error inside it
/// ends at the key's name. Model text goes to the audit row, not the log.
/// Any other text is returned whole. Pure.
pub(crate) fn for_log(text: &str) -> &str {
    let Some(at) = text.find(NO_TEXT_BUT) else { return text };
    let name = at + NO_TEXT_BUT.len();
    text[name..].find('`').map_or(text, |end| &text[..name + end + 1])
}

mod meta;
pub use meta::FormulationMeta;

#[cfg(test)]
mod tests;
