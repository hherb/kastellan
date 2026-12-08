//! Invoking a pinned Python skill on the notebook loop, through the real
//! invoke path (`inner_loop::invoke_expand`): its input is `params`, holding
//! exactly the names it declares (#1065); anything else is refused, with the
//! reason shown back, and runs nothing. Each runs on the cluster
//! `super::tests::the_notebook_loop` brings up.

use serde_json::{json, Value};

use super::agent_raised_tests::invoke_rows;
use crate::cassandra::types::{L3Param, PythonSkillCandidate};
use crate::scheduler::notebook::test_harness::*;

/// Pin a Python skill `name` declaring `params`, as an operator would; its id.
async fn seed_pinned_python(pool: &sqlx::PgPool, name: &str, params: &[&str]) -> i64 {
    use kastellan_db::memories::{insert_memory_at_layer, set_skill_trust, MemoryLayer};
    let python = PythonSkillCandidate {
        name: name.into(),
        description: "d".into(),
        code: "import json, os\nprint(json.loads(os.environ['KASTELLAN_PYTHON_PARAMS']))\n".into(),
        parameters: params.iter().map(|p| L3Param { name: p.to_string(), description: "d".into() }).collect(),
    };
    // The invoke re-hashes the candidate against this before it runs.
    let sha = crate::memory::l3py_crystallise::compute_python_sha256(&python);
    let metadata = json!({"kind": "python", "python": python, "trust": "pinned", "body_sha256": sha});
    let id = insert_memory_at_layer(pool, "d", &metadata, None, MemoryLayer::Skill).await.unwrap();
    set_skill_trust(pool, id, "pinned").await.unwrap();
    id
}

/// A call for step 1 that invokes `name` with `input` (`args` or `params`).
fn invoke(name: &str, input: Value) -> Value {
    let mut skill = json!({"name": name});
    skill.as_object_mut().unwrap().extend(input.as_object().unwrap().clone());
    json!({"step": 1, "invoke_skill": skill, "returns": "r", "done_when": "d", "classification": "Personal"})
}

/// Run `call`, then an answer; the refusal (or result) is in the next turn's message.
async fn run_invoke(pool: &sqlx::PgPool, call: Value) -> (Ran, String) {
    let script = Script::new(&[json!({"steps": steps(&[1]), "call": call}), json!({"answer": {"body": "done"}})]);
    let r = run(pool, &script, new_task(pool, 3).await).await;
    assert_eq!(body(&r.result), "done");
    let next = script.messages()[1].clone();
    (r, next)
}

/// A pinned Python skill sent `args` (a templated skill's input) is refused,
/// naming `params`, instead of running with the `args` dropped (issue 1010).
pub(super) async fn a_python_skill_sent_args_is_refused(pool: &sqlx::PgPool) {
    let memory_id = seed_pinned_python(pool, "py_with_args", &["q"]).await;
    let (r, next) = run_invoke(pool, invoke("py_with_args", json!({"args": {"q": "invoices"}}))).await;
    assert!(r.tools.dispatched.lock().unwrap().is_empty(), "a refused invoke runs nothing");
    let rejected = invoke_rows(pool, "l3.invoke_rejected", "py_with_args").await;
    assert_eq!(rejected.len(), 1, "{rejected:#?}");
    assert_eq!(rejected[0]["memory_id"], memory_id, "the refusal names the loaded row");
    assert!(next.contains("send its values in `params`, not `args` (sent: q)"), "the reason is shown back: {next}");
}

/// #1065: the declared `params` reach the run; a misnamed one is refused,
/// naming the declared names, and runs nothing.
pub(super) async fn a_python_skills_declared_params_reach_its_run(pool: &sqlx::PgPool) {
    seed_pinned_python(pool, "greet", &["who"]).await;
    let (r, next) = run_invoke(pool, invoke("greet", json!({"params": {"who": "Ann"}}))).await;
    assert_eq!(*r.tools.dispatched.lock().unwrap(), ["python.exec"]);
    assert!(next.contains(r#"{\"who\":\"Ann\"}"#), "the fake run prints the params it was given: {next}");

    let (r, next) = run_invoke(pool, invoke("greet", json!({"params": {"whom": "Ann"}}))).await;
    assert!(r.tools.dispatched.lock().unwrap().is_empty(), "a refused invoke runs nothing");
    assert!(next.contains("greet takes exactly these `params`: who (missing: who; not declared: whom)"), "{next}");
}
