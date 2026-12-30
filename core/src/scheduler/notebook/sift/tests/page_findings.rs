//! A sift over one page of a longer search (kbench `mail.currently_due` and
//! `mail.paid`, 2026-12-30), run by [`super::the_sift_loop`] on its cluster.

use serde_json::{json, Value};

use super::*;
use crate::scheduler::notebook::test_harness;

/// The planner never sees the search's result again after the sift, so the
/// sift's summary is the only place that can tell it of the next page. The
/// first of two sifts over the page leaves items: it names `next_from` only.
/// The second reaches the page's end: it names the search's own call with the
/// page's `next_cursor` as its `cursor`, in place of the one it was fetched
/// with. A sift over the last page names none.
///
/// Two rounds. In the first the search's step stays open and fetches both
/// pages, so the two sifts from 0 have the same parameters. In the second it
/// is ticked first, as the planner mostly does, so the next page is fetched
/// under the sift's own step; and the search is stashed, as a page of 200
/// hits is, so the planner never saw its cursor.
pub(super) async fn a_sift_at_the_end_of_a_page_names_the_next_one(pool: &sqlx::PgPool) {
    for stash in [false, true] {
        // The step the sifts run under, and fetch the second page for.
        let under = if stash { 2 } else { 1 };
        let mut page = search(1, hits(&["m1", "m2"]));
        page["parameters"]["cursor"] = json!("c1");
        page["parameters"]["more"] = json!("c2");
        page["parameters"]["stash"] = json!(stash);
        let sift_from = |over: u32, n: usize| {
            let mut c = sift(under, None);
            c["parameters"]["over"] = json!({"step": over});
            c["parameters"]["from"] = json!(n);
            c
        };
        let mut first_sift = json!({"call": sift_from(1, 0)});
        if stash {
            first_sift["tick"] = tick(1, "listed");
        }
        let mut last_page = search(under, hits(&["m3"]));
        last_page["parameters"]["cursor"] = json!("c2");
        // Both pages' sifts: the second one's name brings in the first by its chain.
        let ctx = new_task(pool, 8).await;
        let both = [3, 5].map(|n| format!("sb:{}:{n}", ctx.task_id));
        let mut script = Script::new(&[
            json!({"steps": steps(&[1, 2]), "call": page.clone()}),
            first_sift,
            json!({"call": sift_from(1, 1)}),
            json!({"tick": tick(under, "page 1 sorted"), "call": last_page}),
            json!({"call": sift_from(under, 0)}),
            json!({"tick": tick(under, "sorted"), "answer": {"body": "Your invoices:", "table": {"scrapbook": both}}}),
        ])
        .sorting(&[keep(10), keep(20), keep(30)]);
        script.sift_cfg.max_reads = 1;
        let r = run(pool, &script, ctx).await;

        let (first, second, last) = (summary_seen(&script, 2), summary_seen(&script, 3), summary_seen(&script, 5));
        assert_eq!((first["remaining"].clone(), first.get("next_page")), (json!(1), None), "stash {stash}: {first}");
        let mut parameters = page["parameters"].clone();
        parameters["cursor"] = json!("c2");
        let call = json!({"tool": "mail", "method": "mail.search", "parameters": parameters});
        assert_eq!((second["remaining"].clone(), second["next_page"].clone()), (json!(0), call), "stash {stash}: {second}");
        assert_eq!((last["looked_at"].clone(), last.get("next_page")), (json!(1), None), "stash {stash}: {last}");

        // One page each, whichever step fetched it: the table counts the three items of both, not page 1's two.
        let b = body(&r.result);
        assert!(b.ends_with("3 kept of 3 looked at."), "stash {stash}: {b}");

        // The audit row says whether there was a next page, never the cursor.
        let finished = test_harness::rows(pool, r.task_id, "scheduler", "sift.finished").await;
        let said: Vec<Value> = finished.iter().map(|v| v["next_page"].clone()).collect();
        assert_eq!(said, [json!(true), json!(true), json!(false)], "stash {stash}: {finished:?}");
        assert!(finished.iter().all(|v| v["next_page_step"].is_null()), "stash {stash}: not fetched yet: {finished:?}");
    }
}

/// The planner fetched page 2 under a step of its own and then sifted page 1
/// again. Page 2's call would be refused as a repeat, so the summary must say
/// which step holds that page, not offer the call: kbench `mail.list_since`
/// 1301 (campaign 20261230T104808) made the refused call until the deadline.
/// A stashed page is held too, so it is named as well.
pub(super) async fn a_next_page_the_task_already_has_is_named_by_its_step(pool: &sqlx::PgPool) {
    for stash in [false, true] {
        let mut page = search(1, hits(&["m1"]));
        page["parameters"]["cursor"] = json!("c1");
        page["parameters"]["more"] = json!("c2");
        page["parameters"]["stash"] = json!(stash);
        let mut next = page.clone();
        next["step"] = json!(2);
        next["parameters"]["cursor"] = json!("c2");
        let mut old_page = sift(3, None);
        old_page["parameters"]["over"] = json!({"step": 1});
        let script = Script::new(&[
            json!({"steps": steps(&[1, 2, 3]), "call": page}),
            json!({"tick": tick(1, "page 1 listed"), "call": next}),
            json!({"tick": tick(2, "page 2 listed"), "call": old_page}),
            json!({"tick": tick(3, "sorted"), "answer": {"body": "Your invoices."}}),
        ])
        .sorting(&[keep(10)]);
        let r = run(pool, &script, new_task(pool, 8).await).await;
        let s = summary_seen(&script, 3);
        assert_eq!((s["looked_at"].clone(), s["next_page"].clone()), (json!(1), json!({"fetched_by_step": 2})), "stash {stash}: {s}");
        let finished = test_harness::rows(pool, r.task_id, "scheduler", "sift.finished").await;
        assert_eq!((finished[0]["next_page"].clone(), finished[0]["next_page_step"].clone()), (json!(true), json!(2)), "stash {stash}");
    }
}
