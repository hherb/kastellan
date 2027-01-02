//! The operator's think limit through the real `RouterAgent` (issue 1172):
//! a planner call that thinks is cut off at `KASTELLAN_LLM_THINK_TIMEOUT_MS`,
//! and one that does not think keeps its whole timeout. What the notebook
//! loop then does with the cut turn is tested in the core's
//! `notebook::run::think_limit_tests`. Its own file because
//! `router_agent_mock_e2e.rs` is at the 500-line cap.

use super::*;
use std::time::Instant;

/// A backend that accepts every connection and never answers: the model
/// still thinking. Abort the handle to close the connections.
pub(super) async fn silent_backend() -> (String, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let base_url = format!("http://{}", listener.local_addr().expect("local addr"));
    let hold = tokio::spawn(async move {
        let mut held = Vec::new();
        while let Ok((sock, _)) = listener.accept().await {
            held.push(sock);
        }
    });
    (base_url, hold)
}

/// `router_pointing_at` is a router with thinking turned off and a 2 s
/// timeout, so a turn sent with `Allow` thinks and one sent with
/// `RouterDefault` does not. Only the first is held to the limit.
#[tokio::test]
async fn only_a_call_that_thinks_is_cut_at_the_think_limit() {
    let (base_url, hold) = silent_backend().await;
    let limit = Duration::from_millis(200);
    let agent = RouterAgent::new(
        router_pointing_at(&base_url),
        prompts_with_agent_notebook(),
        Arc::new(StaticSystemPromptBuilder::new(PLANNER_PROMPT_CONTENT)),
        Arc::new(StaticRecallBuilder::empty()),
        Arc::new(kastellan_core::entity_extraction::NoOpEntityExtractor::new()),
    )
    .with_think_limit(Some(limit));
    assert_eq!(agent.think_limit(), Some(limit), "the loop reads the limit from the agent");

    let start = Instant::now();
    let err = agent
        .notebook_turn(&ctx(), &|_| "the turn".to_string(), None, ThinkingPolicy::Allow)
        .await
        .expect_err("the backend never answers");
    let thought = start.elapsed();
    assert!(err.is_request_timeout(), "{err:?}");
    assert!(thought >= limit, "cut before the limit: {thought:?}");
    assert!(thought < Duration::from_millis(1500), "a thinking call outran its 200 ms limit: {thought:?}");

    let start = Instant::now();
    let err = agent
        .notebook_turn(&ctx(), &|_| "the turn".to_string(), None, ThinkingPolicy::RouterDefault)
        .await
        .expect_err("the backend never answers");
    let unthinking = start.elapsed();
    assert!(err.is_request_timeout(), "{err:?}");
    assert!(unthinking >= Duration::from_millis(1900), "a call that does not think was held to the think limit: {unthinking:?}");
    hold.abort();
}
