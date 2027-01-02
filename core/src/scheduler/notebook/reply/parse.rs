//! Reading a raw reply into a [`NotebookReply`], past the slips of shape a
//! model makes. The ones of meaning are `mend`'s, which knows the notebook.

use serde::de::{Deserialize, Deserializer, Error, MapAccess, SeqAccess, Visitor};
use serde_json::{Map, Value};

use super::NotebookReply;
use crate::scheduler::plan_parser::parse_json_lenient;

/// The fields of a [`super::CallSpec`]: the ones a model writes at a reply's top
/// level when it leaves out the `call` wrapper (#980).
pub(super) const CALL_FIELDS: [&str; 9] = [
    "step", "tool", "method", "parameters", "returns", "done_when", "classification", "floor_request", "invoke_skill",
];

/// Parse a raw reply, tolerating a fence or a preamble like a classic plan,
/// and the slips of shape below ([`parse_as_written`], [`without_stray_closer`]).
///
/// The audit row keeps the plan, not the raw reply, so the INFO line of each
/// slip is the only record that it was read past. None repeats the model's
/// words, and none says that the reply was used: a later check may refuse it.
pub(crate) fn parse_reply(raw: &str) -> Result<NotebookReply, String> {
    let reply = parse_as_written(raw, true).or_else(|why| {
        // Still not a reply: the reason is the one of what the model wrote.
        // No call is read without its wrapper here: its `parameters` would be
        // a key of the reply, and the `]` after it as likely the end of a
        // list that lost its `[` as a bracket too many.
        let reply = without_stray_closer(raw).and_then(|mended| parse_as_written(&mended, false).ok()).ok_or(why)?;
        tracing::info!("notebook reply had one closing bracket too many; read without it (issue 1165)");
        Ok::<_, String>(reply)
    })?;
    if reply.tick.as_ref().is_some_and(|t| t.summary.trim().is_empty()) {
        tracing::info!("notebook reply ticks without a `summary`; the one before stands (issue 1165)");
    }
    Ok(reply)
}

/// Read `raw`, whose brackets are as they are. `bare_call`: may a call
/// written without its wrapper be read as one?
///
/// A reply with no `call` key that names a `tool` and a `method` at its top
/// level is a call written without its wrapper (DGX tasks 350 and 371,
/// #980): the model mirrors the shapes it is shown, so its call fields are
/// read as `call` and the other keys (`steps`, `tick`) stay. An `l1_insight`
/// beside the `answer` is read as the answer's (issue 1165). Any other
/// refusal over a stray field only a call has (not `tool` or `done_when`,
/// which a step has too) names the fix, which the re-ask passes on to the
/// model.
fn parse_as_written(raw: &str, bare_call: bool) -> Result<NotebookReply, String> {
    let refused = |e: &dyn std::fmt::Display, hint: bool| {
        let hint = if hint {
            " (a tool call or `invoke_skill` goes inside `call`: {\"call\": {\"step\": …, \"tool\": …}})"
        } else {
            ""
        };
        format!("not a notebook reply: {e}{hint}")
    };
    let strict = match parse_json_lenient::<NotebookReply>(raw) {
        Ok(reply) => return Ok(reply),
        Err(e) => e,
    };
    let Ok(Value::Object(mut top)) = parse_json_lenient::<Value>(raw) else {
        return Err(refused(&strict, false));
    };
    let insight = move_insight_into_answer(&mut top);
    let wrapped = bare_call && wrap_bare_call(&mut top);
    // `tool` and `done_when` are step fields too: a step left out of its list is not told to use `call`.
    let stray = CALL_FIELDS.iter().any(|f| !matches!(*f, "tool" | "done_when") && top.contains_key(*f));
    if !insight && !wrapped {
        return Err(refused(&strict, stray));
    }
    // `top` holds the last of two equal keys, where the typed reply refuses
    // them (but for the keys inside `parameters` and a skill's `args`, which
    // have no type: a moved reply is held to more than one read as written).
    if let Err(twice) = parse_json_lenient::<EachKeyOnce>(raw) {
        return Err(refused(&twice, false));
    }
    let reply: NotebookReply = serde_json::from_value(top.into()).map_err(|e| {
        // A value read from a value names no place in the text, and this one
        // is not the reply as it was written: the re-ask says how it was read.
        let read_as = match (insight, wrapped) {
            (true, true) => "the `l1_insight` read as the answer's, and the call fields at the top level as `call`",
            (true, false) => "the `l1_insight` beside the `answer` read as the answer's",
            _ => "the call fields at the top level read as `call`",
        };
        refused(&format_args!("{e} (with {read_as})"), stray)
    })?;
    if wrapped {
        tracing::info!("notebook reply wrote its call without the `call` wrapper; read as `call` (#980)");
    }
    if insight {
        tracing::info!("notebook reply wrote its `l1_insight` beside the `answer`; read as the answer's (issue 1165)");
    }
    Ok(reply)
}

/// Put the call fields at a reply's top level into a `call`, if that is what
/// they are: it has no `call`, and names a `tool` and a `method`. Whether it did.
fn wrap_bare_call(top: &mut Map<String, Value>) -> bool {
    if top.contains_key("call") || !top.contains_key("tool") || !top.contains_key("method") {
        return false;
    }
    let call: Map<_, _> = CALL_FIELDS.iter().filter_map(|f| top.remove_entry(*f)).collect();
    top.insert("call".into(), call.into());
    true
}

/// Move an `l1_insight` at a reply's top level into its `answer`, if the
/// answer has none of its own. Whether it did. The reply is read after this,
/// so the insight passes every check of one written in its place (#1001).
fn move_insight_into_answer(top: &mut Map<String, Value>) -> bool {
    let has_none = |answer: &Value| answer.as_object().is_some_and(|a| matches!(a.get("l1_insight"), None | Some(Value::Null)));
    if !top.get("answer").is_some_and(has_none) {
        return false;
    }
    let Some(insight) = top.remove("l1_insight") else { return false };
    top["answer"]["l1_insight"] = insight;
    true
}

/// `raw` from its first `{` on without a `]` at the reply's top level, if
/// what is left is one whole JSON value. Pure.
///
/// A model that closes a tick and then a list it never opened
/// (`…"summary": "s"}], "steps": …`) wrote a whole reply and one bracket: two
/// such replies running ended a task (issue 1165). At the top level of a
/// reply, whose keys each have a type, a `]` can close nothing, so its meaning
/// is not in doubt. (A call written without its wrapper has `parameters`
/// there, which has none: [`parse_reply`] reads no such call past a bracket.)
///
/// Nothing else is repaired. Further in, a bracket that fits nothing may be
/// the partner of one that is missing: `{"ids": "7"]` was a list as likely as
/// not, and `parameters` has no type that would refuse the text it became. A
/// second stray bracket leaves no JSON, and when the value ends before the
/// text does, its end would be lost unseen. This is for the planner's replies
/// only; `plan_parser` repairs nothing.
fn without_stray_closer(raw: &str) -> Option<String> {
    let start = raw.find('{')?;
    let mut open: Vec<u8> = Vec::new();
    let (mut in_string, mut escaped) = (false, false);
    // By bytes: no byte of a longer UTF-8 character is one of these.
    for (i, b) in raw.bytes().enumerate().skip(start) {
        if in_string {
            match b {
                _ if escaped => escaped = false,
                b'\\' => escaped = true,
                b'"' => in_string = false,
                _ => {}
            }
            continue;
        }
        match b {
            b'"' => in_string = true,
            b'{' | b'[' => open.push(b),
            b'}' | b']' => {
                let partner = if b == b'}' { b'{' } else { b'[' };
                if open.last() != Some(&partner) {
                    if open.len() != 1 {
                        return None;
                    }
                    let mended = format!("{}{}", &raw[start..i], &raw[i + 1..]);
                    return is_one_value(&mended).then_some(mended);
                }
                open.pop();
                // The first value is whole as it is written.
                if open.is_empty() {
                    return None;
                }
            }
            _ => {}
        }
    }
    None
}

/// Is `text` one JSON value, with at most the end of a markdown fence after it?
fn is_one_value(text: &str) -> bool {
    let mut values = serde_json::Deserializer::from_str(text).into_iter::<serde::de::IgnoredAny>();
    matches!(values.next(), Some(Ok(_))) && matches!(text[values.byte_offset()..].trim(), "" | "```")
}

/// Any JSON value in which no object, however deep, has a key twice; reading
/// it is the whole check. The reason does not repeat the key: it may be one of
/// a call's `parameters`, and so anything.
struct EachKeyOnce;

impl<'de> Deserialize<'de> for EachKeyOnce {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_any(EachKeyOnce)
    }
}

impl<'de> Visitor<'de> for EachKeyOnce {
    type Value = Self;

    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("a JSON value")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self, A::Error> {
        let mut seen = std::collections::HashSet::new();
        while let Some(key) = map.next_key::<String>()? {
            map.next_value::<EachKeyOnce>()?;
            if !seen.insert(key) {
                return Err(A::Error::custom("an object gives the same key twice"));
            }
        }
        Ok(self)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self, A::Error> {
        while seq.next_element::<EachKeyOnce>()?.is_some() {}
        Ok(self)
    }

    fn visit_str<E>(self, _: &str) -> Result<Self, E> {
        Ok(self)
    }

    fn visit_bool<E>(self, _: bool) -> Result<Self, E> {
        Ok(self)
    }

    fn visit_u64<E>(self, _: u64) -> Result<Self, E> {
        Ok(self)
    }

    fn visit_i64<E>(self, _: i64) -> Result<Self, E> {
        Ok(self)
    }

    fn visit_f64<E>(self, _: f64) -> Result<Self, E> {
        Ok(self)
    }

    fn visit_unit<E>(self) -> Result<Self, E> {
        Ok(self)
    }
}
