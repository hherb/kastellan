//! The notebook loop's test harness (#922): a scripted model, a recording
//! reviewer, scripted tools, reply builders and a task on a real Postgres.
//! Shared by the loop's tests and the sift tests; the sorter script, its
//! delay and the cancel hook serve the latter.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use kastellan_db::notebook::{self as db, EntryKind};
use kastellan_llm_router::ThinkingPolicy;
use serde_json::{json, Value};

use super::audit::ACTION_PLAN_DISCARDED;
use super::run::*;
pub(crate) use crate::cassandra::review::ChainReviewStage;
pub(crate) use crate::cassandra::types::DataClass;
pub(crate) use crate::scheduler::inner_loop::{InnerLoopError, InnerLoopResult, Outcome, TaskContext};
pub(crate) use crate::scheduler::notebook::formulator::NotebookFormulator;
use crate::cassandra::review::ReviewStage;
use crate::cassandra::types::Verdict;
use crate::scheduler::agent::{AgentError, FormulationMeta};
use crate::scheduler::inner_loop::ClassificationFloorSource;
use crate::scheduler::notebook::formulator::UserMessage;
pub(crate) use crate::scheduler::notebook::sift::config::SiftConfig;
use crate::scheduler::notebook::sift::sorter::{sorter_reply, Sorter, SorterReply};

pub(crate) const RUNAWAY: &str = "<runaway>";
/// A scripted reply that is the backend's refusal: no text, a `refusal` key
/// in its place (issue 1076). Not the model's own refused *answer*.
pub(crate) const REFUSED: &str = "<refused>";
/// A scripted reply that is a real request timeout ([`real_request_timeout`]).
pub(crate) const TIMEOUT: &str = "<timeout>";
/// A scripted reply beginning with this is the backend answering HTTP 500
/// ([`real_http_500`]); the rest is the response's body (issue 1113). The
/// scripted sorter reads it the same way (issue 1117).
pub(crate) const BACKEND_500: &str = "<http 500>";
/// A scripted sorter reply that is a response with no choice in it.
pub(crate) const SORT_NO_CHOICE: &str = "<no choice>";
/// A scripted sorter reply beginning with this was cut off at `max_tokens`;
/// the rest is the text that arrived.
pub(crate) const SORT_CUT_OFF: &str = "<cut off>";
/// The deadline of a task with a late call ([`Script::late_turn`],
/// [`Script::late_sort`]): room for the calls before it on a loaded host.
pub(crate) const LATE_DEADLINE: std::time::Duration = std::time::Duration::from_secs(3);
/// What a test says when its late call was never made at all.
pub(crate) const LATE_CALL_NOT_MADE: &str = "test precondition not met: the deadline passed before the late call (host too loaded?)";

/// Return just after the task's deadline: for a scripted call that must
/// begin before it and reply after it, however long the calls before it
/// took. A fixed delay per call instead left a few hundred ms of slack,
/// which a loaded sweep used up (issue 1039). Panics, in words, when the
/// deadline had already passed.
async fn reply_late(ctx: &TaskContext, what: &str, n: usize) {
    let deadline = ctx.deadline.expect("a late call needs a task with a deadline");
    assert!(std::time::Instant::now() < deadline, "test precondition not met: {what} {n} began after the deadline (host too loaded?)");
    tokio::time::sleep_until((deadline + std::time::Duration::from_millis(50)).into()).await;
}

/// A genuine request timeout out of the real router: the backend accepts
/// the connection and never replies.
pub(crate) async fn real_request_timeout() -> AgentError {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let url = format!("http://127.0.0.1:{}", listener.local_addr().unwrap().port());
    let hold = tokio::spawn(async move {
        let (sock, _) = listener.accept().await.expect("accept");
        tokio::time::sleep(std::time::Duration::from_secs(10)).await;
        drop(sock);
    });
    let router = kastellan_llm_router::Router::new(kastellan_llm_router::RouterConfig {
        local_url: url,
        timeout: std::time::Duration::from_millis(150),
        ..Default::default()
    })
    .expect("router");
    let req = kastellan_llm_router::ChatRequest::new(
        "m",
        vec![kastellan_llm_router::ChatMessage::user("hi")],
    );
    let err = router.send(&req).await.expect_err("must time out");
    hold.abort();
    let err = AgentError::Router(err);
    assert!(err.is_request_timeout(), "fixture must be a real request timeout: {err}");
    err
}

// ── scripted model ──────────────────────────────────────────────────────

/// Returns `replies` in order, and records each turn's rendered message and
/// whether it was a re-ask. `on_first_call` runs during the first turn (an
/// operator typing a correction while the model thinks).
pub(crate) struct Script {
    pub(crate) replies: Mutex<VecDeque<String>>,
    pub(crate) messages: Mutex<Vec<String>>,
    pub(crate) reasks: Mutex<Vec<String>>,
    pub(crate) thinking: Mutex<Vec<ThinkingPolicy>>,
    /// What `thinks_by_default` answers: `false` is a backend configured
    /// not to think (`KASTELLAN_LLM_DISABLE_THINKING=1`).
    pub(crate) thinks: bool,
    /// What `think_limit` answers: the operator's time limit for a call
    /// that thinks (issue 1172). The scripted model does not cut itself off.
    pub(crate) think_limit: Option<std::time::Duration>,
    /// What `routine_effort` answers: the operator's
    /// `KASTELLAN_LLM_ROUTINE_EFFORT` (issue 1172), `None` when unset.
    pub(crate) routine_effort: Option<kastellan_llm_router::ReasoningEffort>,
    pub(crate) correction_during_first_turn: Option<(sqlx::PgPool, i64, &'static str)>,
    /// The sorter's replies, in order (`sift`, #922); out of script it errs.
    pub(crate) sorter_replies: Mutex<VecDeque<String>>,
    /// Each message the sorter was sent.
    pub(crate) sorted: Mutex<Vec<String>>,
    pub(crate) sift_cfg: SiftConfig,
    /// How long each sorter call takes (a deadline test).
    pub(crate) sort_delay: std::time::Duration,
    /// Cancel this task during the first sorter call (an operator's cancel).
    pub(crate) cancel_during_sort: Option<(sqlx::PgPool, i64)>,
    /// Run this SQL (on its own pool) during the first sorter call: an
    /// outage of just the tables it hides (issue 1053's failed cancel check).
    pub(crate) sql_during_sort: Option<(sqlx::PgPool, &'static str)>,
    /// Cancel this task during model turn `n` (0-based): an operator's
    /// cancel while the model thinks.
    pub(crate) cancel_during_turn: Option<(sqlx::PgPool, i64, usize)>,
    /// How long each model turn takes (a task run past its deadline).
    pub(crate) turn_delay: std::time::Duration,
    /// Model turn `n` (0-based) replies just after the task's deadline
    /// ([`reply_late`]).
    pub(crate) late_turn: Option<usize>,
    /// Sorter call `n` (0-based) returns just after the task's deadline.
    pub(crate) late_sort: Option<usize>,
}

impl Script {
    pub(crate) fn new(replies: &[Value]) -> Self {
        Self::raw(&replies.iter().map(Value::to_string).collect::<Vec<_>>())
    }

    pub(crate) fn raw(replies: &[String]) -> Self {
        Self {
            replies: Mutex::new(replies.iter().cloned().collect()),
            messages: Mutex::new(Vec::new()),
            reasks: Mutex::new(Vec::new()),
            thinking: Mutex::new(Vec::new()),
            thinks: true,
            think_limit: None,
            routine_effort: None,
            correction_during_first_turn: None,
            sorter_replies: Mutex::new(VecDeque::new()),
            sorted: Mutex::new(Vec::new()),
            sift_cfg: SiftConfig { max_reads: 64, batch: 1, max_pages: 1, read_methods: vec!["mail.read".into(), "esc.read".into()] },
            sort_delay: std::time::Duration::ZERO,
            cancel_during_sort: None,
            sql_during_sort: None,
            cancel_during_turn: None,
            turn_delay: std::time::Duration::ZERO,
            late_turn: None,
            late_sort: None,
        }
    }

    /// The sorter answers `replies`, in order.
    pub(crate) fn sorting(self, replies: &[Value]) -> Self {
        *self.sorter_replies.lock().unwrap() = replies.iter().map(Value::to_string).collect();
        self
    }

    pub(crate) fn messages(&self) -> Vec<String> {
        self.messages.lock().unwrap().clone()
    }
}

#[async_trait]
impl NotebookFormulator for Script {
    async fn notebook_turn(
        &self,
        ctx: &TaskContext,
        user_msg: &UserMessage<'_>,
        prior: Option<(&str, &str)>,
        thinking: ThinkingPolicy,
    ) -> Result<(String, FormulationMeta), AgentError> {
        let turn = self.messages.lock().unwrap().len();
        let first = turn == 0;
        self.messages.lock().unwrap().push(user_msg(None));
        if let Some((_, reason)) = prior {
            self.reasks.lock().unwrap().push(reason.to_string());
        }
        if let (true, Some((pool, task, text))) = (first, &self.correction_during_first_turn) {
            db::append(pool, *task, EntryKind::Correction, json!({"text": text})).await.unwrap();
        }
        if let Some((pool, task, n)) = &self.cancel_during_turn {
            if *n == turn {
                kastellan_db::tasks::mark_cancelled(pool, *task).await.unwrap();
            }
        }
        // Out of script: a non-blank reply that is not a notebook reply, so it
        // is re-asked once and then fails — never an empty one, which would be
        // retried as a blank completion.
        let reply = self.replies.lock().unwrap().pop_front().unwrap_or_else(|| "out of script".into());
        self.thinking.lock().unwrap().push(thinking);
        tokio::time::sleep(self.turn_delay).await;
        if self.late_turn == Some(turn) {
            reply_late(ctx, "model turn", turn).await;
        }
        if reply == TIMEOUT {
            return Err(real_request_timeout().await);
        }
        if let Some(body) = reply.strip_prefix(BACKEND_500) {
            return Err(real_http_500(body).await);
        }
        // `REFUSED` stands for a reply with no text and a `refusal` in its place.
        if reply == REFUSED {
            let detail = crate::scheduler::agent::no_text_detail("refusal", "I can't help with that");
            return Err(AgentError::Decode { detail, raw: String::new(), usage: meta().usage, latency_ms: 0 });
        }
        // `RUNAWAY` stands for a reply cut off at `max_tokens` with nothing said.
        if reply == RUNAWAY {
            let mut m = meta();
            m.usage.finish_reason = Some("length".into());
            return Ok((String::new(), m));
        }
        Ok((reply, meta()))
    }

    fn tool_doc(&self, tool: &str) -> Option<String> {
        Some(format!("- {tool} (method: {tool}.call): a scripted tool\n"))
    }

    fn thinks_by_default(&self) -> bool {
        self.thinks
    }

    fn think_limit(&self) -> Option<std::time::Duration> {
        self.think_limit
    }

    fn routine_effort(&self) -> Option<kastellan_llm_router::ReasoningEffort> {
        self.routine_effort
    }

    fn sorter(&self) -> Option<&dyn Sorter> {
        Some(self)
    }

    fn sift_config(&self) -> SiftConfig {
        self.sift_cfg.clone()
    }
}

#[async_trait]
impl Sorter for Script {
    async fn sort(&self, ctx: &TaskContext, user_msg: String, _items: usize) -> Result<SorterReply, AgentError> {
        tokio::time::sleep(self.sort_delay).await;
        let nth = self.sorted.lock().unwrap().len();
        if self.late_sort == Some(nth) {
            reply_late(ctx, "sorter call", nth).await;
        }
        let first = nth == 0;
        if let (true, Some((pool, task))) = (first, &self.cancel_during_sort) {
            kastellan_db::tasks::mark_cancelled(pool, *task).await.unwrap();
        }
        if let (true, Some((pool, sql))) = (first, &self.sql_during_sort) {
            sqlx::raw_sql(*sql).execute(pool).await.unwrap();
        }
        self.sorted.lock().unwrap().push(user_msg);
        let raw = self.sorter_replies.lock().unwrap().pop_front().ok_or_else(|| AgentError::PromptMissing("out of script".into()))?;
        // `BACKEND_500`: the backend answered this sorter call with HTTP 500 (issue 1117).
        if let Some(body) = raw.strip_prefix(BACKEND_500) {
            return Err(real_http_500(body).await);
        }
        Ok(match raw.strip_prefix(SORT_CUT_OFF) {
            Some(text) => sorter_reply(Some((text, Some("length")))),
            None if raw == SORT_NO_CHOICE => sorter_reply(None),
            None => sorter_reply(Some((&raw, Some("stop")))),
        })
    }
}

pub(crate) fn meta() -> FormulationMeta {
    FormulationMeta {
        prompt_name: "agent_notebook".into(),
        prompt_sha256: "test".into(),
        llm_model: "test-model".into(),
        llm_backend: "local".into(),
        latency_ms: 1,
        retry_count: 0,
        assembled_prompt_sha256: "0".repeat(64),
        l0_count: 0,
        l1_count: 0,
        skill_count: 0,
        recalled_memory_ids: Vec::new(),
        recall_count: 0,
        recall_query_sha256: "0".repeat(64),
        graph_seed_entity_ids: Vec::new(),
        graph_seed_count: 0,
        graph_seed_source: crate::entity_extraction::SeedSource::None,
        usage: Default::default(),
    }
}

// ── scripted review and tools: `test_harness/tools.rs` ──────────────────

mod tools;
pub(crate) use tools::*;

mod big_stack;
pub(crate) use big_stack::*;

mod backend_500;
pub(crate) use backend_500::real_http_500;

// ── reply builders ──────────────────────────────────────────────────────

pub(crate) fn steps(ids: &[u32]) -> Value {
    ids.iter().map(|i| json!({"id": i, "purpose": format!("p{i}"), "tool": "mail", "done_when": "d"})).collect()
}

pub(crate) fn call(step: u32, method: &str) -> Value {
    json!({"step": step, "tool": "mail", "method": method, "parameters": {"q": step},
           "returns": "r", "done_when": "d", "classification": "Personal"})
}

pub(crate) fn tick(step: u32, finding: &str) -> Value {
    json!({"step": step, "note": format!("did {step}"), "summary": format!("after {step}"),
           "findings": [{"text": finding, "source": format!("msg-{step}")}]})
}

// ── harness ─────────────────────────────────────────────────────────────

pub(crate) async fn new_task(pool: &sqlx::PgPool, max_plans: u32) -> TaskContext {
    let id = kastellan_db::tasks::insert_pending(pool, kastellan_db::tasks::Lane::Fast, json!({})).await.unwrap();
    kastellan_db::tasks::claim_one(pool, kastellan_db::tasks::Lane::Fast, 60).await.unwrap().unwrap();
    TaskContext {
        task_id: id,
        lane: kastellan_db::tasks::Lane::Fast,
        instruction: "list my invoices".into(),
        classification_floor: DataClass::Public,
        classification_floor_source: ClassificationFloorSource::Default,
        classification_floor_signals: vec![],
        plans: vec![],
        advisories: vec![],
        blocks: vec![],
        plan_count: 0,
        max_plans,
        deadline: None,
        resolved_asks: Vec::new(),
        origin: None,
        conversation: Vec::new(),
        conversation_task_ids: Some(Vec::new()),
    }
}

pub(crate) struct Ran {
    pub(crate) task_id: i64,
    pub(crate) result: InnerLoopResult,
    pub(crate) review: Arc<RecordingReview>,
    pub(crate) tools: Arc<Tools>,
}

pub(crate) async fn run(pool: &sqlx::PgPool, script: &Script, ctx: TaskContext) -> Ran {
    run_reviewed(pool, script, ctx, None).await
}

/// [`run`], with `verdict` (when set) given to every plan by a second review
/// stage after the recorder: a reviewer that blocks an answer, say.
pub(crate) async fn run_reviewed(pool: &sqlx::PgPool, script: &Script, ctx: TaskContext, verdict: Option<Verdict>) -> Ran {
    run_staged(pool, script, ctx, verdict.map(|v| Arc::new(FixedVerdict(v)) as Arc<dyn ReviewStage>)).await
}

/// [`run`], with the production classification screen
/// (`DeterministicPolicy`: I1–I3 against the task floor) after the recorder.
pub(crate) async fn run_policed(pool: &sqlx::PgPool, script: &Script, ctx: TaskContext) -> Ran {
    run_staged(pool, script, ctx, Some(Arc::new(crate::cassandra::review::DeterministicPolicy))).await
}

/// [`run`] for a run expected to fail: the loop's own result, not unwrapped.
pub(crate) async fn try_run(pool: &sqlx::PgPool, script: &Script, ctx: TaskContext) -> Result<InnerLoopResult, InnerLoopError> {
    let chain = Arc::new(ChainReviewStage::new(vec![Arc::new(RecordingReview::default()) as Arc<dyn ReviewStage>]));
    run_notebook_to_terminal(pool, script, chain, Arc::new(Tools::default()), ctx, None).await
}

async fn run_staged(pool: &sqlx::PgPool, script: &Script, ctx: TaskContext, extra: Option<Arc<dyn ReviewStage>>) -> Ran {
    let review = Arc::new(RecordingReview::default());
    let mut stages = vec![review.clone() as Arc<dyn ReviewStage>];
    stages.extend(extra);
    let chain = Arc::new(ChainReviewStage::new(stages));
    let tools = Arc::new(Tools::default());
    let task_id = ctx.task_id;
    let result = run_notebook_to_terminal(pool, script, chain, tools.clone(), ctx, None).await.unwrap();
    Ran { task_id, result, review, tools }
}

pub(crate) async fn kinds(pool: &sqlx::PgPool, task_id: i64) -> Vec<EntryKind> {
    db::entries(pool, task_id, 0).await.unwrap().into_iter().map(|e| e.kind).collect()
}

/// Each `failed_step` entry's code, in order.
pub(crate) async fn failed_codes(pool: &sqlx::PgPool, task_id: i64) -> Vec<String> {
    let failed = db::entries(pool, task_id, 0).await.unwrap().into_iter().filter(|e| e.kind == EntryKind::FailedStep);
    failed.map(|e| e.payload["code"].as_str().unwrap_or_default().to_string()).collect()
}

pub(crate) fn body(r: &InnerLoopResult) -> String {
    match &r.outcome {
        Outcome::Completed(v) => v["body"].as_str().unwrap_or_default().to_string(),
        o => panic!("expected Completed, got {o:?}"),
    }
}

/// The resolved `data_ceiling` of the task's last `plan.formulate` row.
pub(crate) async fn last_ceiling(pool: &sqlx::PgPool, task_id: i64) -> Value {
    let row: Value = sqlx::query_scalar(
        "SELECT payload FROM audit_log WHERE actor = 'agent' AND action = 'plan.formulate' \
         AND (payload->>'task_id')::bigint = $1 ORDER BY id DESC LIMIT 1",
    )
    .bind(task_id)
    .fetch_one(pool)
    .await
    .unwrap();
    row["plan"]["data_ceiling"].clone()
}

/// The task's audit rows with `actor` and `action`, oldest first.
pub(crate) async fn rows(pool: &sqlx::PgPool, task_id: i64, actor: &str, action: &str) -> Vec<Value> {
    sqlx::query_scalar(
        "SELECT payload FROM audit_log WHERE actor = $1 AND action = $2 \
         AND (payload->>'task_id')::bigint = $3 ORDER BY id",
    )
    .bind(actor)
    .bind(action)
    .bind(task_id)
    .fetch_all(pool)
    .await
    .unwrap()
}

/// The task's `agent / plan.discarded` rows, oldest first.
pub(crate) async fn discarded(pool: &sqlx::PgPool, task_id: i64) -> Vec<Value> {
    sqlx::query_scalar(
        "SELECT payload FROM audit_log WHERE actor = 'agent' AND action = $1 \
         AND (payload->>'task_id')::bigint = $2 ORDER BY id",
    )
    .bind(ACTION_PLAN_DISCARDED)
    .bind(task_id)
    .fetch_all(pool)
    .await
    .unwrap()
}

