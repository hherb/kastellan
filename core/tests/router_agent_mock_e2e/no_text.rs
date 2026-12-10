//! A response whose first choice has no text but a `refusal` or `tool_calls`
//! in its place (issue 1074), through the real `RouterAgent`: the planner's
//! turn and the sift's sorter. Its own file because
//! `router_agent_mock_e2e.rs` is at the 500-line cap.

use super::*;
use kastellan_core::scheduler::notebook::sift::router_sorter::SORTER_PROMPT;
use kastellan_core::scheduler::notebook::sift::sorter::{ReplyEnd, Sorter};

/// One choice with a `null` content, `beside` it, and `finish_reason`.
fn no_text_body(beside: &str, finish_reason: &str) -> String {
    format!(
        r#"{{"choices": [{{"message": {{"role": "assistant", "content": null, {beside}}},
        "finish_reason": "{finish_reason}"}}], "usage": {{"completion_tokens": 7}}}}"#
    )
}

/// The planner's turn: the error names the key and holds the refusal's
/// words, and it is still an empty completion (asked again once) that keeps
/// the response's cost.
#[tokio::test]
async fn a_refusal_is_an_empty_completion_that_names_it() {
    let body = no_text_body(r#""refusal": "I can't help with that""#, "stop");
    let (base_url, _served_rx, _mock_join) = spawn_one_shot_mock(CannedResponse::ok_json(body)).await;
    let agent = RouterAgent::new(
        router_pointing_at(&base_url),
        prompts_with_agent_notebook(),
        Arc::new(StaticSystemPromptBuilder::new(PLANNER_PROMPT_CONTENT)),
        Arc::new(StaticRecallBuilder::empty()),
        Arc::new(kastellan_core::entity_extraction::NoOpEntityExtractor::new()),
    );
    let err = agent
        .notebook_turn(&ctx(), &|_| "the turn".to_string(), None, ThinkingPolicy::RouterDefault)
        .await
        .expect_err("a refusal is no reply");
    assert!(err.is_empty_completion(), "asked again once, like any empty answer: {err:?}");
    assert_eq!(err.to_string(), "plan decode failed: the backend sent no text, but `refusal`: I can't help with that");
    let (usage, _, raw) = err.completion().expect("the response's cost is kept");
    assert_eq!((usage.completion_tokens, raw), (Some(7), ""));
}

/// The sorter: the key's name is how the reply ended (the reason
/// `sift.finished` counts), a blank reply with nothing beside it is `Empty`,
/// and one cut off at `max_tokens` is `CutOff` whatever came beside it.
#[tokio::test]
async fn a_sorter_reply_with_no_text_ends_as_what_came_instead() {
    let refusal = r#""refusal": "no""#;
    for (beside, finish_reason, end) in [
        (refusal, "stop", ReplyEnd::Instead("refusal")),
        (r#""tool_calls": [{"id": "c1"}]"#, "tool_calls", ReplyEnd::Instead("tool_calls")),
        (r#""refusal": null"#, "stop", ReplyEnd::Empty),
        (refusal, "length", ReplyEnd::CutOff),
    ] {
        let body = no_text_body(beside, finish_reason);
        let (base_url, _served_rx, _mock_join) = spawn_one_shot_mock(CannedResponse::ok_json(body.clone())).await;
        let prompts = Arc::new(PromptCache::new_for_test(vec![(
            SORTER_PROMPT.into(),
            PromptEntry { sha256: PLANNER_PROMPT_SHA.into(), content: "sort this".into() },
        )]));
        let agent = RouterAgent::new(
            router_pointing_at(&base_url),
            prompts,
            Arc::new(StaticSystemPromptBuilder::empty()),
            Arc::new(StaticRecallBuilder::empty()),
            Arc::new(kastellan_core::entity_extraction::NoOpEntityExtractor::new()),
        );
        let reply = agent.sort(&ctx(), "the item".into()).await.expect("no text does not stop the sift");
        assert_eq!((reply.end, reply.text.as_str()), (end, ""), "{body}");
    }
}
