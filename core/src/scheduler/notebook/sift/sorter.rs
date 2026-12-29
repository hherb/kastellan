//! The sorter (#922, S1–S3, K5): one cheap decision per item — "does this
//! item contain what the question asks for?" — and, if yes, the named fields.

use async_trait::async_trait;
use kastellan_llm_router::messages::is_blank;
use serde_json::Value;

use crate::scheduler::agent::AgentError;
use crate::scheduler::inner_loop::TaskContext;

/// The most bytes of one item's text the sorter is shown (K4).
pub(crate) const SORTER_ITEM_CAP: usize = 8 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum SortReply {
    No,
    Yes(serde_json::Map<String, Value>),
    Undecided,
}

/// How the backend ended a sorter reply. Only [`ReplyEnd::Whole`] is a reply
/// in full; the others are failures of the call that do not stop the sift,
/// so the sift counts them apart (#1037).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyEnd {
    /// The reply came back in full.
    Whole,
    /// It was cut off at `max_tokens` (`finish_reason: "length"`).
    CutOff,
    /// The response held no choice at all, so there is no text.
    NoChoice,
    /// The choice held no text and was not cut off: the model said nothing
    /// (a backend whose whole output went to reasoning sends this). Counted
    /// apart from a reply that said something unreadable (issue 1073).
    Empty,
    /// As [`ReplyEnd::Empty`], but the backend said why there is no text:
    /// the message carried this key in the text's place (`refusal` or
    /// `tool_calls`, issue 1074), or the reply ended on this
    /// `finish_reason` (`content_filter`, issue 1077). The name is the
    /// reason counted; a refusal's words are kept nowhere.
    Instead(&'static str),
}

impl ReplyEnd {
    /// Why an item is undecided, as `sift.finished`'s `undecided_reasons`
    /// names it. Ask only for a reply [`parse_sort_reply`] could not read:
    /// a cut-off reply that still parses is a decision.
    pub(crate) fn undecided_reason(self) -> &'static str {
        match self {
            ReplyEnd::NoChoice => "no_choice",
            ReplyEnd::CutOff => "length",
            ReplyEnd::Whole => "unparsed",
            ReplyEnd::Empty => "empty",
            ReplyEnd::Instead(what) => what,
        }
    }
}

/// A sorter's raw reply, and how it ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SorterReply {
    pub text: String,
    pub end: ReplyEnd,
}

/// A chat response's first choice as a [`SorterReply`]: `choice` is its
/// text and its `finish_reason`, or `None` when the response had no choice.
/// Pure, so a test can build every ending without a backend.
pub(crate) fn sorter_reply(choice: Option<(&str, Option<&str>)>) -> SorterReply {
    match choice {
        None => SorterReply { text: String::new(), end: ReplyEnd::NoChoice },
        Some((text, Some("length"))) => SorterReply { text: text.into(), end: ReplyEnd::CutOff },
        // Blank and cut off is `CutOff` above: its budget went to hidden thinking.
        // Blank and filtered: counted as `empty`, a sift whose every reply the
        // backend filtered reads as a model that said nothing (issue 1077).
        Some((text, Some("content_filter"))) if is_blank(text) => {
            SorterReply { text: text.into(), end: ReplyEnd::Instead("content_filter") }
        }
        Some((text, _)) if is_blank(text) => SorterReply { text: text.into(), end: ReplyEnd::Empty },
        Some((text, _)) => SorterReply { text: text.into(), end: ReplyEnd::Whole },
    }
}

/// The per-item decision (S3): today the local LLM; a test double or, later,
/// a dedicated fast decision model may stand in. Returns the raw reply to
/// `user_msg`, which holds `items` items (the reply needs room for each):
/// [`parse_sort_reply`] reads its text when there is one,
/// [`super::batch::parse_batch_reply`] when there are several.
#[async_trait]
pub trait Sorter: Send + Sync {
    async fn sort(&self, ctx: &TaskContext, user_msg: String, items: usize) -> Result<SorterReply, AgentError>;
}

/// The sorter's user message: the criterion, the field names, `now` (the
/// operator's clock, when known: "currently due" needs it, DGX task 307),
/// then the item (its search hit, then each read's result, each already
/// screened and capped). Keys in that order — a `serde_json::Map` would sort
/// them — so the parts that are the same for every item lead (#943).
pub(crate) fn sorter_message(criterion: &str, fields: &[String], now: Option<&str>, item: &[Value]) -> String {
    format!("{{{}\"item\":{}}}", message_head(criterion, fields, now), Value::Array(item.to_vec()))
}

/// What every message of one sift begins with, each key with its comma.
pub(super) fn message_head(criterion: &str, fields: &[String], now: Option<&str>) -> String {
    let now = now.map(|n| format!("\"now\":{},", serde_json::json!(n))).unwrap_or_default();
    format!("\"keep_if\":{},\"fields\":{},{now}", serde_json::json!(criterion), serde_json::json!(fields))
}

/// Read a sorter reply. `{"keep": false}` is no; `{"keep": true, "fields":
/// {…}}` is yes, with exactly the named fields (a missing one is `null`, an
/// extra one dropped), and so is `{"keep": true}` with `fields` absent or
/// `null` (every field `null`). Anything else — `fields` of another type
/// included — is `Undecided`, never a guess (K5).
pub(crate) fn parse_sort_reply(raw: &str, fields: &[String]) -> SortReply {
    let Ok(Value::Object(reply)) = crate::scheduler::plan_parser::parse_json_lenient::<Value>(raw) else {
        return SortReply::Undecided;
    };
    decision(&reply, fields)
}

/// One item's decision, read from the object that carries its `keep` and
/// `fields` ([`parse_sort_reply`] says how).
pub(super) fn decision(reply: &serde_json::Map<String, Value>, fields: &[String]) -> SortReply {
    match (reply.get("keep"), reply.get("fields")) {
        (Some(Value::Bool(false)), _) => SortReply::No,
        (Some(Value::Bool(true)), Some(Value::Object(got))) => SortReply::Yes(pick(fields, Some(got))),
        (Some(Value::Bool(true)), None | Some(Value::Null)) => SortReply::Yes(pick(fields, None)),
        _ => SortReply::Undecided,
    }
}

fn pick(fields: &[String], got: Option<&serde_json::Map<String, Value>>) -> serde_json::Map<String, Value> {
    fields.iter().map(|f| (f.clone(), got.and_then(|g| g.get(f)).cloned().unwrap_or(Value::Null))).collect()
}

#[cfg(test)]
mod tests;
