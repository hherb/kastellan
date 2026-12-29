//! Which sifts code puts under an answer that names no table (item A of the
//! benchmark's findings, 2026-12-29): those of the question the run asked
//! last, and the model is asked for them only while that sift is the last
//! thing the task did. Every case here is a run that was seen.

use serde_json::json;

use super::super::chain::tests::{params, search_record, sift_record};
use super::super::*;
use super::ctx;
use crate::scheduler::inner_loop::StepOutcome;

/// An answer that names no table and refuses nothing.
fn plain() -> NotebookReply {
    serde_json::from_value(json!({"answer": {"body": "none"}})).unwrap()
}

/// Sift `sb:9:<n>`, a sift of its own that asked `keep_if` and kept `kept`.
fn sift(n: u32, keep_if: &str, kept: u64) -> PlanRecord {
    sift_record(params(0, keep_if), json!({"scrapbook": format!("sb:9:{n}"), "kept": kept}))
}

/// Sift `sb:9:<n>`, which kept nothing and stopped with `remaining` items unread.
fn stopped(n: u32, keep_if: &str, remaining: u64) -> PlanRecord {
    sift_record(params(0, keep_if), json!({"scrapbook": format!("sb:9:{n}"), "kept": 0, "remaining": remaining}))
}

/// A call that is no sift (a search for step 1), which succeeded or failed.
fn call(ok: bool) -> PlanRecord {
    let outcome = if ok { StepOutcome::Ok(json!([])) } else { StepOutcome::Err { code: "UPSTREAM".into(), detail: "down".into() } };
    search_record(1, outcome)
}

/// The scrapbooks the table attached to a forced answer names.
fn forced(plans: &[PlanRecord]) -> Option<Vec<String>> {
    forced_table(&plain(), plans).map(|t| t.scrapbook.refs().to_vec())
}

fn names(ns: &[&str]) -> Option<Vec<String>> {
    Some(ns.iter().map(|n| n.to_string()).collect())
}

/// kbench world 1301, `mail.paid` (inkling, 2026-12-28): three sifts asked
/// three things and kept 21 invoices received, 1 payment and 1 receipt. The
/// forced answer named the one invoice it had seen paid, and the table under
/// it listed all three sifts' rows: the invoices received, under an answer
/// about the ones paid. A forced table now shows the rows of the question
/// asked last.
#[test]
fn a_forced_table_shows_the_question_asked_last_not_every_sift() {
    let paid_1301 = [sift(3, "an invoice I received", 21), sift(5, "says an invoice was paid", 1), sift(7, "a payment confirmation", 1)];
    assert_eq!(forced(&paid_1301), names(&["sb:9:7"]), "the other two sifts asked other questions");
    // DGX task 342: 58 payments, then 9 of the kind asked for.
    assert_eq!(forced(&[sift(2, "a payment", 58), sift(4, "a payment of a fine", 9)]), names(&["sb:9:4"]));
    // One question over several lists is still joined (#1012), however the
    // criterion was spaced or capitalised the second time.
    let twice = [sift(2, "an invoice  I received", 12), sift(4, "An invoice I received", 30)];
    assert_eq!(forced(&twice), names(&["sb:9:4", "sb:9:2"]));
    // DGX task 398 as it ran: the second sift and the last asked other things.
    // The last one stopped before it decided anything, so the question asked
    // last *with rows* is the first and third sifts'; the unread items of
    // another question are not this table's to count.
    let task_398 = [sift(2, "an invoice", 12), sift(4, "a bill or statement", 11), sift(6, "an invoice", 30), stopped(8, "the newest invoice", 50)];
    assert_eq!(forced(&task_398), names(&["sb:9:6", "sb:9:2"]));
    // A sift of the same question that stopped with items unread still joins, for the note (#1015).
    assert_eq!(forced(&[sift(2, "an invoice", 12), stopped(4, "an invoice", 40)]), names(&["sb:9:2", "sb:9:4"]));
    // A later question that found nothing leaves the rows of the one before it:
    // a forced answer was cut off, and those rows are the last the run has.
    assert_eq!(forced(&[sift(2, "an invoice", 5), sift(4, "an unpaid invoice", 0)]), names(&["sb:9:2"]));
    assert_eq!(forced(&[sift(2, "an invoice", 0), stopped(4, "a receipt", 9)]), None, "nothing kept: no table");
    // A sift whose parameters cannot be read (none that ran has such) asked
    // nobody knows what: it is a question of its own, also beside another such.
    let unread = |n: u32| sift_record(json!({"keep_if": 7}), json!({"scrapbook": format!("sb:9:{n}"), "kept": 3}));
    assert_eq!(forced(&[unread(2), unread(4)]), names(&["sb:9:4"]));
}

/// kbench world 1301, `mail.paid` (qwen4, 2026-12-28): the answer named the
/// four paid invoices and no table. Shown back, it was offered three sifts of
/// three questions, took all three, and the table listed unpaid invoices too.
/// The show-back now offers the question asked last.
#[test]
fn the_show_back_offers_the_question_asked_last() {
    let plans = vec![sift(9, "an invoice with a number", 4), sift(11, "a notice that an invoice was paid", 2), sift(16, "the body says a numbered invoice was paid", 4)];
    let why = table_left_out(&plain(), &ctx(plans)).unwrap_err();
    assert!(why.contains("sift sb:9:16 kept 4 items") && !why.contains("sb:9:11") && !why.contains("sb:9:9"), "{why}");
    assert!(why.contains(r#"{"scrapbook": "sb:9:16"}"#), "one sift: a plain ref: {why}");
    // A table that names nothing it can show (#973) is told the same sifts.
    let made_up: NotebookReply = serde_json::from_value(json!({"answer": {"body": "x", "table": {"scrapbook": "sb:paid"}}})).unwrap();
    let plans = vec![sift(9, "an invoice with a number", 4), sift(16, "the body says a numbered invoice was paid", 4)];
    let why = table_left_out(&made_up, &ctx(plans)).unwrap_err();
    assert!(why.contains("sb:9:16") && !why.contains("sb:9:9"), "{why}");
}

/// kbench world 1302, `mail.paid` (inkling, 2026-12-28): a sift kept two
/// invoices with attachments, eight searches and a read followed, and the
/// answer named the four paid invoices, rightly. Shown back for the sift's
/// table it added it, and the answer then listed an unpaid invoice. A sift
/// the task went on from was a step on the way: the answer is not shown back
/// for it. The model may still name its table.
#[test]
fn an_answer_is_not_shown_back_for_a_sift_the_task_went_on_from() {
    let asked = |plans: Vec<PlanRecord>| table_left_out(&plain(), &ctx(plans));
    assert_eq!(asked(vec![sift(5, "an invoice", 2), call(true)]), Ok(()), "a call was made since the sift");
    assert!(asked(vec![sift(5, "an invoice", 2)]).is_err(), "the sift is the last thing the task did");
    assert!(asked(vec![call(true), sift(5, "an invoice", 2)]).is_err(), "a call before the sift is its list");
    assert!(asked(vec![sift(5, "an invoice", 2), call(false)]).is_err(), "a call that failed found nothing new");
    // The next page of the same question: its last sift is the last thing done.
    let pages = vec![sift(5, "an invoice", 3), call(true), sift(7, "an invoice", 0)];
    assert!(asked(pages).unwrap_err().contains("sift sb:9:5 kept 3 items"), "the same question, sifted again");
    // Another question asked after it, which found nothing: the task went on.
    assert_eq!(asked(vec![sift(5, "an invoice", 3), sift(7, "an unpaid invoice", 0)]), Ok(()));
    // The forced answer cannot be asked, so its table is attached all the same.
    assert_eq!(forced(&[sift(5, "an invoice", 2), call(true)]), names(&["sb:9:5"]));
    // An answer that asked for a table and named nothing showable still gets its fix (#973).
    let made_up: NotebookReply = serde_json::from_value(json!({"answer": {"body": "x", "table": {"scrapbook": "sb:paid"}}})).unwrap();
    assert!(table_left_out(&made_up, &ctx(vec![sift(5, "an invoice", 2), call(true)])).unwrap_err().contains("sb:9:5"));
}

/// #1044: the answer code writes when the forced turn gave none says "this is
/// what it found, not checked against the question", so its table is every
/// sift's that kept rows, whatever each asked, and each that stopped unread.
#[test]
fn a_code_written_answer_s_table_is_everything_found() {
    let found = |plans: &[PlanRecord]| found_table(plans).map(|t| t.scrapbook.refs().to_vec());
    let task_398 = [sift(2, "an invoice", 12), sift(4, "a bill or statement", 11), sift(6, "an invoice", 30), stopped(8, "the newest invoice", 50)];
    assert_eq!(found(&task_398), names(&["sb:9:6", "sb:9:4", "sb:9:2", "sb:9:8"]));
    assert_eq!(found(&[sift(2, "an invoice", 0), stopped(4, "a receipt", 9)]), None, "nothing kept: no table");
    assert_eq!(found(&[]), None);
    let one = found_table(&[sift(3, "an invoice", 4)]).expect("a table");
    assert_eq!((one.scrapbook, one.columns, one.order_by, one.limit), (Refs::One("sb:9:3".into()), None, None, None));
}
