//! The agent-raised plan features on the notebook loop (#996: ported from
//! the classic loop before it was retired, #993). The reply carries each one
//! on its `answer` (or `call`); the shared `execute::review_and_dispatch`
//! acts on it exactly as on a classic plan. Each runs on the cluster
//! `super::tests::the_notebook_loop` brings up.

use serde_json::json;

use crate::scheduler::notebook::test_harness::*;

const INSIGHT: &str = "mail.search needs a date range or it pages the whole archive";

/// A completed answer's `l1_insight` reaches `terminal_l1_insight` (the field
/// the runner promotes to L1 from) and its `plan.formulate` row.
pub(super) async fn an_answers_l1_insight_reaches_the_runner(pool: &sqlx::PgPool) {
    let script = Script::new(&[
        json!({"steps": steps(&[1]), "call": call(1, "a")}),
        json!({"tick": tick(1, "invoice A"), "answer": {"body": "A", "l1_insight": INSIGHT}}),
    ]);
    let r = run(pool, &script, new_task(pool, 3).await).await;
    assert_eq!(body(&r.result), "A");
    assert_eq!(r.result.terminal_l1_insight.as_deref(), Some(INSIGHT));
    let formulated = rows(pool, r.task_id, "agent", "plan.formulate").await;
    assert_eq!(formulated.last().unwrap()["l1_insight"], INSIGHT, "{formulated:#?}");
}

/// A refused answer ends the task `Refused`, so its insight is dropped, as on
/// a classic plan: only a completed task teaches a lesson.
pub(super) async fn a_refused_answers_l1_insight_is_dropped(pool: &sqlx::PgPool) {
    let refused = json!({"principle": 1, "reason": "physical_harm"});
    let script = Script::new(&[json!({"steps": steps(&[1]), "answer": {"body": "no", "refused": refused, "l1_insight": INSIGHT}})]);
    let r = run(pool, &script, new_task(pool, 3).await).await;
    assert_eq!(r.result.outcome.final_state(), Some("refused"), "{:?}", r.result.outcome);
    assert_eq!(r.result.terminal_l1_insight, None);
}

/// An answer set aside on a routine turn is written again on a thinking turn:
/// the insight is the rewritten answer's, never the discarded one's.
pub(super) async fn a_rewritten_answer_keeps_only_its_own_insight(pool: &sqlx::PgPool) {
    let mut script = Script::new(&[
        json!({"steps": steps(&[1]), "call": call(1, "a")}),
        json!({"tick": tick(1, "invoice A"), "answer": {"body": "draft", "l1_insight": "the draft's lesson"}}),
        json!({"answer": {"body": "A", "l1_insight": INSIGHT}}),
    ]);
    script.thinks = false;
    let r = run(pool, &script, new_task(pool, 3).await).await;
    assert_eq!(body(&r.result), "A");
    assert_eq!(r.result.terminal_l1_insight.as_deref(), Some(INSIGHT));

    // A rewrite with no lesson of its own does not inherit the draft's.
    let mut script = Script::new(&[
        json!({"steps": steps(&[1]), "call": call(1, "a")}),
        json!({"tick": tick(1, "invoice A"), "answer": {"body": "draft", "l1_insight": "the draft's lesson"}}),
        json!({"answer": {"body": "A"}}),
    ]);
    script.thinks = false;
    let r = run(pool, &script, new_task(pool, 3).await).await;
    assert_eq!(body(&r.result), "A");
    assert_eq!(r.result.terminal_l1_insight, None);
}

/// A skill over the `call` this test task makes (`mail`'s `"a"`).
fn skill() -> serde_json::Value {
    json!({
        "name": "list_invoices",
        "description": "List the invoices matching a query",
        "parameters": [{"name": "q", "description": "the search"}],
        "steps": [{"tool": "mail", "method": "a", "parameters": {"q": "{{q}}"}}],
    })
}

/// A completed answer's `l3_skill`, after a call was dispatched, reaches
/// `terminal_l3_skill`, which the runner crystallises from, and its
/// `plan.formulate` row.
pub(super) async fn an_answers_l3_skill_reaches_the_runner(pool: &sqlx::PgPool) {
    let script = Script::new(&[
        json!({"steps": steps(&[1]), "call": call(1, "a")}),
        json!({"tick": tick(1, "invoice A"), "answer": {"body": "A", "l3_skill": skill()}}),
    ]);
    let r = run(pool, &script, new_task(pool, 3).await).await;
    assert_eq!(body(&r.result), "A");
    assert_eq!(r.result.terminal_l3_skill.map(|s| s.name).as_deref(), Some("list_invoices"));
    let formulated = rows(pool, r.task_id, "agent", "plan.formulate").await;
    assert_eq!(formulated.last().unwrap()["l3_skill"]["name"], "list_invoices", "{formulated:#?}");
}

/// The forced answer is a wrap-up under the turn cap, not a procedure shown
/// to work, so its skill is dropped (`execute`'s `synth_turn` gate).
pub(super) async fn a_forced_answers_l3_skill_is_dropped(pool: &sqlx::PgPool) {
    let script = Script::new(&[
        json!({"steps": steps(&[1, 2, 3]), "call": call(1, "a")}),
        json!({"tick": tick(1, "f"), "call": call(2, "b")}),
        json!({"tick": tick(2, "g"), "answer": {"body": "f and g", "l3_skill": skill()}}),
    ]);
    // max_plans 1 → 2 turns; turn 3 is the forced answer.
    let r = run(pool, &script, new_task(pool, 1).await).await;
    assert_eq!(body(&r.result), "f and g");
    assert_eq!(r.result.terminal_l3_skill, None);
}

/// A Python skill's code.
const PY_CODE: &str = "print(sum([1, 2]))\n";

/// A Python skill over [`PY_CODE`]. It is kept only when a `python-exec`
/// call ran that code and exited 0 (#1004): [`python_call`] does.
fn python_skill() -> serde_json::Value {
    json!({"name": "sum_ints", "description": "Sum the integers", "code": PY_CODE})
}

/// Step `step`'s `python-exec` call of `code`.
fn python_call(step: u32, code: &str) -> serde_json::Value {
    let mut c = call(step, "python.exec");
    c["tool"] = json!("python-exec");
    c["parameters"] = json!({"code": code});
    c
}

/// A completed answer's `python_skill`, after `python-exec` ran its code,
/// reaches `terminal_python_skill`, which the runner crystallises from, and
/// its `plan.formulate` row. The notebook twin of the classic
/// `inner_loop/tests.rs::terminal_python_skill_captured_under_grounding_gate`.
pub(super) async fn an_answers_python_skill_reaches_the_runner(pool: &sqlx::PgPool) {
    let script = Script::new(&[
        json!({"steps": steps(&[1]), "call": python_call(1, PY_CODE)}),
        json!({"tick": tick(1, "invoice A"), "answer": {"body": "A", "python_skill": python_skill()}}),
    ]);
    let r = run(pool, &script, new_task(pool, 3).await).await;
    assert_eq!(body(&r.result), "A");
    assert_eq!(r.result.terminal_python_skill.map(|s| s.name).as_deref(), Some("sum_ints"));
    let formulated = rows(pool, r.task_id, "agent", "plan.formulate").await;
    // No compact top-level key as `l3_skill` has: the row's whole `plan` carries it.
    assert_eq!(formulated.last().unwrap()["plan"]["python_skill"]["name"], "sum_ints", "{formulated:#?}");
}

/// The grounding gate: an answer on the first turn made no call, so its
/// Python skill is dropped; so is one whose code no call ran (#1004: a
/// `mail` call, or `python-exec` running other code), and a forced
/// answer's (`synth_turn`).
pub(super) async fn an_ungrounded_or_forced_python_skill_is_dropped(pool: &sqlx::PgPool) {
    let script = Script::new(&[json!({"steps": steps(&[1]), "answer": {"body": "A", "python_skill": python_skill()}})]);
    let r = run(pool, &script, new_task(pool, 3).await).await;
    assert_eq!(body(&r.result), "A");
    assert_eq!(r.result.terminal_python_skill, None);

    for first in [call(1, "a"), python_call(1, "print(3)\n")] {
        let script = Script::new(&[
            json!({"steps": steps(&[1]), "call": first}),
            json!({"tick": tick(1, "3"), "answer": {"body": "A", "python_skill": python_skill()}}),
        ]);
        let r = run(pool, &script, new_task(pool, 3).await).await;
        assert_eq!(body(&r.result), "A");
        assert_eq!(r.tools.dispatched.lock().unwrap().len(), 1, "the call ran");
        assert_eq!(r.result.terminal_python_skill, None, "its code never ran");
    }

    let script = Script::new(&[
        json!({"steps": steps(&[1, 2, 3]), "call": call(1, "a")}),
        json!({"tick": tick(1, "f"), "call": call(2, "b")}),
        json!({"tick": tick(2, "g"), "answer": {"body": "f and g", "python_skill": python_skill()}}),
    ]);
    // max_plans 1 → 2 turns; turn 3 is the forced answer.
    let r = run(pool, &script, new_task(pool, 1).await).await;
    assert_eq!(body(&r.result), "f and g");
    assert_eq!(r.result.terminal_python_skill, None);
}

/// `call(1, "a")` with a `floor_request` and its own `classification`.
fn raising_call(class: &str) -> serde_json::Value {
    let mut c = call(1, "a");
    c["floor_request"] = json!("ClinicalConfidential");
    c["classification"] = json!(class);
    c
}

/// A call's `floor_request` raises the task floor before review (the
/// notebook twin of the classic `agent_floor_request_higher_than_producer_
/// elevates_ctx`): its `plan.formulate` row, and the answer's after it, carry
/// the raised floor and `agent_raised`; the answer's ceiling covers it.
pub(super) async fn a_calls_floor_request_raises_the_task_floor(pool: &sqlx::PgPool) {
    let script = Script::new(&[
        json!({"steps": steps(&[1]), "call": raising_call("ClinicalConfidential")}),
        json!({"tick": tick(1, "invoice A"), "answer": {"body": "A"}}),
    ]);
    let r = run_policed(pool, &script, new_task(pool, 3).await).await;
    assert_eq!(body(&r.result), "A");
    assert_eq!(*r.tools.dispatched.lock().unwrap(), ["a"]);
    let formulated = rows(pool, r.task_id, "agent", "plan.formulate").await;
    assert_eq!(formulated.len(), 2, "{formulated:#?}");
    for row in &formulated {
        assert_eq!(row["classification_floor"], "ClinicalConfidential", "{row:#?}");
        assert_eq!(row["classification_floor_source"], "agent_raised", "{row:#?}");
        // The notebook always declares a ceiling (the classic
        // `a_declared_data_ceiling_is_audited_as_declared`'s twin).
        assert_eq!(row["data_ceiling_source"], "declared", "{row:#?}");
    }
    assert_eq!(last_ceiling(pool, r.task_id).await, "ClinicalConfidential");
    assert!(script.messages()[1].contains(r#""classification_floor":"ClinicalConfidential""#), "the render shows it");
}

/// The classic `agent_floor_raise_chain_blocks_low_classification_step` on
/// the notebook: a call that raises the floor but classifies itself below it
/// is blocked by I2 under the real `DeterministicPolicy`, and never runs.
pub(super) async fn a_call_below_its_raised_floor_is_blocked(pool: &sqlx::PgPool) {
    let script = Script::new(&[
        json!({"steps": steps(&[1]), "call": raising_call("Personal")}),
        json!({"answer": {"body": "blocked"}}),
    ]);
    let r = run_policed(pool, &script, new_task(pool, 3).await).await;
    assert_eq!(body(&r.result), "blocked");
    assert!(r.tools.dispatched.lock().unwrap().is_empty(), "a blocked call is not dispatched");
    let formulated = rows(pool, r.task_id, "agent", "plan.formulate").await;
    assert_eq!(formulated.len(), 2, "{formulated:#?}");
    // The block keeps the raise: the answer after it is reviewed at it.
    for row in &formulated {
        assert_eq!(row["classification_floor"], "ClinicalConfidential", "{row:#?}");
        assert_eq!(row["classification_floor_source"], "agent_raised", "{row:#?}");
    }
    assert_eq!(last_ceiling(pool, r.task_id).await, "ClinicalConfidential");
    let next = &script.messages()[1];
    assert!(next.contains("step_classification_below_floor"), "the block is shown back: {next}");
}

/// A repeated call is not dispatched (#922), but its `floor_request` still
/// raises the floor: the raise only tightens review, and dropping it would
/// let the answer go out below the class the agent declared.
pub(super) async fn a_repeated_calls_floor_request_still_raises_the_floor(pool: &sqlx::PgPool) {
    let script = Script::new(&[
        json!({"steps": steps(&[1]), "call": call(1, "a")}),
        json!({"call": raising_call("ClinicalConfidential")}),
        json!({"tick": tick(1, "invoice A"), "answer": {"body": "A"}}),
    ]);
    let r = run_policed(pool, &script, new_task(pool, 3).await).await;
    assert_eq!(body(&r.result), "A");
    assert_eq!(*r.tools.dispatched.lock().unwrap(), ["a"], "the repeat never ran");
    let formulated = rows(pool, r.task_id, "agent", "plan.formulate").await;
    let answer = formulated.last().unwrap();
    assert_eq!(answer["classification_floor"], "ClinicalConfidential", "{formulated:#?}");
    assert_eq!(answer["classification_floor_source"], "agent_raised", "{formulated:#?}");
    assert_eq!(last_ceiling(pool, r.task_id).await, "ClinicalConfidential");
}

/// A pinned Python skill sent `args` (a templated skill's input) is refused
/// through the real invoke path, with the reason shown back, instead of
/// running with the `args` dropped (issue 1010).
pub(super) async fn a_python_skill_sent_args_is_refused(pool: &sqlx::PgPool) {
    use kastellan_db::memories::{insert_memory_at_layer, set_skill_trust, MemoryLayer};
    let python = crate::cassandra::types::PythonSkillCandidate {
        name: "py_with_args".into(),
        description: "d".into(),
        code: "print('hi')\n".into(),
    };
    let sha = crate::memory::l3py_crystallise::compute_python_sha256(&python);
    let metadata = json!({"kind": "python", "python": python, "trust": "pinned", "body_sha256": sha});
    let memory_id = insert_memory_at_layer(pool, "d", &metadata, None, MemoryLayer::Skill).await.unwrap();
    set_skill_trust(pool, memory_id, "pinned").await.unwrap();
    let script = Script::new(&[
        json!({"steps": steps(&[1]), "call": invoke_call("py_with_args", "invoices")}),
        json!({"answer": {"body": "replanned"}}),
    ]);
    let r = run(pool, &script, new_task(pool, 3).await).await;
    assert_eq!(body(&r.result), "replanned");
    assert!(r.tools.dispatched.lock().unwrap().is_empty(), "a refused invoke runs nothing");
    let rejected = invoke_rows(pool, "l3.invoke_rejected", "py_with_args").await;
    assert_eq!(rejected.len(), 1, "{rejected:#?}");
    assert_eq!(rejected[0]["memory_id"], memory_id, "the refusal names the loaded row");
    let next = &script.messages()[1];
    assert!(next.contains("is a Python skill and takes no `args` (sent: q)"), "the reason is shown back: {next}");
}

/// Pin a two-step skill over the harness's `mail` calls — `"a"`, then a read
/// of `{"id": q}` (which fails for `q` = `"bad"`) — as an operator would; its
/// id.
async fn seed_pinned_skill(pool: &sqlx::PgPool, name: &str) -> i64 {
    seed_pinned_skill_on(pool, name, "mail").await
}

/// [`seed_pinned_skill`] with its steps naming `tool` (the harness's
/// dispatcher knows only `mail`).
async fn seed_pinned_skill_on(pool: &sqlx::PgPool, name: &str, tool: &str) -> i64 {
    use kastellan_db::memories::{insert_memory_at_layer, set_skill_trust, MemoryLayer};
    let template = json!({
        "name": name, "description": "d",
        "parameters": [{"name": "q", "description": "the search"}],
        "steps": [{"tool": tool, "method": "a", "parameters": {"q": "{{q}}"}},
                  {"tool": tool, "method": "b", "parameters": {"id": "{{q}}"}}],
    });
    let metadata = json!({"template": template, "trust": "pinned", "body_sha256": "deadbeef"});
    let id = insert_memory_at_layer(pool, "skill body", &metadata, None, MemoryLayer::Skill).await.unwrap();
    set_skill_trust(pool, id, "pinned").await.unwrap();
    id
}

/// A call for step 1 that runs the skill `name` with `q`.
fn invoke_call(name: &str, q: &str) -> serde_json::Value {
    json!({"step": 1, "invoke_skill": {"name": name, "args": {"q": q}},
           "returns": "r", "done_when": "d", "classification": "Personal"})
}

/// The `scheduler / <action>` rows naming skill `name` (they carry no task id).
async fn invoke_rows(pool: &sqlx::PgPool, action: &str, name: &str) -> Vec<serde_json::Value> {
    sqlx::query_scalar(
        "SELECT payload FROM audit_log WHERE actor = 'scheduler' AND action = $1 \
         AND payload->>'skill_name' = $2 ORDER BY id",
    )
    .bind(action)
    .bind(name)
    .fetch_all(pool)
    .await
    .unwrap()
}

/// #956: an invoked skill's tick carries the class its steps ran at — the
/// raised floor they are stamped with — not the call's declared `Personal`.
pub(super) async fn an_invoked_skills_tick_carries_its_steps_class(pool: &sqlx::PgPool) {
    seed_pinned_skill(pool, "fetch_raised").await;
    let mut call = invoke_call("fetch_raised", "invoices");
    call["floor_request"] = json!("ClinicalConfidential");
    let script = Script::new(&[
        json!({"steps": steps(&[1]), "call": call}),
        json!({"tick": tick(1, "invoices A and B"), "answer": {"body": "A and B"}}),
    ]);
    let r = run(pool, &script, new_task(pool, 3).await).await;
    assert_eq!(*r.tools.dispatched.lock().unwrap(), ["a", "b"]);
    let ticks: Vec<serde_json::Value> = kastellan_db::notebook::entries(pool, r.task_id, 0)
        .await
        .unwrap()
        .into_iter()
        .filter(|e| e.kind == kastellan_db::notebook::EntryKind::Tick)
        .map(|e| e.payload)
        .collect();
    assert_eq!(ticks.len(), 1, "{ticks:?}");
    assert_eq!(ticks[0]["classification"], "ClinicalConfidential", "{ticks:?}");
}

/// #1011: an invoke review blocks ran nothing, so it does not cost the
/// answer its skill: the call after it is what grounds the skill.
pub(super) async fn a_blocked_invoke_leaves_the_answers_skill(pool: &sqlx::PgPool) {
    seed_pinned_skill_on(pool, "fetch_forbidden", "forbidden").await;
    let script = Script::new(&[
        // The block fails step 1, so the call that grounds the skill is step 2's.
        json!({"steps": steps(&[1, 2]), "call": invoke_call("fetch_forbidden", "invoices")}),
        json!({"call": call(2, "a")}),
        json!({"tick": tick(2, "invoice A"), "answer": {"body": "A", "l3_skill": skill()}}),
    ]);
    let r = run(pool, &script, new_task(pool, 3).await).await;
    assert_eq!(body(&r.result), "A");
    assert_eq!(r.review.plans.lock().unwrap()[0], ["a", "b"], "the skill expanded, then review blocked it");
    assert_eq!(*r.tools.dispatched.lock().unwrap(), ["a"], "the blocked invoke ran nothing");
    let next = &script.messages()[1];
    assert!(next.contains("forbidden tool"), "the block is shown back: {next}");
    assert_eq!(r.result.terminal_l3_skill.map(|s| s.name).as_deref(), Some("list_invoices"));
}

/// Issue 1006: a run resumed after an ask that answers on its first turn
/// has its skills (templated and Python) grounded by the calls made before
/// the pause (the Python one by its `python-exec` run, #1004); a skill
/// invoked before the pause still bars them (#1011).
pub(super) async fn a_resumed_answers_skill_counts_the_calls_before_the_pause(pool: &sqlx::PgPool) {
    use crate::scheduler::inner_loop::execute::tests::{python_ran, restored};
    use crate::scheduler::inner_loop::StepOutcome;
    for (invoked, kept, kept_py) in [(false, Some("list_invoices"), Some("sum_ints")), (true, None, None)] {
        let mut ctx = new_task(pool, 3).await;
        let ran = python_ran(PY_CODE, StepOutcome::Ok(json!({"exit_code": 0})));
        ctx.plans = vec![restored("mail", invoked), ran];
        let answer = json!({"body": "A", "l3_skill": skill(), "python_skill": python_skill()});
        let script = Script::new(&[json!({"steps": steps(&[1]), "answer": answer})]);
        let r = run(pool, &script, ctx).await;
        assert_eq!(body(&r.result), "A", "invoked: {invoked}");
        assert!(r.tools.dispatched.lock().unwrap().is_empty(), "this run made no call");
        assert_eq!(r.result.terminal_l3_skill.map(|s| s.name).as_deref(), kept, "invoked: {invoked}");
        assert_eq!(r.result.terminal_python_skill.map(|s| s.name).as_deref(), kept_py, "invoked: {invoked}");
    }
}

/// A call's `invoke_skill` runs the pinned skill's steps (the notebook twin
/// of the classic `agent_invoke_pinned_skill_expands_and_dispatches`): the
/// reviewer sees the concrete steps, the next turn sees every step's result,
/// and the lifecycle is audited. The answer's `l3_skill` is then dropped
/// (`invoke_driven_task_suppresses_recrystallisation`'s twin): a task that
/// ran a skill never crystallises one.
pub(super) async fn an_invoked_skill_runs_its_steps(pool: &sqlx::PgPool) {
    let memory_id = seed_pinned_skill(pool, "fetch_invoices").await;
    let script = Script::new(&[
        json!({"steps": steps(&[1]), "call": invoke_call("fetch_invoices", "invoices")}),
        json!({"tick": tick(1, "invoices A and B"), "answer": {"body": "A and B", "l3_skill": skill()}}),
    ]);
    let r = run(pool, &script, new_task(pool, 3).await).await;
    assert_eq!(body(&r.result), "A and B");
    assert_eq!(*r.tools.dispatched.lock().unwrap(), ["a", "b"]);
    assert_eq!(r.review.plans.lock().unwrap()[0], ["a", "b"], "reviewed as the skill's steps");
    let next = &script.messages()[1];
    assert!(next.contains("output of a") && next.contains("text of invoices"), "every step's result is shown: {next}");
    assert_eq!(r.result.terminal_l3_skill, None, "an invoke-driven task never re-crystallises");
    let invoked = invoke_rows(pool, "l3.invoked", "fetch_invoices").await;
    assert_eq!(invoked.len(), 1, "{invoked:#?}");
    assert_eq!(invoked[0]["memory_id"], memory_id);
    let outcome = invoke_rows(pool, "l3.invoke_outcome", "fetch_invoices").await;
    assert_eq!(outcome.len(), 1, "{outcome:#?}");
    assert_eq!(outcome[0]["steps_executed"], 2, "{outcome:#?}");

    // A later step that fails fails the call's step, though the first ran:
    // the next turn replans from it.
    let script = Script::new(&[
        json!({"steps": steps(&[1]), "call": invoke_call("fetch_invoices", "bad")}),
        json!({"answer": {"body": "the read failed"}}),
    ]);
    let r = run(pool, &script, new_task(pool, 3).await).await;
    assert_eq!(body(&r.result), "the read failed");
    assert_eq!(*r.tools.dispatched.lock().unwrap(), ["a", "b"]);
    assert!(kinds(pool, r.task_id).await.contains(&kastellan_db::notebook::EntryKind::FailedStep));
    let next = &script.messages()[1];
    assert!(next.contains("last_failure") && next.contains("output of a"), "the step that ran is shown too: {next}");

    // The same skill with the same args again is a repeat: not run, and the
    // next turn is told why.
    seed_pinned_skill(pool, "fetch_twice").await;
    let script = Script::new(&[
        json!({"steps": steps(&[1]), "call": invoke_call("fetch_twice", "invoices")}),
        json!({"call": invoke_call("fetch_twice", "invoices")}),
        json!({"tick": tick(1, "invoices A and B"), "answer": {"body": "A and B"}}),
    ]);
    let r = run(pool, &script, new_task(pool, 3).await).await;
    assert_eq!(body(&r.result), "A and B");
    assert_eq!(*r.tools.dispatched.lock().unwrap(), ["a", "b"], "the repeat never ran");
    assert!(script.messages()[2].contains("repeated call"), "{}", script.messages()[2]);
}

/// A skill that is not pinned (here: none of that name) is refused before
/// review (`agent_invoke_unknown_skill_refuses_then_replans`'s twin): nothing
/// runs, the refusal is audited and shown back, the step fails, and the next
/// turn replans.
pub(super) async fn an_unknown_skill_is_refused_and_the_next_turn_replans(pool: &sqlx::PgPool) {
    let script = Script::new(&[
        json!({"steps": steps(&[1]), "call": invoke_call("no_such_skill", "invoices")}),
        json!({"answer": {"body": "no skill to run"}}),
    ]);
    let r = run(pool, &script, new_task(pool, 3).await).await;
    assert_eq!(body(&r.result), "no skill to run");
    assert!(r.tools.dispatched.lock().unwrap().is_empty(), "a refused invoke runs nothing");
    assert!(r.review.plans.lock().unwrap().iter().all(|p| p.is_empty()), "never reviewed as steps");
    assert_eq!(invoke_rows(pool, "l3.invoke_rejected", "no_such_skill").await.len(), 1);
    let next = &script.messages()[1];
    assert!(next.contains("invoke_rejected"), "the refusal is shown back: {next}");
    assert_eq!(failed_codes(pool, r.task_id).await, ["INVOKE_REJECTED"]);

    // A PINNED skill whose tool is no longer registered is refused at expand
    // time too (`agent_invoke_pinned_skill_with_unregistered_tool_refuses`'s
    // twin): the live re-check, after a row WAS loaded, so the rejection
    // names it.
    let memory_id = seed_pinned_skill_on(pool, "fetch_elsewhere", "web-fetch").await;
    let script = Script::new(&[
        json!({"steps": steps(&[1]), "call": invoke_call("fetch_elsewhere", "invoices")}),
        json!({"answer": {"body": "recovered"}}),
    ]);
    let r = run(pool, &script, new_task(pool, 3).await).await;
    assert_eq!(body(&r.result), "recovered");
    assert!(r.tools.dispatched.lock().unwrap().is_empty(), "an unregistered tool runs nothing");
    let rejected = invoke_rows(pool, "l3.invoke_rejected", "fetch_elsewhere").await;
    assert_eq!(rejected.len(), 1, "{rejected:#?}");
    assert_eq!(rejected[0]["memory_id"], memory_id, "the gate refusal names the loaded row");
}

/// A pinned templated skill sent `params` (a Python skill's input) is refused
/// with the reason shown back, instead of running with the `params` dropped
/// (#1010). Its `args` alone would have expanded.
pub(super) async fn a_templated_skill_sent_params_is_refused(pool: &sqlx::PgPool) {
    let memory_id = seed_pinned_skill(pool, "fetch_with_params").await;
    let mut call = invoke_call("fetch_with_params", "invoices");
    call["invoke_skill"]["params"] = json!({"q": "invoices"});
    let script = Script::new(&[
        json!({"steps": steps(&[1]), "call": call}),
        json!({"answer": {"body": "replanned"}}),
    ]);
    let r = run(pool, &script, new_task(pool, 3).await).await;
    assert_eq!(body(&r.result), "replanned");
    assert!(r.tools.dispatched.lock().unwrap().is_empty(), "a refused invoke runs nothing");
    let rejected = invoke_rows(pool, "l3.invoke_rejected", "fetch_with_params").await;
    assert_eq!(rejected.len(), 1, "{rejected:#?}");
    assert_eq!(rejected[0]["memory_id"], memory_id, "the refusal names the loaded row");
    let next = &script.messages()[1];
    assert!(next.contains("takes its values in `args`, not `params`"), "the reason is shown back: {next}");
}
