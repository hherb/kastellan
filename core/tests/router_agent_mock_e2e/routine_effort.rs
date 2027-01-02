//! The operator's reasoning effort for routine turns through the real
//! `RouterAgent` (issue 1172): the agent gives the notebook loop the effort
//! it was built with, a turn sent with it names it on the wire, and such a
//! turn is held to the think limit like any turn that thinks. That the loop
//! sends the effort on routine turns alone is tested in the core's
//! `notebook::run::effort_tests`.

use super::*;
use kastellan_llm_router::{ReasoningEffort, ThinkingSwitch};
use std::time::Instant;

/// A `RouterAgent` with the notebook's prompt, on `router`.
fn agent_on(router: Arc<Router>) -> RouterAgent {
    RouterAgent::new(
        router,
        prompts_with_agent_notebook(),
        Arc::new(StaticSystemPromptBuilder::new(PLANNER_PROMPT_CONTENT)),
        Arc::new(StaticRecallBuilder::empty()),
        Arc::new(kastellan_core::entity_extraction::NoOpEntityExtractor::new()),
    )
}

/// The loop asks the agent for the effort (`NotebookFormulator::routine_effort`)
/// and sends a routine turn with it. The router is set up the one way
/// `routine_effort_setting` lets an effort through: thinking on, in the
/// `reasoning_effort` dialect.
#[tokio::test]
async fn the_agent_gives_the_loop_its_effort_and_a_turn_sent_with_it_names_it_on_the_wire() {
    let reply = r#"{"tick": {"id": 1, "finding": "f"}, "answer": {"body": "pong"}}"#;
    let (base_url, served_rx, _mock_join) = spawn_one_shot_mock(CannedResponse::ok_json(envelope_for(reply))).await;
    let cfg = RouterConfig {
        disable_thinking: false,
        thinking_switch: ThinkingSwitch::ReasoningEffort,
        ..router_config(&base_url)
    };
    let agent = agent_on(Arc::new(Router::new(cfg).expect("build router")));
    assert_eq!(agent.routine_effort(), None, "unset, a routine turn names no effort");
    let agent = agent.with_routine_effort(Some(ReasoningEffort::Medium));
    assert_eq!(agent.routine_effort(), Some(ReasoningEffort::Medium), "the loop reads the effort from the agent");

    let effort = ThinkingPolicy::Effort(ReasoningEffort::Medium);
    let (raw, _meta) =
        agent.notebook_turn(&ctx(), &|_| "the turn".to_string(), None, effort).await.expect("the backend answers");
    assert_eq!(raw, reply);
    let served = served_rx.await.expect("the mock saw the request");
    let body: serde_json::Value = serde_json::from_str(&served.body).expect("the request is JSON");
    assert_eq!(body["reasoning_effort"], "medium", "{body}");
    assert!(body.get("chat_template_kwargs").is_none(), "{body}");
}

/// A turn that thinks a little still thinks: it is cut at the think limit,
/// which is what ends the turn that loops until the token cap whatever
/// effort it was asked for.
#[tokio::test]
async fn a_turn_sent_with_an_effort_is_cut_at_the_think_limit() {
    let (base_url, hold) = think_limit::silent_backend().await;
    let limit = Duration::from_millis(200);
    let agent = agent_on(router_pointing_at(&base_url)).with_think_limit(Some(limit));
    let start = Instant::now();
    let err = agent
        .notebook_turn(&ctx(), &|_| "the turn".to_string(), None, ThinkingPolicy::Effort(ReasoningEffort::Low))
        .await
        .expect_err("the backend never answers");
    let thought = start.elapsed();
    assert!(err.is_request_timeout(), "{err:?}");
    assert!(thought >= limit, "cut before the limit: {thought:?}");
    assert!(thought < Duration::from_millis(1500), "an effort turn outran its 200 ms limit: {thought:?}");
    hold.abort();
}
