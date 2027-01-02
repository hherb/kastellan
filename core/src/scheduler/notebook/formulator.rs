//! The notebook loop's door to the model (#922).
//!
//! One method: send one notebook turn and return the raw reply. Parsing and
//! checking it is the loop's job ([`super::reply`]), so a scripted test
//! double only has to return strings.

use async_trait::async_trait;
use kastellan_llm_router::messages::ChatMessage;
use kastellan_llm_router::{ReasoningEffort, ThinkingPolicy};

use super::sift::config::SiftConfig;
use super::sift::router_sorter::SORTER_PROMPT;
use crate::scheduler::prompts::PromptCache;
use super::sift::sorter::Sorter;
use crate::scheduler::agent::{AgentError, FormulationMeta, RouterAgent};
use crate::scheduler::inner_loop::TaskContext;

/// The prompt file (`prompts/agent_notebook.md`) the notebook loop runs on.
pub const NOTEBOOK_PROMPT: &str = "agent_notebook";

/// Sent after a reply that was not a usable notebook reply (#945's re-ask,
/// for this loop's shape): the reason it was refused, then a request for the
/// reply again.
pub(crate) fn reformat_directive(reason: &str) -> String {
    format!(
        "Your previous reply could not be used: {reason}. Reply again with ONLY one JSON \
object in the shape from the system prompt (`tick`, `steps`, and exactly one of `call`, \
`answer` or `infeasible`): no prose, no markdown, no code fence. If that reply was your \
final answer, put it in `answer.body`."
    )
}

/// Check `KASTELLAN_PLANNER_MODE`. The notebook (#922) is the only loop
/// since the classic one retired (#993): unset, empty or `notebook` is
/// accepted. `classic` and anything else are an error naming the key, so a
/// daemon still configured for another loop refuses to start rather than
/// run a different one than the operator wrote.
pub fn check_planner_mode(value: Option<&str>) -> Result<(), String> {
    match value.map(str::trim) {
        None | Some("") | Some("notebook") => Ok(()),
        Some("classic") => Err(
            "KASTELLAN_PLANNER_MODE=classic: the classic planner was retired (#993); unset the key \
             or set it to `notebook`"
                .into(),
        ),
        Some(other) => Err(format!(
            "KASTELLAN_PLANNER_MODE={other:?} is not a planner mode (expected `notebook`)"
        )),
    }
}

/// Check that every prompt file the notebook runs on was loaded and is not
/// blank: its own and the sift sorter's (#956). Run at boot, so a missing or
/// empty file stops the daemon with its name instead of failing at the first
/// turn, or quietly leaving every sift item undecided.
pub fn check_prompts(prompts: &PromptCache) -> Result<(), String> {
    let missing: Vec<String> = [NOTEBOOK_PROMPT, SORTER_PROMPT]
        .into_iter()
        .filter(|n| !prompts.get(n).is_some_and(|e| !e.content.trim().is_empty()))
        .map(|n| format!("{n}.md"))
        .collect();
    match missing.is_empty() {
        true => Ok(()),
        false => Err(format!("prompt files missing or empty: {}", missing.join(", "))),
    }
}

/// Renders a turn's user message given `now`.
pub type UserMessage<'a> = dyn Fn(Option<&str>) -> String + Send + Sync + 'a;

#[async_trait]
pub trait NotebookFormulator: Send + Sync {
    /// One notebook turn: the raw reply and its cost. `user_msg(now)`
    /// renders the turn's message once `now` (the operator's clock, from the
    /// prompt assembly) is known. `prior` is the #945 re-ask: the reply that
    /// could not be used, and why.
    async fn notebook_turn(
        &self,
        ctx: &TaskContext,
        user_msg: &UserMessage<'_>,
        prior: Option<(&str, &str)>,
        thinking: ThinkingPolicy,
    ) -> Result<(String, FormulationMeta), AgentError>;

    /// The full doc of the advertised tool named `tool`, for the current
    /// step; `None` when it is not advertised.
    fn tool_doc(&self, _tool: &str) -> Option<String> {
        None
    }

    /// Does a turn that asks nothing of thinking (`RouterDefault`) think?
    /// When it does not, an answer such a turn writes is rewritten by a
    /// thinking turn (`thinking::rewrite_answer`).
    fn thinks_by_default(&self) -> bool {
        true
    }

    /// The operator's time limit for a call that thinks (issue 1172,
    /// `KASTELLAN_LLM_THINK_TIMEOUT_MS`); `None`: there is none. A turn cut
    /// off there is asked again without thinking (`notebook::ask`).
    fn think_limit(&self) -> Option<std::time::Duration> {
        None
    }

    /// The reasoning effort the operator named for routine turns
    /// ([`super::thinking::ROUTINE_EFFORT_ENV`], issue 1172); `None`: a
    /// routine turn sends no effort.
    fn routine_effort(&self) -> Option<ReasoningEffort> {
        None
    }

    /// The per-item decision a `sift` uses (#922); `None`: this formulator
    /// cannot sift, and a `sift` call is refused.
    fn sorter(&self) -> Option<&dyn Sorter> {
        None
    }

    /// The operator's sift knobs (`KASTELLAN_SIFT_*`), as read at boot.
    fn sift_config(&self) -> SiftConfig {
        SiftConfig::default()
    }
}

impl RouterAgent {
    /// Show each notebook step the doc of its tool from `tools` (#922), and
    /// sift with `sift` (the operator's `KASTELLAN_SIFT_*` knobs, [`super::sift::config::sift_config`]).
    pub fn with_notebook(mut self, tools: std::sync::Arc<[crate::prompt_assembly::AdvertisedTool]>, sift: SiftConfig) -> Self {
        self.notebook_tools = Some(tools);
        self.sift_cfg = sift;
        self
    }

    /// Hold each planner call that thinks to `limit` (issue 1172, the
    /// operator's `KASTELLAN_LLM_THINK_TIMEOUT_MS` as
    /// [`think_limit_setting`](crate::scheduler::inner_loop::ceiling::think_limit_setting)
    /// read it); `None` leaves such a call its whole timeout.
    pub fn with_think_limit(mut self, limit: Option<std::time::Duration>) -> Self {
        self.think_limit = limit;
        self
    }

    /// Ask the model for `effort` on routine turns (issue 1172); `None`
    /// leaves them as they are. `main` passes what
    /// [`super::thinking::routine_effort_setting`] read at boot.
    pub fn with_routine_effort(mut self, effort: Option<ReasoningEffort>) -> Self {
        self.routine_effort = effort;
        self
    }

    /// The doc of the advertised tool named `tool`.
    fn notebook_tool_doc(&self, tool: &str) -> Option<String> {
        let tools = self.notebook_tools.as_ref()?;
        tools.iter().find(|t| t.doc.name == tool).map(crate::prompt_assembly::assemble::render_tool_doc)
    }
}

#[async_trait]
impl NotebookFormulator for RouterAgent {
    async fn notebook_turn(
        &self,
        ctx: &TaskContext,
        user_msg: &UserMessage<'_>,
        prior: Option<(&str, &str)>,
        thinking: ThinkingPolicy,
    ) -> Result<(String, FormulationMeta), AgentError> {
        let prior = prior.map(|(reply, reason)| {
            [ChatMessage::assistant(reply), ChatMessage::user(reformat_directive(reason))]
        });
        self.send_turn(NOTEBOOK_PROMPT, ctx, user_msg, prior, thinking).await
    }

    fn tool_doc(&self, tool: &str) -> Option<String> {
        self.notebook_tool_doc(tool)
    }

    fn thinks_by_default(&self) -> bool {
        !self.router.config().disable_thinking
    }

    fn think_limit(&self) -> Option<std::time::Duration> {
        self.think_limit
    }

    fn routine_effort(&self) -> Option<ReasoningEffort> {
        self.routine_effort
    }

    fn sorter(&self) -> Option<&dyn Sorter> {
        Some(self)
    }

    fn sift_config(&self) -> SiftConfig {
        self.sift_cfg.clone()
    }
}

#[cfg(test)]
mod tests;
