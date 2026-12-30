//! The page after the one a sift went over. Pure.
//!
//! A sift's list is often one page of a longer result (`mail.search` returns
//! at most `limit` hits and a `next_cursor`). After the sift the planner never
//! sees that result again, only the sift's summary, whose `remaining: 0` means
//! "no item of this page is left" and was read as "that was the whole search":
//! in kbench's `mail.currently_due` (2026-12-30) the planner sifted one page of
//! 50 invoices, kept three and answered from them. So the summary names the
//! next page itself, as the call that fetches it.

use serde_json::{json, Value};

use crate::cassandra::types::PlannedStep;

/// The key a tool's result holds the next page's token in, and the parameter
/// the same call takes it back in. The mail worker's words
/// (`docs/workers/mail.md`), today the only tool that pages a list.
const NEXT_CURSOR: &str = "next_cursor";
const CURSOR: &str = "cursor";

/// The call that fetches the page after `result`, which `step` returned:
/// `step`'s own call with the result's `next_cursor` as its `cursor`. Every
/// other parameter is kept, because a cursor does not hold the query or the
/// filters: without them the next page would be of another search. `None` when
/// the result names no next page (no `next_cursor`, `null` or empty), or the
/// call's parameters are not an object to put a cursor in.
pub(super) fn next_page(result: &Value, step: &PlannedStep) -> Option<Value> {
    let cursor = result.get(NEXT_CURSOR)?.as_str().filter(|c| !c.is_empty())?;
    let mut parameters = step.parameters.as_object()?.clone();
    parameters.insert(CURSOR.into(), json!(cursor));
    Some(json!({"tool": step.tool, "method": step.method, "parameters": parameters}))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cassandra::types::DataClass;

    fn step(parameters: Value) -> PlannedStep {
        PlannedStep {
            tool: "mail".into(),
            method: "mail.search".into(),
            parameters,
            returns: String::new(),
            done_when: String::new(),
            classification: DataClass::Personal,
        }
    }

    #[test]
    fn the_next_page_is_the_same_call_with_the_new_cursor() {
        let asked = json!({"query": "invoice", "filters": {"from_me": false}, "limit": 50});
        let next = next_page(&json!({"results": [], "next_cursor": "c2"}), &step(asked));
        let parameters = json!({"query": "invoice", "filters": {"from_me": false}, "limit": 50, "cursor": "c2"});
        assert_eq!(next, Some(json!({"tool": "mail", "method": "mail.search", "parameters": parameters})));
    }

    /// Page 2 was itself asked for with a cursor: page 3's takes its place.
    #[test]
    fn a_later_pages_cursor_replaces_the_earlier_one() {
        let next = next_page(&json!({"next_cursor": "c3"}), &step(json!({"query": "invoice", "cursor": "c2"}))).unwrap();
        assert_eq!(next["parameters"], json!({"query": "invoice", "cursor": "c3"}));
    }

    #[test]
    fn a_result_that_names_no_next_page_has_none() {
        for result in [json!({"results": []}), json!({"next_cursor": null}), json!({"next_cursor": ""}), json!({"next_cursor": 7}), json!([1])] {
            assert_eq!(next_page(&result, &step(json!({"query": "invoice"}))), None, "{result}");
        }
    }

    #[test]
    fn a_call_without_an_object_of_parameters_has_none() {
        assert_eq!(next_page(&json!({"next_cursor": "c2"}), &step(Value::Null)), None);
    }
}
