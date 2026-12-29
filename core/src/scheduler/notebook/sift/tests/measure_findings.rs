//! The sift loop's cases added for the DGX measures (tasks 301–307, 322), run by
//! [`super::the_sift_loop`] on its cluster.

use serde_json::{json, Value};

use super::*;
use crate::scheduler::notebook::sift::answer::OWN_TABLE_NOTE;

/// DGX tasks 302 and 307: a find-all took a chain of sifts, each `from` the
/// last one's `next_from`, and the answer tabled only the last. A sift that
/// goes on says `continues`, and a table naming the last shows them all,
/// with the counts of the whole chain.
pub(super) async fn a_table_naming_the_last_of_a_chain_shows_every_link(pool: &sqlx::PgPool) {
    let ctx = new_task(pool, 5).await;
    let sift1 = |from: usize| {
        let mut c = sift(1, None);
        c["parameters"]["from"] = json!(from);
        c
    };
    let table = json!({"scrapbook": format!("sb:{}:3", ctx.task_id), "order_by": {"column": "amount", "desc": true}});
    let mut script = Script::new(&[
        json!({"steps": steps(&[1, 2]), "call": search(1, hits(&["m1", "m2", "m3"]))}),
        json!({"call": sift1(0)}),
        json!({"call": sift1(2)}),
        json!({"tick": tick(1, "sorted"), "answer": {"body": "Your invoices:", "table": table}}),
    ])
    // The last link looks at 1 and keeps 0, so swapped counts would show.
    .sorting(&[keep(10), keep(20), no()]);
    script.sift_cfg.max_reads = 2;
    let r = run(pool, &script, ctx).await;
    let second = summary_seen(&script, 3);
    assert_eq!(second["continues"], json!(format!("sb:{}:2", r.task_id)), "{second}");
    assert_eq!(second["chain"], json!({"sifts": 2, "looked_at": 3, "kept": 2, "distinct": 2}), "the planner sees the chain's counts: {second}");
    let first = summary_seen(&script, 2);
    assert!(first.get("continues").is_none() && first.get("chain").is_none(), "the first sift is no chain: {first}");
    let b = body(&r.result);
    let (hi, lo) = (b.find("| 20 | m2 |").expect(&b), b.find("| 10 | m1 |").expect(&b));
    assert!(hi < lo, "both links' rows, ordered: {b}");
    assert!(b.ends_with("2 kept of 3 looked at."), "the chain's counts, nothing left over: {b}");
}

/// DGX task 322: a sift over a 27-row scrapbook `from` 64 (a search's
/// `next_from`) ran as an empty success. A `from` past the end is refused,
/// naming the list's length, before anything is sorted.
pub(super) async fn a_sift_from_past_the_end_is_refused_before_sorting(pool: &sqlx::PgPool) {
    let mut late = sift(2, None);
    late["parameters"]["from"] = json!(5);
    let script = Script::new(&[
        json!({"steps": steps(&[1, 2]), "call": search(1, hits(&["m1", "m2"]))}),
        json!({"tick": tick(1, "listed"), "call": late}),
        json!({"infeasible": {"reason": "nothing left"}}),
    ]);
    let r = run(pool, &script, new_task(pool, 5).await).await;
    assert!(kinds(pool, r.task_id).await.contains(&EntryKind::FailedStep));
    let v: Value = serde_json::from_str(&script.messages()[2]).unwrap();
    let blocks = v["blocks"].to_string();
    assert!(blocks.contains("sift_refused") && blocks.contains("(2 items)"), "{blocks}");
    assert!(script.sorted.lock().unwrap().is_empty(), "nothing was sorted");
}

/// #960, found in log #8 after it was filed (DGX tasks 316, 321): the
/// body quoted `kept` above a table that showed duplicates once. One row
/// kept in both links of a chain is one table row, and the chain's
/// `distinct` says so; each link's own too.
pub(super) async fn a_row_kept_in_two_links_counts_once_in_distinct(pool: &sqlx::PgPool) {
    let sift1 = |from: usize| {
        let mut c = sift(1, None);
        c["parameters"]["from"] = json!(from);
        c
    };
    // One item per link: 10, 10 again, then 20. The chain shows 2 rows —
    // not 3 (each link's `distinct` summed) nor 1 (this link's rows left out).
    let mut script = Script::new(&[
        json!({"steps": steps(&[1, 2]), "call": search(1, hits(&["m1", "m2", "m3"]))}),
        json!({"call": sift1(0)}),
        json!({"call": sift1(1)}),
        json!({"call": sift1(2)}),
        json!({"tick": tick(1, "sorted"), "infeasible": {"reason": "counted"}}),
    ])
    .sorting(&[keep(10), keep(10), keep(20)]);
    script.sift_cfg.max_reads = 1;
    run(pool, &script, new_task(pool, 5).await).await;
    let (second, third) = (summary_seen(&script, 3), summary_seen(&script, 4));
    assert_eq!(second["chain"], json!({"sifts": 2, "looked_at": 2, "kept": 2, "distinct": 1}), "{second}");
    assert_eq!((third["kept"].clone(), third["distinct"].clone()), (json!(1), json!(1)), "the link's own: {third}");
    assert_eq!(third["chain"], json!({"sifts": 3, "looked_at": 3, "kept": 3, "distinct": 2}), "{third}");
}

/// #960 item 2 (DGX task 314): an answer that names no table after a sift
/// that kept rows is shown back once, naming the scrapbook. The re-asked
/// reply is used as it is: with the table, or the same answer again.
pub(super) async fn an_answer_without_the_table_is_shown_back_once(pool: &sqlx::PgPool) {
    // The re-ask's reply: with the table, the same answer again, or none
    // usable (out of script) — which keeps the first answer, not fails the
    // task (review finding), and only that failed re-ask is a failed call.
    for again in ["table", "same", "unusable"] {
        let ctx = new_task(pool, 5).await;
        let name = format!("sb:{}:2", ctx.task_id);
        let mut turns = vec![
            json!({"steps": steps(&[1, 2]), "call": search(1, hits(&["m1", "m2"]))}),
            json!({"tick": tick(1, "listed"), "call": sift(2, None)}),
            json!({"tick": tick(2, "sorted"), "answer": {"body": "Two invoices."}}),
        ];
        match again {
            "table" => turns.push(json!({"tick": tick(2, "sorted"), "answer": {"body": "Two invoices:", "table": {"scrapbook": name}}})),
            "same" => turns.push(json!({"tick": tick(2, "sorted"), "answer": {"body": "Two invoices."}})),
            _ => {}
        }
        let script = Script::new(&turns).sorting(&[keep(10), keep(20)]);
        let r = run(pool, &script, ctx).await;
        let reasks = script.reasks.lock().unwrap().clone();
        assert_eq!(reasks.len(), 1, "{reasks:?}");
        assert!(reasks[0].contains(&name) && reasks[0].contains("kept 2"), "{reasks:?}");
        let b = body(&r.result);
        match again {
            "table" => assert!(b.starts_with("Two invoices:") && b.contains("| 20 | m2 |"), "{b}"),
            _ => assert_eq!(b, "Two invoices.", "{again}: the answer is used"),
        }
        let failed = u32::from(again == "unusable");
        assert_eq!(r.result.failed_llm_calls, failed, "{again}");
        if again == "unusable" {
            // #1047: the failed re-ask's row carries its own facts, not the first answer's.
            let rows = crate::scheduler::notebook::test_harness::rows(pool, r.task_id, "agent", "plan.formulate_failed").await;
            let flags: Vec<_> = rows.iter().map(|v| (v["thinking"].clone(), v["thinking_suppressed_retry"].clone())).collect();
            assert_eq!(flags, [(json!(false), json!(true))], "{rows:?}");
        }
    }
}

/// #973 (DGX task 359): with no sift run, an answer whose table names no
/// scrapbook ref is shown back once, saying to write the items in `body`.
/// The re-asked reply is used as it is: in prose, or the same bad table,
/// which shows its refusal line. #981: so is a well-formed ref to a sift of
/// its own task that never ran.
pub(super) async fn an_answer_table_naming_no_scrapbook_is_shown_back_once(pool: &sqlx::PgPool) {
    for own in [false, true] {
        for again in ["prose", "same"] {
            let ctx = new_task(pool, 5).await;
            let named = if own { format!("sb:{}:7", ctx.task_id) } else { "sb:emails_with_attachments".into() };
            let made_up = json!({"tick": tick(1, "listed"), "answer": {"body": "Here:", "table": {"scrapbook": named}}});
            let mut turns = vec![json!({"steps": steps(&[1]), "call": search(1, hits(&["m1"]))}), made_up.clone()];
            turns.push(match again {
                "prose" => json!({"tick": tick(1, "listed"), "answer": {"body": "Here: m1."}}),
                _ => made_up.clone(),
            });
            let script = Script::new(&turns);
            let r = run(pool, &script, ctx).await;
            let reasks = script.reasks.lock().unwrap().clone();
            assert_eq!(reasks.len(), 1, "{named}: {reasks:?}");
            assert!(reasks[0].contains(&named) && reasks[0].contains("`body`"), "{reasks:?}");
            let b = body(&r.result);
            match again {
                "prose" => assert_eq!(b, "Here: m1."),
                _ => assert!(b.starts_with("Here:") && b.contains("could not be included"), "{b}"),
            }
            assert_eq!(r.result.failed_llm_calls, 0, "{named} {again}");
        }
    }
}

/// #960 (DGX tasks 335, 342): the forced-answer turn is never shown back,
/// and twice it answered with no table after a sift that kept rows. On that
/// turn code attaches the newest sift's table: no re-ask, no extra model call.
pub(super) async fn a_forced_answer_without_the_table_gets_it_by_code(pool: &sqlx::PgPool) {
    // DGX task 351: the body also held the model's own partial table. A
    // table naming no refs (`[]`) is no table either.
    let mut answer = json!({"body": "Two invoices.\n\n| amount |\n|---|\n| 20 |"});
    for table in [None, Some(json!({"scrapbook": []}))] {
        if let Some(t) = table {
            answer["table"] = t;
        }
        // max_plans 1 → a cap of 2 turns (search, sift): the third is forced.
        let script = Script::new(&[
            json!({"steps": steps(&[1, 2]), "call": search(1, hits(&["m1", "m2"]))}),
            json!({"tick": tick(1, "listed"), "call": sift(2, None)}),
            json!({"tick": tick(2, "sorted"), "answer": answer.clone()}),
        ])
        .sorting(&[keep(10), keep(20)]);
        let r = run(pool, &script, new_task(pool, 1).await).await;
        assert!(script.reasks.lock().unwrap().is_empty(), "the forced turn is not shown back");
        let b = body(&r.result);
        assert!(b.starts_with("Two invoices.\n\n| amount | source |") && b.contains("| 20 | m2 |"), "{b}");
        assert_eq!(b.matches("| amount").count(), 1, "one table, the code's: {b}");
        assert!(b.contains(OWN_TABLE_NOTE), "{b}");
        // The steps are Personal too, so this pins the ceiling, not the rows' share
        // in it (the `Secret` table case in sift/tests.rs pins that).
        assert_eq!(last_ceiling(pool, r.task_id).await, json!("Personal"), "the answer's ceiling");
    }
}

/// #1012 (DGX task 398): the forced answer said nothing matched, with no
/// table, although earlier sifts had kept rows. Kept rows accumulate over the
/// sifts of one question, and the table's columns are the fields of each
/// (review finding). A sift that asked something else is not in it (kbench
/// world 1301, `mail.paid`, 2026-12-28: the invoices received were listed
/// under an answer about the ones paid).
pub(super) async fn a_forced_answer_gets_the_rows_of_the_question_asked_last(pool: &sqlx::PgPool) {
    let later = |step: u32, keep_if: &str, field: &str| {
        let mut s = sift(step, None);
        s["parameters"]["keep_if"] = json!(keep_if);
        s["parameters"]["fields"] = json!([field]);
        s
    };
    // max_plans 2 → a cap of 4 turns (search and three sifts): the fifth is forced.
    let script = Script::new(&[
        json!({"steps": steps(&[1, 2, 3, 4]), "call": search(1, hits(&["m1", "m2"]))}),
        json!({"tick": tick(1, "listed"), "call": sift(2, None)}),
        json!({"tick": tick(2, "sorted"), "call": later(3, "a receipt", "vendor")}),
        json!({"tick": tick(3, "sorted"), "call": later(4, "A  receipt", "paid")}),
        json!({"tick": tick(4, "sorted"), "answer": {"body": "None matched."}}),
    ])
    .sorting(&[keep(10), no(), json!({"keep": true, "fields": {"vendor": "Acme"}}), no(), no(), json!({"keep": true, "fields": {"paid": "yes"}})]);
    let r = run(pool, &script, new_task(pool, 2).await).await;
    let reasks = script.reasks.lock().unwrap().clone();
    assert!(reasks.is_empty(), "the forced turn is not shown back: {reasks:?}");
    let b = body(&r.result);
    // Newest first: sift 4's `paid`, then sift 3's `vendor`. They asked the
    // same, though the second time it was spaced and capitalised otherwise.
    assert!(b.starts_with("None matched.\n\n| paid | vendor | source |"), "the fields of both sifts of the question: {b}");
    assert!(b.contains("| yes |  | m2 |") && b.contains("|  | Acme | m1 |"), "both sifts' rows: {b}");
    assert!(!b.contains("| 10 |") && !b.contains("amount"), "sift 2 asked something else: its row and its field stay out: {b}");
    assert!(!b.contains("could not be included"), "{b}");
    // #1015: both sifts went over the same two hits: looked at 2, not 4.
    assert!(b.contains("2 kept of 2 looked at"), "each list counted once: {b}");
}

/// Issue 1026 (c): two questions over one list that keep the same message
/// count it once. Summed per sift, the note read "2 kept of 2 looked at"
/// above one row; five sifts over a 50-item list read "115 kept of 50".
pub(super) async fn one_item_kept_by_two_sifts_counts_once(pool: &sqlx::PgPool) {
    let mut vendor = sift(3, None);
    vendor["parameters"]["keep_if"] = json!("a receipt");
    vendor["parameters"]["fields"] = json!(["vendor"]);
    let ctx = new_task(pool, 5).await;
    let refs = json!([format!("sb:{}:3", ctx.task_id), format!("sb:{}:2", ctx.task_id)]);
    let script = Script::new(&[
        json!({"steps": steps(&[1, 2, 3]), "call": search(1, hits(&["m1", "m2"]))}),
        json!({"tick": tick(1, "listed"), "call": sift(2, None)}),
        json!({"tick": tick(2, "sorted"), "call": vendor}),
        json!({"tick": tick(3, "sorted"), "answer": {"body": "Found:", "table": {"scrapbook": refs}}}),
    ])
    .sorting(&[keep(10), no(), json!({"keep": true, "fields": {"vendor": "Acme"}}), no()]);
    let r = run(pool, &script, ctx).await;
    let b = body(&r.result);
    assert!(b.contains("| Acme | 10 | m1 |"), "one row: {b}");
    assert!(b.ends_with("1 kept of 2 looked at."), "one item, not two: {b}");
}

/// #1023 review finding: a draft used in place of its rewrite was never
/// shown back for a missing table (it was to be rewritten), so code attaches
/// the table, as on a forced answer, and takes out the body's own copy.
pub(super) async fn a_draft_used_for_its_rewrite_gets_the_table(pool: &sqlx::PgPool) {
    let mut script = Script::raw(&[
        json!({"steps": steps(&[1, 2]), "call": search(1, hits(&["m1", "m2"]))}).to_string(),
        json!({"tick": tick(1, "listed"), "call": sift(2, None)}).to_string(),
        json!({"tick": tick(2, "sorted"), "answer": {"body": "One invoice.\n\n| amount |\n|---|\n| 10 |"}}).to_string(),
        TIMEOUT.into(),
    ])
    .sorting(&[keep(10), no()]);
    script.thinks = false;
    let r = run(pool, &script, new_task(pool, 5).await).await;
    let b = body(&r.result);
    assert!(b.starts_with("One invoice.\n\n| amount | source |") && b.contains("| 10 | m1 |"), "the code's table: {b}");
    assert!(b.contains(OWN_TABLE_NOTE) && b.contains("1 kept of 2 looked at"), "{b}");
}

/// #964 (DGX task 337): a 68 KB search was handoff-stashed, so its step's
/// result was the placeholder and the sift over it was refused ("the result
/// has no results"). The sift reads the stash back whole.
pub(super) async fn a_sift_over_a_stashed_search_reads_the_stash(pool: &sqlx::PgPool) {
    let mut first = search(1, hits(&["m1", "m2"]));
    first["parameters"]["stash"] = json!(true);
    let script = Script::new(&[
        json!({"steps": steps(&[1, 2]), "call": first}),
        json!({"tick": tick(1, "listed"), "call": sift(2, None)}),
        json!({"tick": tick(2, "sorted"), "infeasible": {"reason": "seen"}}),
    ])
    .sorting(&[keep(10), no()]);
    let r = run(pool, &script, new_task(pool, 5).await).await;
    let planner_saw: Value = serde_json::from_str(&script.messages()[1]).unwrap();
    let shown = planner_saw["current_step"]["last_result"]["output"].to_string();
    assert!(shown.contains("handoff_ref"), "the planner saw the placeholder: {shown}");
    let seen = summary_seen(&script, 2);
    assert_eq!((seen["looked_at"].clone(), seen["kept"].clone()), (json!(2), json!(1)), "{seen}");
    assert_eq!(rows(pool, r.task_id, 2).await.len(), 1);
}

/// #968: a read over the dispatch cap (a long mail) was handoff-stashed, so
/// the sorter was shown the placeholder's 1 KiB head, not the mail. The
/// sift reads it back whole and shows the sorter the read's own head, at
/// the sorter's cap, as for any long read.
pub(super) async fn a_stashed_read_reaches_the_sorter_as_its_text(pool: &sqlx::PgPool) {
    let mut call = sift(2, Some(("mail", "mail.read")));
    call["parameters"]["read"]["parameters"]["stash"] = json!(true);
    let script = Script::new(&[
        json!({"steps": steps(&[1, 2]), "call": search(1, hits(&["m1"]))}),
        json!({"tick": tick(1, "listed"), "call": call}),
        json!({"tick": tick(2, "sorted"), "infeasible": {"reason": "seen"}}),
    ])
    .sorting(&[keep(10)]);
    run(pool, &script, new_task(pool, 5).await).await;
    let sorted = script.sorted.lock().unwrap().clone();
    assert_eq!(sorted.len(), 1);
    assert!(sorted[0].contains("text of m1"), "the read's text, past the placeholder's head: {}", sorted[0]);
    assert!(!sorted[0].contains("handoff_ref"), "not the placeholder: {}", sorted[0]);
}

/// #968 review: a stashed read evicted before the sift reads it back is a
/// failed read, not its placeholder's head sorted as the read.
pub(super) async fn an_evicted_stashed_read_is_a_failed_read(pool: &sqlx::PgPool) {
    let mut call = sift(2, Some(("mail", "mail.read")));
    call["parameters"]["read"]["parameters"]["stash"] = json!("gone");
    let script = Script::new(&[
        json!({"steps": steps(&[1, 2]), "call": search(1, hits(&["m1"]))}),
        json!({"tick": tick(1, "listed"), "call": call}),
        json!({"tick": tick(2, "sorted"), "infeasible": {"reason": "seen"}}),
    ])
    .sorting(&[keep(10)]);
    run(pool, &script, new_task(pool, 5).await).await;
    let sorted = script.sorted.lock().unwrap().clone();
    assert_eq!(sorted.len(), 1);
    assert!(!sorted[0].contains("handoff_ref"), "not the placeholder: {}", sorted[0]);
    let seen = summary_seen(&script, 2);
    assert_eq!(seen["failed_reads"], json!(1), "{seen}");
    assert_eq!(seen["read_errors"], json!({"HANDOFF_NOT_FOUND": 1}), "an eviction has its code: {seen}");
}

/// #964 review: a stash is purged whenever the loop returns, a suspend too,
/// so a resumed sift over a stashed step finds it gone. The sift says how
/// to get it back — the same call under a new id — and the repeat guard
/// lets that call through, its result no longer to hand.
pub(super) async fn a_sift_over_a_purged_stash_says_how_and_the_call_is_made_again(pool: &sqlx::PgPool) {
    let stashed = |step: u32| {
        let mut c = search(step, hits(&["m1", "m2"]));
        c["parameters"]["stash"] = json!(true);
        c
    };
    let purge = json!({"step": 2, "tool": "mail", "method": "mail.purge", "parameters": {"purge": true},
                       "returns": "r", "done_when": "d", "classification": "Personal"});
    let mut again = sift(5, None);
    again["parameters"]["over"] = json!({"step": 4});
    let script = Script::new(&[
        json!({"steps": steps(&[1, 2, 3]), "call": stashed(1)}),
        json!({"tick": tick(1, "listed"), "call": purge}),
        json!({"tick": tick(2, "purged"), "call": sift(3, None)}),
        json!({"steps": steps(&[1, 2, 4, 5]), "call": stashed(4)}),
        json!({"tick": tick(4, "listed"), "call": again}),
        json!({"tick": tick(5, "sorted"), "infeasible": {"reason": "seen"}}),
    ])
    .sorting(&[keep(10), no()]);
    let r = run(pool, &script, new_task(pool, 5).await).await;
    let v: Value = serde_json::from_str(&script.messages()[3]).unwrap();
    let blocks = v["blocks"].to_string();
    assert!(blocks.contains("no longer held") && blocks.contains("under a new id"), "{blocks}");
    let searches = r.tools.dispatched.lock().unwrap().iter().filter(|m| *m == "mail.search").count();
    assert_eq!(searches, 2, "the same search, made again: not a repeat");
    // The sift over the new step read the stash made again: one of two kept.
    assert_eq!(rows(pool, r.task_id, 5).await.len(), 1);
}

/// #956 (DGX Q6, 35 discarded turns): a repeat of a call whose result is
/// stashed and still held is not run, and the reason names the stash rather
/// than "its facts belong in your findings" — the model saw only the
/// placeholder.
pub(super) async fn a_repeat_of_a_held_stash_names_it(pool: &sqlx::PgPool) {
    let mut first = search(1, hits(&["m1"]));
    first["parameters"]["stash"] = json!(true);
    let script = Script::new(&[
        json!({"steps": steps(&[1, 2]), "call": first.clone()}),
        json!({"call": first}),
        json!({"infeasible": {"reason": "seen"}}),
    ]);
    let r = run(pool, &script, new_task(pool, 5).await).await;
    assert_eq!(*r.tools.dispatched.lock().unwrap(), ["mail.search"], "the repeat never ran");
    // The ref the planner was shown with the first result.
    let shown = &script.messages()[1];
    let at = shown.find("sha256:").expect("the placeholder's ref is shown");
    let stash = &shown[at..at + 7 + 64];
    let v: Value = serde_json::from_str(&script.messages()[2]).unwrap();
    let block = v["blocks"][0].as_str().unwrap();
    assert!(block.starts_with("repeated call:") && block.contains(stash) && !block.contains("findings"), "{block}");
}

/// #960 item 1 (DGX tasks 308, 309, 316): a table named with no
/// `order_by` came out in the order the items were found. With a `date`
/// field it is newest first — and an `order_by` named still wins (review
/// finding), unless it names no field (#965: a typo is the default order).
/// A `columns` name no kept row has is said under the table (#956).
pub(super) async fn a_table_with_no_order_named_is_newest_first(pool: &sqlx::PgPool) {
    for named in [None, Some("date"), Some("Datum")] {
        let ctx = new_task(pool, 5).await;
        let mut call = sift(2, None);
        call["parameters"]["fields"] = json!(["date"]);
        let dated = |d: &str| json!({"keep": true, "fields": {"date": d}});
        let mut table = json!({"scrapbook": format!("sb:{}:2", ctx.task_id)});
        if let Some(column) = named {
            table["order_by"] = json!({"column": column, "desc": false});
        }
        if named == Some("Datum") {
            // #956: a column no kept row has is named under the table too.
            table["columns"] = json!(["date", "vendor", "source"]);
        }
        let script = Script::new(&[
            json!({"steps": steps(&[1, 2]), "call": search(1, hits(&["m1", "m2", "m3"]))}),
            json!({"tick": tick(1, "listed"), "call": call}),
            json!({"tick": tick(2, "sorted"), "answer": {"body": "Dated:", "table": table}}),
        ])
        .sorting(&[dated("2026-01-05"), dated("2026-03-01"), dated("2025-12-24")]);
        let b = body(&run(pool, &script, ctx).await.result);
        let at = |d: &str| b.find(d).expect(&b);
        let (new, mid, old) = (at("2026-03-01"), at("2026-01-05"), at("2025-12-24"));
        match named {
            Some("date") => assert!(old < mid && mid < new, "the order named: {b}"),
            _ => assert!(new < mid && mid < old, "{named:?}: newest first: {b}"),
        }
        let said = b.contains("the order named matches no column");
        assert_eq!(said, named == Some("Datum"), "a dropped order is said: {b}");
        let empty = b.contains("the column `vendor` is empty") && !b.contains("the column `date`");
        assert_eq!(empty, named == Some("Datum"), "only the empty column is named: {b}");
    }
}

/// #960 item 3 (DGX task 315): 37 of 50 booking mails were `unread` — the
/// read named an attachment and they had none. With a list of reads each
/// item takes the first that applies, all in the one reviewed plan.
pub(super) async fn an_item_with_no_attachment_takes_the_next_read(pool: &sqlx::PgPool) {
    let hits = json!([{"id": "m1", "subject": "about m1", "files": ["a.pdf"]}, {"id": "m2", "subject": "about m2", "files": []}]);
    let mut call = sift(2, None);
    call["parameters"]["read"] = json!([
        {"tool": "mail", "method": "mail.read", "parameters": {"id": "{id}", "file": "{files.*}"}},
        {"tool": "mail", "method": "mail.get_message", "parameters": {"id": "{id}"}},
    ]);
    let mut script = Script::new(&[
        json!({"steps": steps(&[1, 2]), "call": search(1, hits)}),
        json!({"tick": tick(1, "listed"), "call": call}),
        json!({"tick": tick(2, "sorted"), "infeasible": {"reason": "none kept"}}),
    ])
    .sorting(&[no(), no()]);
    script.sift_cfg.read_methods.push("mail.get_message".into());
    let r = run(pool, &script, new_task(pool, 5).await).await;
    assert_eq!(r.review.plans.lock().unwrap()[1], ["mail.read", "mail.get_message"], "one reviewed plan");
    assert_eq!(*r.tools.dispatched.lock().unwrap(), ["mail.search", "mail.read", "mail.get_message"]);
    let seen = summary_seen(&script, 2);
    assert_eq!((seen["reads"].clone(), seen["unread"].clone()), (json!(2), json!(0)), "{seen}");
    assert_eq!(seen["items_per_read"], json!([1, 1]), "a fall-through is visible: {seen}");
    assert!(seen.get("unread_why").is_none(), "{seen}");
    assert!(seen.get("elements_unread").is_none(), "nothing dropped, nothing said: {seen}");
    assert!(script.sorted.lock().unwrap()[1].contains("text of m2"), "m2 was read with the message read");
}

/// #956: a fan-out element the path after the `*` names nothing in got no
/// read, and the item still counted as read; the summary counts it — summed
/// over the items looked at only (the sorter fails on the third, PR #1051).
pub(super) async fn a_fan_out_element_without_the_path_is_counted(pool: &sqlx::PgPool) {
    let hit = |id: &str| json!({"id": id, "subject": format!("about {id}"), "files": [{"name": "a.pdf"}, {"size": 3}]});
    let hits = json!([hit("m1"), hit("m2"), hit("m3")]);
    let mut call = sift(2, None);
    call["parameters"]["read"] =
        json!([{"tool": "mail", "method": "mail.read", "parameters": {"id": "{id}", "file": "{files.*.name}"}}]);
    let script = Script::new(&[
        json!({"steps": steps(&[1, 2]), "call": search(1, hits)}),
        json!({"tick": tick(1, "listed"), "call": call}),
        json!({"tick": tick(2, "sorted"), "infeasible": {"reason": "none kept"}}),
    ])
    .sorting(&[no(), no()]);
    let r = run(pool, &script, new_task(pool, 5).await).await;
    let seen = summary_seen(&script, 2);
    assert_eq!((seen["stopped"].clone(), seen["looked_at"].clone()), (json!("sorter_failed"), json!(2)), "{seen}");
    assert_eq!(seen["elements_unread"], json!(2), "m1 + m2, not m3 the sorter never reached: {seen}");
    assert_eq!(super::finished_row(pool, r.task_id).await["elements_unread"], json!(2), "and on `sift.finished`");
}

/// PR #1051 review: a resume reads the scrapbook, not the column alone. The
/// column lags at 4 (its mirror write failed) while sift 6 has rows, so the
/// run seeds past 6 and its next sift is 7, never a reused 6.
pub(super) async fn a_resume_seeds_past_the_last_sift_when_the_column_lags(pool: &sqlx::PgPool) {
    use crate::scheduler::runner::task_exec::seeded_budget;
    let task = new_task(pool, 5).await.task_id;
    assert_eq!(seeded_budget(pool, task, 4, 5).await, (4, 9), "no rows: the column seeds");
    let row = scrapbook::NewRow {
        kind: scrapbook::RowKind::Withheld,
        source: json!({"id": "m1"}),
        fields: json!({}),
        classification: "Personal".into(),
    };
    scrapbook::append_rows(pool, task, 6, &[row]).await.unwrap();
    assert_eq!(seeded_budget(pool, task, 4, 5).await, (6, 11), "a withheld-only sift counts too");
}
