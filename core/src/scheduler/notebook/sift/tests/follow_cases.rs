//! A sift that goes on to the next pages of its search by itself
//! (`docs/superpowers/specs/2026-12-31-sift-follows-the-pages-design.md`), run
//! by [`super::the_sift_loop`] on its cluster.

use std::time::{Duration, Instant};

use serde_json::{json, Value};

use super::*;
use crate::scheduler::inner_loop::Outcome;
use crate::scheduler::notebook::test_harness;

/// One page of a search: its hits, and the cursor of the page after it.
pub(super) fn page(ids: &[&str], next: Option<&str>) -> Value {
    json!({"results": hits(ids), "next_cursor": next})
}

/// Step 1's search over `pages`, keyed by cursor (`""` is the first).
pub(super) fn paged_search(pages: Value) -> Value {
    let mut c = search(1, json!([]));
    c["parameters"] = json!({"query": "invoice", "pages": pages});
    c
}

/// Three pages of two, one and one hits.
fn three_pages() -> Value {
    json!({"": page(&["m1", "m2"], Some("c2")), "c2": page(&["m3"], Some("c3")), "c3": page(&["m4"], None)})
}

/// Search, one sift by `sift_call`, and an answer showing its table.
fn script(search_call: Value, sift_call: Value, sorted: &[Value], ctx: &crate::scheduler::inner_loop::TaskContext) -> Script {
    let mut s = Script::new(&[
        json!({"steps": steps(&[1, 2]), "call": search_call}),
        json!({"tick": tick(1, "listed"), "call": sift_call}),
        json!({"tick": tick(2, "sorted"), "answer": {"body": "Your invoices:", "table": {"scrapbook": format!("sb:{}:2", ctx.task_id)}}}),
    ])
    .sorting(sorted);
    s.sift_cfg.max_pages = 5;
    s
}

async fn finished(pool: &sqlx::PgPool, task: i64) -> Vec<Value> {
    test_harness::rows(pool, task, "scheduler", "sift.finished").await
}

/// Three pages, each with something to keep: one call of the planner's sorts
/// them all into one scrapbook. Each page's search and each page's reads is
/// a plan of its own that review saw, and the planner's model cost stands on
/// one of them only.
pub(super) async fn a_sift_goes_through_the_pages_of_its_search(pool: &sqlx::PgPool) {
    let ctx = new_task(pool, 8).await;
    let s = script(paged_search(three_pages()), sift(2, Some(("mail", "mail.read"))), &[keep(10), no(), keep(30), keep(40)], &ctx);
    let r = run(pool, &s, ctx).await;

    let seen = summary_seen(&s, 2);
    assert_eq!((&seen["looked_at"], &seen["kept"], &seen["reads"], &seen["pages"]), (&json!(4), &json!(3), &json!(4), &json!(3)), "{seen}");
    assert_eq!((&seen["remaining"], seen.get("next_page"), seen.get("pages_stopped"), seen.get("more_pages")), (&json!(0), None, None, None), "{seen}");
    let sources: Vec<&Value> = seen["rows"].as_array().unwrap().iter().map(|r| &r["source"]["id"]).collect();
    assert_eq!(sources, ["m1", "m3", "m4"], "the rows of every page");
    let stored = rows(pool, r.task_id, 2).await;
    assert_eq!(stored.iter().map(|r| r.row).collect::<Vec<_>>(), [1, 2, 3], "one scrapbook, numbered through");

    let read = |n: usize| vec!["mail.read".to_string(); n];
    let search = || vec!["mail.search".to_string()];
    let reviewed = r.review.plans.lock().unwrap().clone();
    assert_eq!(reviewed[..6], [search(), read(2), search(), read(1), search(), read(1)], "each a reviewed plan");
    let plans = test_harness::rows(pool, r.task_id, "agent", "plan.formulate").await;
    let authors: Vec<&Value> = plans.iter().map(|p| &p["llm_model"]).collect();
    assert_eq!(authors, ["test-model", "test-model", "code", "code", "code", "code", "test-model"], "the planner's cost once a turn");

    let row = &finished(pool, r.task_id).await[0];
    assert_eq!((&row["pages"], &row["page_items"], &row["page_kept"]), (&json!(3), &json!([2, 1, 1]), &json!([1, 1, 1])), "{row}");
    assert_eq!(row["page_ms"].as_array().map(Vec::len), Some(3), "{row}");
    assert!(body(&r.result).ends_with("3 kept of 4 looked at."), "{}", body(&r.result));
}

/// Newsletters: a page after the first with nothing to keep says that the
/// search is wrong, and the pages after it would cost a minute each. The planner is offered
/// the next page and told why it was not begun.
pub(super) async fn a_page_that_kept_nothing_is_the_last(pool: &sqlx::PgPool) {
    let ctx = new_task(pool, 8).await;
    let s = script(paged_search(three_pages()), sift(2, None), &[keep(10), no(), no()], &ctx);
    let r = run(pool, &s, ctx).await;
    let seen = summary_seen(&s, 2);
    assert_eq!((&seen["pages"], &seen["looked_at"], &seen["pages_stopped"]), (&json!(2), &json!(3), &json!("kept_nothing")), "{seen}");
    assert_eq!((&seen["next_page"]["parameters"]["cursor"], &seen["more_pages"]), (&json!("c3"), &json!(true)), "{seen}");
    let row = &finished(pool, r.task_id).await[0];
    assert_eq!((&row["pages_stopped"], &row["next_page"]), (&json!("kept_nothing"), &json!(true)), "{row}");
    assert!(body(&r.result).contains("the search has further pages that were not gone through"), "{}", body(&r.result));
}

/// The best hits for "invoice" can be newsletters about invoices, and the real
/// ones on page 2 (issue 1164: none on page 1, 11 of 14 on page 2, in both
/// of kbench's worlds, seeds 1301 and 1302). So a sift looks at one page past
/// an empty first one.
pub(super) async fn an_empty_first_page_is_followed_by_the_second(pool: &sqlx::PgPool) {
    let ctx = new_task(pool, 8).await;
    let s = script(paged_search(three_pages()), sift(2, None), &[no(), no(), keep(30), no()], &ctx);
    let r = run(pool, &s, ctx).await;
    let seen = summary_seen(&s, 2);
    assert_eq!((&seen["pages"], &seen["looked_at"], &seen["kept"], seen.get("pages_stopped")), (&json!(3), &json!(4), &json!(1), None), "{seen}");
    let row = &finished(pool, r.task_id).await[0];
    assert_eq!(row["page_kept"], json!([0, 1, 0]), "{row}");

    // The second is empty too: now the search is taken for the wrong one.
    let ctx = new_task(pool, 8).await;
    let s = script(paged_search(three_pages()), sift(2, None), &[no(), no(), no()], &ctx);
    let r = run(pool, &s, ctx).await;
    let seen = summary_seen(&s, 2);
    assert_eq!((&seen["pages"], &seen["kept"], &seen["pages_stopped"]), (&json!(2), &json!(0), &json!("kept_nothing")), "{seen}");
    assert_eq!(seen["next_page"]["parameters"]["cursor"], "c3", "{seen}");
    let searches = r.tools.dispatched.lock().unwrap().iter().filter(|m| *m == "mail.search").count();
    assert_eq!(searches, 2, "the third page was not fetched");
}

/// The planner listed page 2 itself. An empty one ends that sift at once: only
/// the top of a search gets the benefit of the doubt, or a planner that goes
/// on by hand would pay for two more pages each time.
pub(super) async fn an_empty_later_page_the_planner_listed_is_the_last(pool: &sqlx::PgPool) {
    let mut listed = paged_search(three_pages());
    listed["parameters"]["cursor"] = json!("c2");
    let ctx = new_task(pool, 8).await;
    let s = script(listed, sift(2, None), &[no()], &ctx);
    let r = run(pool, &s, ctx).await;
    let row = &finished(pool, r.task_id).await[0];
    assert_eq!((&row["pages"], &row["pages_stopped"], &row["looked_at"]), (&json!(1), &json!("kept_nothing"), &json!(1)), "{row}");
    let searches = r.tools.dispatched.lock().unwrap().iter().filter(|m| *m == "mail.search").count();
    assert_eq!(searches, 1, "the page after it was not fetched");
}

/// A first page that lists no hit at all, and names a page after it, is as
/// empty as one that kept nothing, and as little the end. Finding the page a
/// sift begins at looks for the next one; a page it did not open is not one
/// it passed.
pub(super) async fn a_first_page_without_a_hit_is_followed_by_the_second(pool: &sqlx::PgPool) {
    let ctx = new_task(pool, 8).await;
    let pages = json!({"": page(&[], Some("c2")), "c2": page(&["m2"], None)});
    let s = script(paged_search(pages), sift(2, None), &[keep(10)], &ctx);
    let r = run(pool, &s, ctx).await;
    let seen = summary_seen(&s, 2);
    assert_eq!((&seen["pages"], &seen["looked_at"], &seen["kept"], seen.get("pages_stopped")), (&json!(2), &json!(1), &json!(1), None), "{seen}");
    let searches = r.tools.dispatched.lock().unwrap().iter().filter(|m| *m == "mail.search").count();
    assert_eq!(searches, 2, "the second page was fetched");
}

/// The page limit counts an empty first page like any other: with a limit of
/// two the sift takes the second, and offers the third.
pub(super) async fn the_page_limit_holds_after_an_empty_first_page(pool: &sqlx::PgPool) {
    let ctx = new_task(pool, 8).await;
    let mut s = script(paged_search(three_pages()), sift(2, None), &[no(), no(), keep(30)], &ctx);
    s.sift_cfg.max_pages = 2;
    let r = run(pool, &s, ctx).await;
    let seen = summary_seen(&s, 2);
    assert_eq!((&seen["pages"], &seen["kept"], &seen["pages_stopped"]), (&json!(2), &json!(1), &json!("page_limit")), "{seen}");
    assert_eq!(seen["next_page"]["parameters"]["cursor"], "c3", "{seen}");
    let searches = r.tools.dispatched.lock().unwrap().iter().filter(|m| *m == "mail.search").count();
    assert_eq!(searches, 2, "the third page was not fetched");
}

/// The second page, which only an empty first one led to, fails, or review
/// blocks the search for it: the sift says that, not that a page kept
/// nothing, and offers the call.
pub(super) async fn a_second_page_that_cannot_be_fetched_after_an_empty_first_says_so(pool: &sqlx::PgPool) {
    for (why, blocked) in [("failed", false), ("blocked", true)] {
        let mut search_call = paged_search(json!({"": page(&["m1"], Some("c2")), "c2": "down"}));
        if blocked {
            search_call["parameters"]["forbid"] = json!("c2");
        }
        let ctx = new_task(pool, 8).await;
        let s = script(search_call, sift(2, None), &[no()], &ctx);
        let r = run(pool, &s, ctx).await;
        let seen = summary_seen(&s, 2);
        assert_eq!((&seen["kept"], &seen["pages_stopped"], &seen["next_page"]["parameters"]["cursor"]), (&json!(0), &json!(why), &json!("c2")), "{seen}");
        assert!(rows(pool, r.task_id, 2).await.is_empty(), "{why}");
        assert!(failed_codes(pool, r.task_id).await.is_empty(), "the sift itself did not fail");
    }
}

/// A sift that begins inside the first page (`from`), after one that kept
/// nothing of it: the page is still the search's first, and still kept
/// nothing, so the second is looked at.
pub(super) async fn the_end_of_an_empty_first_page_leads_on(pool: &sqlx::PgPool) {
    let pages = json!({"": page(&["m1", "m2", "m3"], Some("c2")), "c2": page(&["m4"], None)});
    let mut on = sift(2, Some(("mail", "mail.read")));
    on["parameters"]["from"] = json!(2);
    let ctx = new_task(pool, 8).await;
    let mut s = Script::new(&[
        json!({"steps": steps(&[1, 2]), "call": paged_search(pages)}),
        json!({"tick": tick(1, "listed"), "call": sift(2, Some(("mail", "mail.read")))}),
        json!({"call": on}),
        json!({"tick": tick(2, "sorted"), "answer": {"body": "Your invoices:", "table": {"scrapbook": format!("sb:{}:3", ctx.task_id)}}}),
    ])
    .sorting(&[no(), no(), no(), keep(40)]);
    s.sift_cfg.max_pages = 5;
    s.sift_cfg.max_reads = 2;
    let r = run(pool, &s, ctx).await;
    let second = summary_seen(&s, 3);
    assert_eq!((&second["pages"], &second["kept"], second.get("pages_stopped")), (&json!(2), &json!(1), None), "{second}");
    assert!(body(&r.result).ends_with("1 kept of 4 looked at."), "{}", body(&r.result));
}

pub(super) async fn the_page_limit_ends_the_pages_and_offers_the_next(pool: &sqlx::PgPool) {
    let ctx = new_task(pool, 8).await;
    let mut s = script(paged_search(three_pages()), sift(2, None), &[keep(10), keep(20), keep(30)], &ctx);
    s.sift_cfg.max_pages = 2;
    let r = run(pool, &s, ctx).await;
    let seen = summary_seen(&s, 2);
    assert_eq!((&seen["pages"], &seen["pages_stopped"], &seen["next_page"]["parameters"]["cursor"]), (&json!(2), &json!("page_limit"), &json!("c3")), "{seen}");
    let searches = r.tools.dispatched.lock().unwrap().iter().filter(|m| *m == "mail.search").count();
    assert_eq!(searches, 2, "the third page was not fetched");
}

/// The first page takes over 2 s of the task's 3: another like it is more
/// than half of what was left, so it is not begun, and the time goes to the
/// answer.
pub(super) async fn a_page_that_would_not_fit_in_half_the_time_is_not_begun(pool: &sqlx::PgPool) {
    let mut ctx = new_task(pool, 8).await;
    ctx.deadline = Some(Instant::now() + Duration::from_secs(3));
    let pages = json!({"": page(&["m1"], Some("c2")), "c2": page(&["m2"], None)});
    let mut s = script(paged_search(pages), sift(2, None), &[keep(10)], &ctx);
    s.sort_delay = Duration::from_secs(2);
    let r = run(pool, &s, ctx).await;
    let row = &finished(pool, r.task_id).await[0];
    assert_eq!((&row["pages"], &row["pages_stopped"], &row["looked_at"]), (&json!(1), &json!("time"), &json!(1)), "{row}");
}

/// The second page fails, or review blocks the search for it: what the first
/// kept is stored and shown, and the call is offered.
pub(super) async fn a_page_that_cannot_be_fetched_keeps_the_rows_before_it(pool: &sqlx::PgPool) {
    for (why, blocked) in [("failed", false), ("blocked", true)] {
        let mut search_call = paged_search(json!({"": page(&["m1"], Some("c2")), "c2": "down"}));
        if blocked {
            search_call["parameters"]["forbid"] = json!("c2");
        }
        let ctx = new_task(pool, 8).await;
        let s = script(search_call, sift(2, None), &[keep(10)], &ctx);
        let r = run(pool, &s, ctx).await;
        let seen = summary_seen(&s, 2);
        assert_eq!((&seen["kept"], &seen["pages_stopped"], &seen["next_page"]["parameters"]["cursor"]), (&json!(1), &json!(why), &json!("c2")), "{seen}");
        assert_eq!(rows(pool, r.task_id, 2).await.len(), 1, "{why}");
        let row = &finished(pool, r.task_id).await[0];
        let code = if blocked { Value::Null } else { json!("UPSTREAM_UNAVAILABLE") };
        assert_eq!((&row["pages"], &row["next_page_error"]), (&json!(1), &code), "{row}");
        let dispatched = r.tools.dispatched.lock().unwrap().iter().filter(|m| *m == "mail.search").count();
        assert_eq!(dispatched, if blocked { 1 } else { 2 }, "a blocked search never ran");
        assert!(failed_codes(pool, r.task_id).await.is_empty(), "the sift itself did not fail");
    }
}

/// The sorter fails on the second item of page 3. `next_from` counts through
/// the pages, and the sift that goes on `from` there finds that page without
/// fetching it, continues the first one's chain, and goes on to page 4. In a
/// second round the pages are stashed, as pages of 200 hits are.
pub(super) async fn a_sift_stopped_in_a_later_page_goes_on_from_there(pool: &sqlx::PgPool) {
    for stash in [false, true] {
        let pages = json!({"": page(&["m1"], Some("c2")), "c2": page(&["m2"], Some("c3")), "c3": page(&["m3", "m4"], Some("c4")), "c4": page(&["m5"], None)});
        let mut search_call = paged_search(pages);
        search_call["parameters"]["stash"] = json!(stash);
        let mut on = sift(2, None);
        on["parameters"]["from"] = json!(3);
        let ctx = new_task(pool, 8).await;
        let mut s = Script::new(&[
            json!({"steps": steps(&[1, 2]), "call": search_call}),
            json!({"tick": tick(1, "listed"), "call": sift(2, None)}),
            json!({"call": on}),
            json!({"tick": tick(2, "sorted"), "answer": {"body": "Your invoices:", "table": {"scrapbook": format!("sb:{}:3", ctx.task_id)}}}),
        ])
        .sorting(&[keep(10), keep(20), keep(30), no(), keep(40), keep(50)]);
        // The fourth call is the backend's failure, which no JSON reply says.
        s.sorter_replies.lock().unwrap()[3] = format!("{BACKEND_500}{}", r#"{"error":{"message":"down"}}"#);
        s.sift_cfg.max_pages = 5;
        let r = run(pool, &s, ctx).await;

        let first = summary_seen(&s, 2);
        assert_eq!((&first["stopped"], &first["next_from"], &first["remaining"]), (&json!("sorter_failed"), &json!(3), &json!(1)), "{first}");
        assert_eq!((first.get("next_page"), &first["more_pages"], &first["pages"]), (None, &json!(true), &json!(3)), "{first}");
        let second = summary_seen(&s, 3);
        assert_eq!((&second["continues"], &second["looked_at"], &second["kept"]), (&first["scrapbook"], &json!(2), &json!(2)), "{second}");
        assert_eq!(second["chain"], json!({"sifts": 2, "looked_at": 5, "kept": 5, "distinct": 5}), "{second}");
        let searches = r.tools.dispatched.lock().unwrap().iter().filter(|m| *m == "mail.search").count();
        assert_eq!(searches, 4, "each page fetched once");
        let b = body(&r.result);
        assert!(b.ends_with("5 kept of 5 looked at."), "the chain covers the whole search: {b}");
    }
}

/// Page 2's reads are blocked (its item names a tool the reviewer refuses):
/// page 1's rows stay, and the sift says where page 2 begins.
pub(super) async fn blocked_reads_of_a_later_page_stop_the_sift_at_its_start(pool: &sqlx::PgPool) {
    let mut second = page(&["m2"], None);
    second["results"][0]["cur"] = json!("x");
    let pages = json!({"": page(&["m1"], Some("c2")), "c2": second});
    let mut call = sift(2, Some(("mail", "mail.read")));
    // Page 1's item has no `cur`, so it is read by the second template.
    call["parameters"]["read"] = json!([
        {"tool": "mail", "method": "mail.read", "parameters": {"id": "{id}", "cursor": "{cur}", "forbid": "x"}},
        {"tool": "mail", "method": "mail.read", "parameters": {"id": "{id}"}},
    ]);
    let ctx = new_task(pool, 8).await;
    let s = script(paged_search(pages), call, &[keep(10)], &ctx);
    let r = run(pool, &s, ctx).await;
    let seen = summary_seen(&s, 2);
    assert_eq!((&seen["stopped"], &seen["next_from"], &seen["remaining"], &seen["kept"]), (&json!("blocked"), &json!(1), &json!(1), &json!(1)), "{seen}");
    assert_eq!(seen.get("pages"), None, "no item of page 2 was looked at: {seen}");
    assert_eq!(rows(pool, r.task_id, 2).await.len(), 1);
    let row = &finished(pool, r.task_id).await[0];
    assert_eq!((&row["pages"], &row["page_items"]), (&json!(1), &json!([1])), "{row}");
}

/// "Sift again with a better `keep_if`" means the whole search again: the
/// pages a sift fetched are not step 1's newest list, so the second sift
/// begins at page 1, and it takes the pages from where the first left them.
pub(super) async fn a_new_criterion_starts_at_the_first_page_and_fetches_none_twice(pool: &sqlx::PgPool) {
    let mut better = sift(2, None);
    better["parameters"]["keep_if"] = json!("an invoice that is unpaid");
    let ctx = new_task(pool, 8).await;
    let mut s = Script::new(&[
        json!({"steps": steps(&[1, 2]), "call": paged_search(three_pages())}),
        json!({"tick": tick(1, "listed"), "call": sift(2, None)}),
        json!({"call": better}),
        json!({"tick": tick(2, "sorted"), "answer": {"body": "Your invoices:", "table": {"scrapbook": format!("sb:{}:3", ctx.task_id)}}}),
    ])
    .sorting(&[keep(10), keep(20), keep(30), keep(40), keep(10), no(), keep(30), no()]);
    s.sift_cfg.max_pages = 5;
    let r = run(pool, &s, ctx).await;
    let second = summary_seen(&s, 3);
    assert_eq!((&second["looked_at"], &second["kept"], &second["pages"]), (&json!(4), &json!(2), &json!(3)), "{second}");
    let searches = r.tools.dispatched.lock().unwrap().iter().filter(|m| *m == "mail.search").count();
    assert_eq!(searches, 3, "each page fetched once");
    assert!(body(&r.result).ends_with("2 kept of 4 looked at."), "{}", body(&r.result));
}

/// The operator cancels while page 1 is sorted: page 2 is not fetched, and
/// the row page 1 kept is stored.
pub(super) async fn a_cancel_between_two_pages_ends_the_task_and_keeps_the_rows(pool: &sqlx::PgPool) {
    let ctx = new_task(pool, 8).await;
    let pages = json!({"": page(&["m1"], Some("c2")), "c2": page(&["m2"], None)});
    let mut s = script(paged_search(pages), sift(2, None), &[keep(10)], &ctx);
    s.cancel_during_sort = Some((pool.clone(), ctx.task_id));
    let r = run(pool, &s, ctx).await;
    assert!(matches!(r.result.outcome, Outcome::Cancelled), "{:?}", r.result.outcome);
    assert_eq!(rows(pool, r.task_id, 2).await.len(), 1);
    let row = &finished(pool, r.task_id).await[0];
    assert_eq!((&row["stopped"], &row["kept"], &row["looked_at"]), (&json!("cancelled"), &json!(1), &json!(1)), "{row}");
    assert_eq!(r.tools.dispatched.lock().unwrap().len(), 1, "page 2 was not fetched");
}

/// A reviewer that wants a human for page 2 gets one, as for any plan.
pub(super) async fn an_escalated_page_suspends_the_task(pool: &sqlx::PgPool) {
    let ctx = new_task(pool, 8).await;
    let mut call = paged_search(json!({"": page(&["m1"], Some("c2")), "c2": page(&["m2"], None)}));
    call["parameters"]["escalate"] = json!("c2");
    let s = script(call, sift(2, None), &[keep(10)], &ctx);
    let r = run(pool, &s, ctx).await;
    assert!(matches!(r.result.outcome, Outcome::AwaitingOperator { .. }), "{:?}", r.result.outcome);
    assert_eq!(rows(pool, r.task_id, 2).await.len(), 1, "what page 1 kept is stored");
    assert_eq!(r.tools.dispatched.lock().unwrap().len(), 1, "page 2 was not fetched");
}

/// A tool whose last page names itself as the next must not be paged for ever,
/// nor its items counted twice: a page gone through is not gone to again. Not
/// by the sift that went on to it, which its one read a page stops inside it,
/// nor by the one that begins there with `from`.
pub(super) async fn a_cursor_that_leads_back_ends_the_pages(pool: &sqlx::PgPool) {
    let pages = json!({"": page(&["m1"], Some("c2")), "c2": page(&["m2", "m3"], Some("c2"))});
    let mut on = sift(2, Some(("mail", "mail.read")));
    on["parameters"]["from"] = json!(2);
    let ctx = new_task(pool, 8).await;
    let mut s = Script::new(&[
        json!({"steps": steps(&[1, 2]), "call": paged_search(pages)}),
        json!({"tick": tick(1, "listed"), "call": sift(2, Some(("mail", "mail.read")))}),
        json!({"call": on}),
        json!({"tick": tick(2, "sorted"), "answer": {"body": "Your invoices:", "table": {"scrapbook": format!("sb:{}:3", ctx.task_id)}}}),
    ])
    .sorting(&[keep(10), keep(20), keep(30)]);
    s.sift_cfg.max_pages = 5;
    s.sift_cfg.max_reads = 1;
    let r = run(pool, &s, ctx).await;
    let first = summary_seen(&s, 2);
    assert_eq!((&first["pages"], &first["next_from"], first.get("more_pages")), (&json!(2), &json!(2), None), "{first}");
    let second = summary_seen(&s, 3);
    assert_eq!((&second["looked_at"], second.get("pages"), second.get("next_page")), (&json!(1), None, None), "{second}");
    assert!(body(&r.result).ends_with("3 kept of 3 looked at."), "{}", body(&r.result));
}

/// A page of three with two reads a page: the first sift stops inside the page
/// (it must not go on to page 2 past the item it left), the second takes the
/// last item and keeps nothing. The page did keep one, so the second goes on:
/// "the page kept nothing" is about the page, not about this sift's share.
pub(super) async fn the_end_of_a_page_that_kept_something_leads_on(pool: &sqlx::PgPool) {
    let pages = json!({"": page(&["m1", "m2", "m3"], Some("c2")), "c2": page(&["m4"], None)});
    let mut on = sift(2, Some(("mail", "mail.read")));
    on["parameters"]["from"] = json!(2);
    let ctx = new_task(pool, 8).await;
    let mut s = Script::new(&[
        json!({"steps": steps(&[1, 2]), "call": paged_search(pages)}),
        json!({"tick": tick(1, "listed"), "call": sift(2, Some(("mail", "mail.read")))}),
        json!({"call": on}),
        json!({"tick": tick(2, "sorted"), "answer": {"body": "Your invoices:", "table": {"scrapbook": format!("sb:{}:3", ctx.task_id)}}}),
    ])
    .sorting(&[keep(10), no(), no(), keep(40)]);
    s.sift_cfg.max_pages = 5;
    s.sift_cfg.max_reads = 2;
    let r = run(pool, &s, ctx).await;
    let first = summary_seen(&s, 2);
    assert_eq!((&first["remaining"], &first["next_from"], first.get("pages")), (&json!(1), &json!(2), None), "{first}");
    let second = summary_seen(&s, 3);
    assert_eq!((&second["pages"], &second["kept"], second.get("pages_stopped")), (&json!(2), &json!(1), None), "{second}");
    assert!(body(&r.result).ends_with("2 kept of 4 looked at."), "{}", body(&r.result));
}

/// Page 1's hit has no `id` to read by, page 2's has: "no item was read, and
/// here is why" would then be untrue of the sift.
pub(super) async fn a_page_that_was_read_takes_back_why_none_was(pool: &sqlx::PgPool) {
    let pages = json!({"": {"results": [{"subject": "no id"}], "next_cursor": "c2"}, "c2": page(&["m2"], None)});
    let ctx = new_task(pool, 8).await;
    let s = script(paged_search(pages), sift(2, Some(("mail", "mail.read"))), &[keep(10), keep(20)], &ctx);
    run(pool, &s, ctx).await;
    let seen = summary_seen(&s, 2);
    assert_eq!((&seen["looked_at"], &seen["unread"], &seen["reads"], seen.get("unread_why")), (&json!(2), &json!(1), &json!(1), None), "{seen}");

    // Neither page has one: the first item of the first page says why.
    let bare = |subject: &str, next: Value| json!({"results": [{"subject": subject}], "next_cursor": next});
    let pages = json!({"": bare("one", json!("c2")), "c2": json!({"results": [{"title": "two"}]})});
    let ctx = new_task(pool, 8).await;
    let s = script(paged_search(pages), sift(2, Some(("mail", "mail.read"))), &[keep(10), keep(20)], &ctx);
    run(pool, &s, ctx).await;
    let seen = summary_seen(&s, 2);
    let why = seen["unread_why"].as_str().unwrap_or_default();
    assert!(seen["unread"] == 2 && why.contains("subject") && !why.contains("title"), "{seen}");
}

/// The sorter fails on page 2's first item, so the next sift has page 2 to
/// itself, and keeps nothing of it. What page 1 kept says nothing about page 2:
/// the pages end there. A `from` past what is held then says that there is
/// more, and that it is not to hand.
pub(super) async fn a_page_begun_at_its_start_is_judged_by_itself(pool: &sqlx::PgPool) {
    let pages = json!({"": page(&["m1"], Some("c2")), "c2": page(&["m2"], Some("c3")), "c3": page(&["m3"], None)});
    let from = |n: usize| {
        let mut c = sift(2, None);
        c["parameters"]["from"] = json!(n);
        c
    };
    let ctx = new_task(pool, 8).await;
    let mut s = Script::new(&[
        json!({"steps": steps(&[1, 2]), "call": paged_search(pages)}),
        json!({"tick": tick(1, "listed"), "call": sift(2, None)}),
        json!({"call": from(1)}),
        json!({"call": from(2)}),
        json!({"tick": tick(2, "sorted"), "answer": {"body": "One invoice."}}),
    ])
    .sorting(&[keep(10), no(), no()]);
    s.sorter_replies.lock().unwrap()[1] = format!("{BACKEND_500}{}", r#"{"error":{"message":"down"}}"#);
    s.sift_cfg.max_pages = 5;
    let r = run(pool, &s, ctx).await;
    let second = summary_seen(&s, 3);
    assert_eq!((&second["looked_at"], &second["pages_stopped"]), (&json!(1), &json!("kept_nothing")), "{second}");
    let refused = test_harness::rows(pool, r.task_id, "scheduler", "sift.refused").await;
    let why = refused[0]["reason"].as_str().unwrap();
    assert!(why.contains("the 2 items of this list that are held"), "{why}");
}

/// A page is as confidential as the call that fetched it. The first sift was
/// declared clinical, so its searches were; the second, declared personal,
/// uses page 2 again, and its rows must not say less of it.
pub(super) async fn a_page_used_again_keeps_its_class(pool: &sqlx::PgPool) {
    let pages = json!({"": page(&["m1"], Some("c2")), "c2": page(&["m2"], None)});
    let mut clinical = sift(2, None);
    clinical["classification"] = json!("ClinicalConfidential");
    let mut personal = sift(2, None);
    personal["parameters"]["keep_if"] = json!("an invoice that is unpaid");
    let ctx = new_task(pool, 8).await;
    let mut s = Script::new(&[
        json!({"steps": steps(&[1, 2]), "call": paged_search(pages)}),
        json!({"tick": tick(1, "listed"), "call": clinical}),
        json!({"call": personal}),
        json!({"tick": tick(2, "sorted"), "answer": {"body": "Your invoices:", "table": {"scrapbook": format!("sb:{}:3", ctx.task_id)}}}),
    ])
    .sorting(&[keep(10), keep(20), keep(10), keep(20)]);
    s.sift_cfg.max_pages = 5;
    let r = run(pool, &s, ctx).await;
    let classes: Vec<String> = rows(pool, r.task_id, 3).await.into_iter().map(|r| r.classification).collect();
    assert_eq!(classes, ["Personal", "ClinicalConfidential"], "page 1 is the planner's own, page 2 the first sift's");
}
