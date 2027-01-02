//! A routine turn asks the model for the effort the operator named
//! (`KASTELLAN_LLM_ROUTINE_EFFORT`, issue 1172), through the whole loop.
//! Runs on the cluster `super::tests::the_notebook_loop` brings up.

use kastellan_llm_router::{ReasoningEffort, ThinkingPolicy};
use serde_json::{json, Value};

use super::ANSWER_DIRECTIVE;
use crate::scheduler::notebook::test_harness::*;

/// With an effort named, every routine turn carries it, and no other turn
/// does: the plan and the replan think as they did, a re-ask is still told
/// not to think, and so is the forced answer.
pub(super) async fn a_routine_turn_asks_for_the_operators_effort(pool: &sqlx::PgPool) {
    use ThinkingPolicy::*;
    let low = Effort(ReasoningEffort::Low);

    // Plan, routine, replan after a failed call, routine with the answer.
    let mut script = Script::new(&[
        json!({"steps": steps(&[1, 2, 3]), "call": call(1, "a")}),
        json!({"tick": tick(1, "f1"), "call": call(2, "fail")}),
        json!({"steps": steps(&[3]), "call": call(3, "c")}),
        json!({"tick": tick(3, "f3"), "answer": {"body": "the answer"}}),
    ]);
    script.routine_effort = Some(ReasoningEffort::Low);
    let r = run(pool, &script, new_task(pool, 5).await).await;
    assert_eq!(body(&r.result), "the answer", "a turn that thought a little is not rewritten");
    assert_eq!(*script.thinking.lock().unwrap(), [Allow, low, Allow, low]);

    // A routine turn that thought until `max_tokens` all the same is asked
    // again without thinking, as before (#1047), and its row says it thought.
    let mut script = Script::raw(&[
        json!({"steps": steps(&[1, 2]), "call": call(1, "a")}).to_string(),
        RUNAWAY.into(),
        json!({"tick": tick(1, "invoice A"), "answer": {"body": "A"}}).to_string(),
    ]);
    script.routine_effort = Some(ReasoningEffort::Low);
    let r = run(pool, &script, new_task(pool, 5).await).await;
    assert_eq!(body(&r.result), "A");
    assert_eq!(*script.thinking.lock().unwrap(), [Allow, low, Suppress]);
    let failed = rows(pool, r.task_id, "agent", "plan.formulate_failed").await;
    assert_eq!(failed.len(), 1, "{failed:?}");
    assert_eq!(failed[0]["thinking"], true, "{failed:?}");

    // The forced answer never thinks, whatever effort routine turns have.
    let mut script = Script::new(&[
        json!({"steps": steps(&[1, 2]), "call": call(1, "a")}),
        json!({"tick": tick(1, "invoice A"), "call": call(2, "b")}),
        json!({"tick": tick(2, "invoice B"), "answer": {"body": "A and B"}}),
    ]);
    script.routine_effort = Some(ReasoningEffort::Low);
    // max_plans 1 → 2 turns; turn 3 is the forced answer.
    let r = run(pool, &script, new_task(pool, 1).await).await;
    assert_eq!(body(&r.result), "A and B");
    assert_eq!(*script.thinking.lock().unwrap(), [Allow, low, Suppress]);
    let last: Value = serde_json::from_str(script.messages().last().unwrap()).unwrap();
    assert_eq!(last["turn_budget"], json!({"directive": ANSWER_DIRECTIVE}));

    // No effort named: a routine turn is left to the router, as it always was.
    let script = Script::new(&[
        json!({"steps": steps(&[1]), "call": call(1, "a")}),
        json!({"tick": tick(1, "f"), "answer": {"body": "first"}}),
    ]);
    let r = run(pool, &script, new_task(pool, 5).await).await;
    assert_eq!(body(&r.result), "first");
    assert_eq!(*script.thinking.lock().unwrap(), [Allow, RouterDefault]);
}
