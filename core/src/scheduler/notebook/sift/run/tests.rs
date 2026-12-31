use super::*;
use super::check::check_from;

#[test]
fn the_stop_reasons_are_the_words_the_prompt_names() {
    let words: Vec<&str> = [Stop::Time, Stop::Cancelled, Stop::SorterFailed, Stop::ReadsNotRun, Stop::Error].map(Stop::as_str).to_vec();
    assert_eq!(words, ["time", "cancelled", "sorter_failed", "reads_not_run", "error"]);
}

/// DGX task 322 (#960 re-measure #9): the model sifted a 27-row scrapbook
/// `from` 64 (the search's `next_from`). The sift took no items and reported
/// `looked_at: 0, remaining: 0` as a success, which the model then misread
/// twice. A `from` past the end is refused with the list's length instead;
/// an empty list at `from` 0 is an honest zero and still runs.
#[test]
fn a_from_past_the_end_of_the_list_is_refused_with_its_length() {
    let why = check_from(64, 27, None).unwrap_err();
    assert!(why.contains("64") && why.contains("27 items") && why.contains("past the end"), "{why}");
    assert!(check_from(27, 27, None).is_err(), "`from` equal to the length takes nothing either");
    assert_eq!(check_from(26, 27, None), Ok(()));
    assert_eq!(check_from(0, 0, None), Ok(()), "an empty list from 0 is a real, empty sift");
}

/// Review of the paging sift: the list goes on after the items that are held,
/// so "past the end" is untrue, of a `from` that code itself may have given.
/// The refusal says where the next page is instead.
#[test]
fn a_from_past_the_pages_that_are_held_is_told_where_the_next_one_is() {
    use super::super::next_page::Next;
    let step = crate::scheduler::notebook::sift::chain::tests::search_record(1, StepOutcome::Ok(json!({}))).plan.steps.remove(0);
    let named = check_from(120, 50, Some(&Next::FetchedBy(3))).unwrap_err();
    assert!(named.contains("`over` step 3") && !named.contains("the end of this list"), "{named}");
    let gone = check_from(120, 50, Some(&Next::Call(step))).unwrap_err();
    assert!(gone.contains("not held") && gone.contains("50 items") && !gone.contains("the end of this list"), "{gone}");
    assert_eq!(check_from(49, 50, Some(&Next::FetchedBy(3))), Ok(()));
}

/// #1022 part 2: a bare `id` names an item only within its tool, so it is
/// written with the tool — `{"id": 3}` from two tools is two rows. A key
/// that names the item anywhere (`message_id`, `url`) is left as it is, and
/// so is a scrapbook row's own source.
#[test]
fn a_bare_id_source_is_written_with_its_tool() {
    assert_eq!(source_of(&json!({"id": 3, "title": "x"}), "kv"), json!({"id": 3, "tool": "kv"}));
    assert_ne!(source_of(&json!({"id": 3}), "kv"), source_of(&json!({"id": 3}), "notes"));
    assert_eq!(source_of(&json!({"id": "1", "url": "https://a"}), "web"), json!({"id": "1", "url": "https://a"}));
    assert_eq!(source_of(&json!({"message_id": "37477"}), "mail"), json!({"message_id": "37477"}));
    assert_eq!(source_of(&json!({"title": "x"}), "kv"), json!({}));
    let row = json!({"source": {"id": 3, "tool": "kv"}, "fields": {}});
    assert_eq!(source_of(&row, "scrapbook"), json!({"id": 3, "tool": "kv"}));
}

/// Issue 1053 (3): an operator's cancel seen while the reads ran ends the
/// sift before sorting, and its `sift.finished` read `reads_not_run`. A
/// cancel is named as one; any other early end (a block, a refusal, another
/// outcome) is still `reads_not_run`.
#[test]
fn a_cancel_during_the_reads_is_named_a_cancel() {
    let finished = |outcome| Executed::Finished(Box::new(execute::Finished { outcome, insight: None, skill: None, python_skill: None }));
    assert_eq!(not_run_stop(&finished(Outcome::Cancelled)), Stop::Cancelled);
    assert_eq!(not_run_stop(&Executed::Again), Stop::ReadsNotRun);
    assert_eq!(not_run_stop(&finished(Outcome::Failed("blocked".into()))), Stop::ReadsNotRun);
}

/// The three errors a sift's rows hold are cut alike, by characters: a cut
/// by bytes could split one.
#[test]
fn an_error_in_a_sift_row_is_cut_to_the_rows_cap() {
    use crate::scheduler::inner_loop::llm_failure::FAILED_ROW_ERROR_CHARS;
    let long = "é".repeat(FAILED_ROW_ERROR_CHARS + 100);
    assert_eq!(rows::row_error(&long).chars().count(), FAILED_ROW_ERROR_CHARS);
    assert_eq!(rows::row_error(&"the sorter is gone"), "the sorter is gone", "a short one is kept whole");
}
