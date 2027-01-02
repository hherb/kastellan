//! A sift that raises the task's classification floor (issue 1165), run by
//! [`super::the_sift_loop`] on its cluster. Another call's `floor_request` is
//! pinned in `run/agent_raised_tests.rs`.

use serde_json::{json, Value};

use super::*;
use crate::scheduler::notebook::test_harness;

/// [`sift`] asking for a floor above its own class and above its list's.
fn raising_sift(read: Option<(&str, &str)>) -> Value {
    let mut c = sift(2, read);
    c["floor_request"] = json!("ClinicalConfidential");
    c
}

/// The search of step 1, then `call` beside its tick, then `after`.
fn turns(call: Value, after: Value) -> Vec<Value> {
    vec![
        json!({"steps": steps(&[1, 2]), "call": search(1, hits(&["m1"]))}),
        json!({"tick": tick(1, "listed"), "call": call}),
        after.clone(),
        after,
    ]
}

/// Everything the sift does is of the raised class, under the real policy:
/// its reads plan (which would be blocked below the floor), its scrapbook
/// rows, its step's tick and the answer.
pub(super) async fn a_sifts_floor_request_raises_all_it_does(pool: &sqlx::PgPool) {
    const RAISED: &str = "ClinicalConfidential";
    let answer = json!({"tick": tick(2, "sorted"), "answer": {"body": "done"}});
    let script = Script::new(&turns(raising_sift(Some(("mail", "mail.read"))), answer)).sorting(&[keep(1)]);
    let r = run_policed(pool, &script, new_task(pool, 5).await).await;
    assert_eq!(body(&r.result), "done");
    assert_eq!(*r.tools.dispatched.lock().unwrap(), ["mail.search", "mail.read"], "its read passed the policy");

    let formulated = test_harness::rows(pool, r.task_id, "agent", "plan.formulate").await;
    assert_eq!(formulated[0]["classification_floor"], "Public", "the search came before the raise");
    for row in &formulated[1..] {
        assert_eq!(row["classification_floor"], RAISED, "{row:#?}");
        assert_eq!(row["classification_floor_source"], "agent_raised", "{row:#?}");
    }
    assert_eq!(formulated[1]["plan"]["steps"][0]["classification"], RAISED, "the read: {:#?}", formulated[1]);
    let kept = rows(pool, r.task_id, 2).await;
    assert_eq!(kept.iter().map(|k| k.classification.as_str()).collect::<Vec<_>>(), [RAISED]);
    let entries = kastellan_db::notebook::entries(pool, r.task_id, 0).await.unwrap();
    let ticks: Vec<&Value> = entries.iter().filter(|e| e.kind == EntryKind::Tick).map(|e| &e.payload["classification"]).collect();
    assert_eq!(ticks, [&json!("Personal"), &json!(RAISED)]);
    assert_eq!(last_ceiling(pool, r.task_id).await, RAISED);
}

/// A sift without reads writes no `plan.formulate` row, so its own row says
/// what the floor is and who set it.
pub(super) async fn a_sift_without_reads_records_the_floor_it_raised(pool: &sqlx::PgPool) {
    let end = json!({"tick": tick(2, "sorted"), "infeasible": {"reason": "none kept"}});
    let script = Script::new(&turns(raising_sift(None), end)).sorting(&[no()]);
    let r = run(pool, &script, new_task(pool, 5).await).await;
    let started = test_harness::rows(pool, r.task_id, "scheduler", "sift.started").await;
    assert_eq!(started.len(), 1, "{started:#?}");
    assert_eq!(started[0]["classification_floor"], "ClinicalConfidential", "{started:#?}");
    assert_eq!(started[0]["classification_floor_source"], "agent_raised", "{started:#?}");

    // A sift that asks for none names the floor as it stands, and who set it.
    let script = Script::new(&turns(sift(2, None), json!({"tick": tick(2, "sorted"), "infeasible": {"reason": "none kept"}}))).sorting(&[no()]);
    let r = run(pool, &script, new_task(pool, 5).await).await;
    let started = test_harness::rows(pool, r.task_id, "scheduler", "sift.started").await;
    assert_eq!((&started[0]["classification_floor"], &started[0]["classification_floor_source"]), (&json!("Public"), &json!("default")), "{started:#?}");
}

/// A raising sift whose reads want a human: the task waits, and the raise
/// waits with it. The reads plan asks for no floor (the sift raised it
/// itself, before the plan was made), so the floor the ask stores is all
/// that carries the raise across the wait.
pub(super) async fn a_sift_that_waits_for_the_operator_keeps_the_floor_it_raised(pool: &sqlx::PgPool) {
    use crate::scheduler::inner_loop::{ClassificationFloorSource, Outcome};
    let script = Script::new(&turns(raising_sift(Some(("esc", "esc.read"))), json!({"infeasible": {"reason": "not reached"}})));
    let r = run(pool, &script, new_task(pool, 5).await).await;
    let Outcome::AwaitingOperator { ask_id } = r.result.outcome else { panic!("expected a suspension: {:?}", r.result.outcome) };
    assert_eq!(*r.tools.dispatched.lock().unwrap(), ["mail.search"], "no read runs before the operator decides");
    let ask = kastellan_db::asks::get(pool, ask_id).await.unwrap().unwrap();
    let restored = crate::scheduler::asks::restore_resume_state(ask.resume_state.as_ref()).unwrap();
    assert_eq!(restored.floor, Some((DataClass::ClinicalConfidential, ClassificationFloorSource::AgentRaised)));
}

/// A sift that is refused ran nothing, but what the planner said of the task
/// stands, as it does for a call that review blocks.
pub(super) async fn a_refused_sift_keeps_the_floor_it_raised(pool: &sqlx::PgPool) {
    let mut call = raising_sift(None);
    call["parameters"]["from"] = json!(5);
    let script = Script::new(&turns(call, json!({"infeasible": {"reason": "nothing left"}})));
    let r = run(pool, &script, new_task(pool, 5).await).await;
    assert!(script.messages()[2].contains("sift_refused"), "{}", script.messages()[2]);
    assert!(script.messages()[2].contains(r#""classification_floor":"ClinicalConfidential""#), "{}", script.messages()[2]);
    // Its own row says so: the turn has no `plan.formulate` row, and the task may end here.
    let refused = test_harness::rows(pool, r.task_id, "scheduler", "sift.refused").await;
    assert_eq!(refused.len(), 1, "{refused:#?}");
    assert_eq!(refused[0]["classification_floor"], "ClinicalConfidential", "{refused:#?}");
    assert_eq!(refused[0]["classification_floor_source"], "agent_raised", "{refused:#?}");
    let last = test_harness::rows(pool, r.task_id, "agent", "plan.formulate").await.pop().unwrap();
    assert_eq!(last["classification_floor_source"], "agent_raised", "{last:#?}");
    assert_eq!(last_ceiling(pool, r.task_id).await, "ClinicalConfidential");
}

/// The page a raising sift goes on to is fetched by a plan of the raised
/// class, under the real policy (below the floor it would be blocked), and
/// what that page keeps is of that class too.
pub(super) async fn a_raising_sift_fetches_its_next_page_at_the_raised_class(pool: &sqlx::PgPool) {
    const RAISED: &str = "ClinicalConfidential";
    let pages = json!({"": page(&["m1"], Some("c2")), "c2": page(&["m2"], None)});
    let answer = json!({"tick": tick(2, "sorted"), "answer": {"body": "done"}});
    let mut script = Script::new(&[
        json!({"steps": steps(&[1, 2]), "call": paged_search(pages)}),
        json!({"tick": tick(1, "listed"), "call": raising_sift(None)}),
        answer.clone(),
        answer,
    ])
    .sorting(&[keep(1), keep(2)]);
    script.sift_cfg.max_pages = 5;
    let r = run_policed(pool, &script, new_task(pool, 5).await).await;
    assert_eq!(body(&r.result), "done");
    assert_eq!(*r.tools.dispatched.lock().unwrap(), ["mail.search", "mail.search"], "the second page passed the policy");
    let formulated = test_harness::rows(pool, r.task_id, "agent", "plan.formulate").await;
    assert_eq!(formulated[1]["plan"]["steps"][0]["method"], "mail.search", "the page fetch: {:#?}", formulated[1]);
    assert_eq!((&formulated[1]["plan"]["steps"][0]["classification"], &formulated[1]["classification_floor"]), (&json!(RAISED), &json!(RAISED)), "{:#?}", formulated[1]);
    let kept = rows(pool, r.task_id, 2).await;
    assert_eq!(kept.iter().map(|k| k.classification.as_str()).collect::<Vec<_>>(), [RAISED, RAISED]);
}
