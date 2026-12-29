//! Several items in one sorter call. Pure: how a group of items is written,
//! how its reply is read, and when a group is full.
//!
//! Why: a sorter's cost is one call, not one item. inkling-2-mini, asked not
//! to think, still generates about 200 tokens it never returns before a
//! `{"keep": false}`, some 4 to 5 seconds, so a list of 200 mails did not fit
//! in the fast lane's 15 minutes (kbench, 2026-12-28). Eight items in one
//! call cost 1.3 to 1.5 seconds each and were decided the same.
//!
//! What it gives up: the items of a group are in one prompt, so text in one
//! of them can try to steer the decision about another. Before, a hostile
//! mail could only speak for itself. What limits it: every item has passed
//! the injection screen on its own, the prompt says that an item is data and
//! speaks for no other, a group is small, and the operator can go back to
//! one item per call (`KASTELLAN_SIFT_BATCH=1`).
//!
//! What is never done: guess. An item without one clear decision of its own
//! has none (`None`), and the sift asks about it alone.

use serde_json::{json, Value};

use super::sorter::{decision, message_head, SortReply};

/// The size at which a group is full, in bytes of its items as JSON. Each
/// item is capped at 8 KiB ([`super::sorter::SORTER_ITEM_CAP`]) and the one
/// that reaches this size is still in, so a group stays near 32 KiB: some
/// 10,000 tokens, well inside a context of 64k and inside one of 16k.
pub(crate) const GROUP_BYTES: usize = 24 * 1024;

/// Is a group of `items` items, `bytes` long together, full? `max` is the
/// operator's number of items per call.
pub(crate) fn group_is_full(items: usize, bytes: usize, max: usize) -> bool {
    items >= max || bytes >= GROUP_BYTES
}

/// The sorter's user message for several items: as the one for a single item
/// ([`super::sorter::sorter_message`]), with `items`, each numbered from 1,
/// in the place of `item`.
pub(crate) fn batch_message(criterion: &str, fields: &[String], now: Option<&str>, items: &[&[Value]]) -> String {
    // `n` first, so that the number leads its item as it leads its decision.
    let numbered: Vec<String> =
        items.iter().enumerate().map(|(i, views)| format!("{{\"n\":{},\"item\":{}}}", i + 1, json!(views))).collect();
    format!("{{{}\"items\":[{}]}}", message_head(criterion, fields, now), numbered.join(","))
}

/// The decision for each of `count` items, in the order they were sent, from
/// a reply `{"decisions": [{"n": 1, "keep": …, "fields": …}, …]}`.
///
/// `None` is "no decision", never "no": the item was left out, its entry
/// could not be read, or it was decided twice. A number that no item has
/// (0, or past the last) means that the model counted differently, so its
/// other numbers cannot be trusted either and the whole reply decides nothing.
pub(crate) fn parse_batch_reply(raw: &str, fields: &[String], count: usize) -> Vec<Option<SortReply>> {
    let nothing = || (0..count).map(|_| None).collect::<Vec<_>>();
    let Ok(Value::Object(mut reply)) = crate::scheduler::plan_parser::parse_json_lenient::<Value>(raw) else {
        return nothing();
    };
    let Some(Value::Array(entries)) = reply.remove("decisions") else { return nothing() };
    let mut out = nothing();
    // How often each item was named, readable entry or not.
    let mut named = vec![0usize; count];
    for entry in entries.iter().filter_map(Value::as_object) {
        let n = entry.get("n").and_then(Value::as_u64).and_then(|n| usize::try_from(n).ok());
        let Some(i) = n.and_then(|n| n.checked_sub(1)).filter(|i| *i < count) else { return nothing() };
        named[i] += 1;
        out[i] = match decision(entry, fields) {
            _ if named[i] > 1 => None,
            SortReply::Undecided => None,
            decided => Some(decided),
        };
    }
    out
}

#[cfg(test)]
mod tests;
