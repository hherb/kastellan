//! The notebook test harness's scripted reviewers and tools: a reviewer
//! that records what it was shown, one that gives a fixed verdict, and the
//! tools a scripted plan calls. Moved out of `test_harness.rs` unchanged to
//! keep it under the size cap.

use std::sync::Mutex;

use async_trait::async_trait;
use serde_json::{json, Value};

use crate::cassandra::review::{ReviewStage, ReviewStageContext};
use crate::cassandra::types::{Plan, PlannedStep, Verdict};
use crate::scheduler::inner_loop::{StepDispatcher, StepOutcome};

/// Approves everything except a step whose tool is `forbidden` (blocked) or
/// `esc` (escalated), or that fetches the page its `forbid` or `escalate`
/// parameter names by cursor (one page of a [`Tools`] search), and records the instruction it was shown and the
/// steps' methods for each plan.
#[derive(Default)]
pub(crate) struct RecordingReview {
    pub(crate) instructions: Mutex<Vec<String>>,
    pub(crate) plans: Mutex<Vec<Vec<String>>>,
}

#[async_trait]
impl ReviewStage for RecordingReview {
    fn name(&self) -> &str {
        "recording"
    }

    async fn review(&self, plan: &Plan, ctx: &ReviewStageContext<'_>) -> Verdict {
        self.instructions.lock().unwrap().push(ctx.instruction.to_string());
        self.plans.lock().unwrap().push(plan.steps.iter().map(|s| s.method.clone()).collect());
        let page_named = |k: &str| plan.steps.iter().any(|s| s.parameters.get(k).is_some_and(|c| Some(c) == s.parameters.get("cursor")));
        if plan.steps.iter().any(|s| s.tool == "forbidden") || page_named("forbid") {
            Verdict::Block("forbidden tool".into())
        } else if plan.steps.iter().any(|s| s.tool == "esc") || page_named("escalate") {
            Verdict::Escalate("needs a human".into(), crate::cassandra::types::Severity::Medium)
        } else {
            Verdict::Approve
        }
    }
}

/// Gives every plan the same verdict.
pub(crate) struct FixedVerdict(pub(crate) Verdict);

#[async_trait]
impl ReviewStage for FixedVerdict {
    fn name(&self) -> &str {
        "fixed"
    }

    async fn review(&self, _plan: &Plan, _ctx: &ReviewStageContext<'_>) -> Verdict {
        self.0.clone()
    }
}

/// A step whose method is `fail` fails; a call with a `hits` parameter
/// returns them as `{"results": hits}` (a search, for `sift`), with its `more`
/// as `next_cursor` when it has one (a page of a longer search) — stashed in
/// a real handoff cache, the planner seeing its placeholder, when the call
/// also says `"stash": true`, or names its own `cursor` there (so that of two
/// pages, whose calls differ in the cursor only, one is stashed); a call with
/// `pages` is a search of several: it returns the one its `cursor` names
/// (`""` without one), whole and stashed like one with `hits`, and fails when
/// that is no object; a call with `"purge": true` drops the task's
/// stash, as a suspend does; a read of `{"id": "bad"}` fails, a read of any
/// other `id` returns `text of <id>` (stashed, past 2 KiB of filler, when it
/// also says `"stash": true`; `"stash": "gone"` then drops the task's stash,
/// as an eviction does); a `python-exec` call exits 0, as a clean run of
/// its `code` would, printing the `params` it was given; every other call
/// returns its own name.
#[derive(Default)]
pub(crate) struct Tools {
    pub(crate) dispatched: Mutex<Vec<String>>,
    pub(crate) handoff: crate::handoff::HandoffCache,
}

/// The result of a scripted search with `parameters` (`hits` or `pages`, see
/// [`Tools`]); `Some(None)`: it names a page that is not there. `None`: the
/// call is no search.
fn search_result(parameters: &Value) -> Option<Option<Value>> {
    if let Some(pages) = parameters.get("pages") {
        let cursor = parameters.get("cursor").and_then(Value::as_str).unwrap_or_default();
        return Some(pages.get(cursor).filter(|p| p.is_object()).cloned());
    }
    let mut result = json!({"results": parameters.get("hits")?});
    if let Some(cursor) = parameters.get("more") {
        result["next_cursor"] = cursor.clone();
    }
    Some(Some(result))
}

#[async_trait]
impl StepDispatcher for Tools {
    /// The tools a pinned skill may name (the invoke path's live re-check);
    /// `forbidden` too, so a skill over it expands and review then blocks it.
    fn known_tools(&self) -> std::collections::BTreeSet<String> {
        ["mail".to_string(), "forbidden".to_string()].into()
    }

    /// `<m>-bare` stands for a method written without its namespace: it
    /// completes to `<m>`, as the registry completes `get_message`.
    fn qualify_method(&self, _tool: &str, method: &str) -> Option<String> {
        method.strip_suffix("-bare").map(str::to_string)
    }

    fn stashed(&self, task_id: i64, r: &crate::handoff::HandoffRef) -> Option<Value> {
        self.handoff.whole(task_id, r)
    }

    async fn dispatch_step(&self, task_id: i64, step: &PlannedStep) -> StepOutcome {
        self.dispatched.lock().unwrap().push(step.method.clone());
        if step.method == "fail" || step.parameters.get("id") == Some(&json!("bad")) {
            StepOutcome::Err { code: "POLICY_DENIED".into(), detail: "not allowed".into() }
        } else if step.parameters.get("purge") == Some(&json!(true)) {
            self.handoff.purge_task(task_id);
            StepOutcome::Ok(json!({"result": "purged"}))
        } else if let Some(found) = search_result(&step.parameters) {
            let Some(result) = found else {
                return StepOutcome::Err { code: "UPSTREAM_UNAVAILABLE".into(), detail: "no such page".into() };
            };
            let stash = step.parameters.get("stash");
            match stash == Some(&json!(true)) || stash.is_some_and(|s| Some(s) == step.parameters.get("cursor")) {
                true => StepOutcome::Ok(self.handoff.stash_if_oversized(task_id, &result, 0).expect("cap 0").placeholder),
                false => StepOutcome::Ok(result),
            }
        } else if let Some(id) = step.parameters.get("id") {
            let text = format!("text of {}", id.as_str().unwrap_or_default());
            let Some(stash) = step.parameters.get("stash") else {
                return StepOutcome::Ok(json!({"text": text}));
            };
            // A long read, stashed: its text sits past the placeholder's 1 KiB head.
            let long = json!({"text": format!("{} {text}", "filler ".repeat(300))});
            let placeholder = self.handoff.stash_if_oversized(task_id, &long, 0).expect("cap 0").placeholder;
            if stash == &json!("gone") {
                // Evicted before the sift reads it back.
                self.handoff.purge_task(task_id);
            }
            StepOutcome::Ok(placeholder)
        } else if step.tool == crate::memory::l3py_invoke::PY_EXEC_TOOL {
            let stdout = step.parameters.get("params").map_or(String::new(), |p| format!("{p}\n"));
            StepOutcome::Ok(json!({"exit_code": 0, "stdout": stdout, "stderr": ""}))
        } else {
            StepOutcome::Ok(json!({"result": format!("output of {}", step.method)}))
        }
    }
}
