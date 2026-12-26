//! A backend that answers 5xx because it could not read what the model
//! wrote (issue 1113).
//!
//! Some backends parse the model's text before they return it. Ollama reads
//! every completion for tool calls in the model's own syntax, even when the
//! request sent no `tools`. A tool call that is malformed in that syntax
//! fails the whole request: the server answers HTTP 500 and the text is lost.
//! Seen twice on the DGX:
//!
//! - `inkling-2-mini`, a kbench run of 2026-12-25: `invalid Inkling2 tool
//!   name "shell.exec" for header "shell-exec"`;
//! - `qwen4:35b-a3b`, the model trial of 2026-12-07: `XML syntax error on
//!   line 4: element <function> closed by </parameter>` (three planner
//!   calls, each of which failed its task).
//!
//! The model is not sampled greedily (PR 1068), so the same request can come
//! back readable. The notebook's `ask` therefore asks once more, with
//! thinking suppressed (the operator's decision, 2026-12-26). **Any other
//! 5xx still fails the task at once**: a backend that is down must not cost
//! every task a second call.
//!
//! A sift's sorter call meets the same 5xx (DGX task 558) and follows the
//! same rule: that item's call is made again once, and any other failure
//! stops the sift (issue 1117, `notebook/sift/run/sort_call.rs`).
//!
//! No backend says "I could not parse the model's output" in those words,
//! and each model's parser has its own message. So [`says_reply_unread`]
//! looks for the few phrases those messages share ([`UNREAD_MARKERS`]). A
//! parser message that none of them covers is one more entry there and one
//! more row in the tests below.

use kastellan_llm_router::RouterError;

use crate::scheduler::agent::AgentError;

/// Phrases, in lower case, by which a 5xx body says the backend could not
/// read the model's output. Each names the thing a parser of model output
/// reads (the model's tool call or function call), which a 5xx about the
/// backend itself (a dead runner, no memory, a model still loading, a
/// gateway) has no reason to mention.
///
/// Where each comes from:
///
/// - `tool name`: the `inkling-2-mini` body above;
/// - `xml syntax error`: the `qwen4` body above;
/// - `tool call`, `function call`: parser messages in the Ollama 0.40.25
///   binary (`glm-4 tool call parsing failed`, `invalid tool call: no
///   matching closing parenthesis`, `invalid tool call arguments`, `failed to
///   parse function call arguments`). Not seen in a response yet.
const UNREAD_MARKERS: &[&str] = &["tool call", "tool name", "function call", "xml syntax error"];

/// Does a response with this status and body say that the backend could not
/// read the model's output? Pure.
///
/// Only a 5xx can: a 4xx is about the request, and the same request meets it
/// again. The body is searched as text, in any letter case, and is not
/// decoded: backends shape their error bodies differently, and the router
/// keeps at most 1 KiB of one.
fn says_reply_unread(status: u16, body: &str) -> bool {
    if !(500..600).contains(&status) {
        return false;
    }
    let body = body.to_ascii_lowercase();
    UNREAD_MARKERS.iter().any(|marker| body.contains(marker))
}

/// Is `e` a backend's 5xx that says it could not read the model's output
/// ([`says_reply_unread`])? Pure.
///
/// Only the router's own HTTP-status error is read. The same words in a
/// reply that did arrive are the model's, and that reply has its own
/// recovery (it is shown back with a reason, #945).
pub(crate) fn backend_could_not_read_reply(e: &AgentError) -> bool {
    matches!(e, AgentError::Router(RouterError::HttpStatus { status, body }) if says_reply_unread(*status, body))
}

/// The task's failure detail when the backend could not read the model's
/// reply and the turn has no call left to ask again with. Pure.
///
/// Like the other failure details in `llm_failure`, this text reaches the
/// user: plain words first, and `router_error` last, in brackets, for the
/// operator.
pub(crate) fn unread_reply_failure_detail(router_error: &str) -> String {
    format!(
        "The language model's backend could not read what the model wrote, so this task produced \
         none. You can ask again. [llm: {router_error}]"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The body Ollama sent for `inkling-2-mini` on 2026-12-25 (issue 1113),
    /// as the audit row holds it.
    const INKLING: &str = "{\"error\":{\"message\":\"invalid Inkling2 tool name \\\"shell.exec\\\" for header \\\"shell-exec\\\"\",\"type\":\"api_error\",\"param\":null,\"code\":null}}\n";
    /// The body Ollama sent for `qwen4:35b-a3b` on 2026-12-07 (DGX tasks 551,
    /// 552, 560). Ollama escapes `<` and `>` in its JSON.
    const QWEN: &str = "{\"error\":{\"message\":\"XML syntax error on line 4: element \\u003cfunction\\u003e closed by \\u003c/parameter\\u003e\",\"type\":\"api_error\",\"param\":null,\"code\":null}}\n";
    /// A 5xx that is about the backend, not about what the model wrote.
    const RUNNER_DIED: &str = "{\"error\":{\"message\":\"llama runner process has terminated: signal: killed\",\"type\":\"api_error\",\"param\":null,\"code\":null}}\n";

    #[test]
    fn the_two_bodies_seen_on_the_dgx_say_the_reply_was_unread() {
        assert!(says_reply_unread(500, INKLING));
        assert!(says_reply_unread(500, QWEN));
    }

    /// Parser messages found in the Ollama 0.40.25 binary, each wrapped the
    /// way Ollama wraps an error. They differ by model, so no one phrase
    /// covers them: what they share is that they name the model's tool call
    /// or function call.
    #[test]
    fn other_parser_messages_that_name_the_models_call_say_so_too() {
        for message in [
            "glm-4 tool call parsing failed",
            "invalid tool call: no matching closing parenthesis",
            "invalid tool call arguments",
            "failed to parse function call arguments: unexpected end of JSON input",
            "Invalid Tool Call arguments",
        ] {
            let body = format!("{{\"error\":{{\"message\":\"{message}\",\"type\":\"api_error\"}}}}");
            assert!(says_reply_unread(500, &body), "{body}");
        }
    }

    /// The second half of the decision: a 5xx that does not speak of the
    /// model's output is not asked again.
    #[test]
    fn a_5xx_about_the_backend_itself_does_not() {
        for body in [
            RUNNER_DIED,
            "",
            "{\"error\":\"model is loading\"}",
            "{\"error\":{\"message\":\"model requires more system memory (41.2 GiB) than is available (12.0 GiB)\"}}",
            "<html><body><h1>502 Bad Gateway</h1></body></html>",
            "upstream connect error or disconnect/reset before headers",
        ] {
            assert!(!says_reply_unread(500, body), "{body}");
            assert!(!says_reply_unread(503, body), "{body}");
        }
    }

    /// A 4xx is the request's fault, and the same request meets it again.
    /// Every 5xx counts, not only 500.
    #[test]
    fn only_a_5xx_counts() {
        for status in [200, 400, 404, 422, 499, 600] {
            assert!(!says_reply_unread(status, INKLING), "{status}");
        }
        for status in [500, 502, 503, 599] {
            assert!(says_reply_unread(status, INKLING), "{status}");
        }
    }

    #[test]
    fn only_a_routers_http_status_error_is_read() {
        let unread = |body: &str| AgentError::Router(RouterError::HttpStatus { status: 500, body: body.into() });
        assert!(backend_could_not_read_reply(&unread(INKLING)));
        assert!(!backend_could_not_read_reply(&unread(RUNNER_DIED)));
        // The same words anywhere else are not a backend's 5xx.
        assert!(!backend_could_not_read_reply(&AgentError::Router(RouterError::Config(INKLING.into()))));
        assert!(!backend_could_not_read_reply(&AgentError::PromptMissing("invalid tool call".into())));
        let said = AgentError::Decode { detail: "invalid tool call".into(), raw: INKLING.into(), usage: Default::default(), latency_ms: 0 };
        assert!(!backend_could_not_read_reply(&said), "a reply that arrived was read by the backend");
    }

    /// Like the other failure details: plain words first, the router's error
    /// last and in brackets, for the operator.
    #[test]
    fn the_failure_detail_says_it_in_words_and_keeps_the_error_last() {
        let d = unread_reply_failure_detail("router: backend returned HTTP 500: {\"error\":…}");
        assert!(d.starts_with("The language model's backend could not read what the model wrote"), "{d}");
        assert!(d.contains("You can ask again."), "{d}");
        assert!(d.ends_with("[llm: router: backend returned HTTP 500: {\"error\":…}]"), "{d}");
    }
}
