//! A sift in the notebook loop (#922), against a real Postgres, a scripted
//! model and sorter, and scripted tools ([`crate::scheduler::notebook::test_harness`]).
//! One cluster, one task per case; skips like the other PG-backed scheduler
//! tests (run with `KASTELLAN_PG_BIN_DIR` set on the Mac).

use std::time::{Duration, Instant};

use kastellan_db::notebook::EntryKind;
use kastellan_db::scrapbook::{self, RowKind};
use serde_json::{json, Value};

use crate::scheduler::notebook::test_harness::*;

mod review_findings;
use review_findings::*;
mod measure_findings;
use measure_findings::*;
mod stop_findings;
use stop_findings::*;
mod earlier_turn_findings;
use earlier_turn_findings::*;
mod loop_cases;
use loop_cases::*;
mod unread_reply_findings;
use unread_reply_findings::*;
mod group_findings;
use group_findings::*;
mod page_findings;
use page_findings::*;
mod follow_cases;
use follow_cases::*;
mod floor_cases;
use floor_cases::*;

fn search(step: u32, hits: Value) -> Value {
    json!({"step": step, "tool": "mail", "method": "mail.search", "parameters": {"hits": hits},
           "returns": "hits", "done_when": "listed", "classification": "Personal"})
}

fn hits(ids: &[&str]) -> Value {
    ids.iter().map(|id| json!({"id": id, "subject": format!("about {id}")})).collect()
}

/// A sift call for `step` over step 1's `results`, reading each hit with
/// `read` (`None`: decided on the hit alone).
fn sift(step: u32, read: Option<(&str, &str)>) -> Value {
    let mut params = json!({"over": {"step": 1}, "items": "results", "keep_if": "an invoice", "fields": ["amount"]});
    if let Some((tool, method)) = read {
        params["read"] = json!({"tool": tool, "method": method, "parameters": {"id": "{id}"}});
    }
    json!({"step": step, "tool": "sift", "method": "sift.run", "parameters": params,
           "returns": "kept", "done_when": "sorted", "classification": "Personal"})
}

fn keep(amount: u32) -> Value {
    json!({"keep": true, "fields": {"amount": amount}})
}

fn no() -> Value {
    json!({"keep": false})
}

/// The three turns of a simple sift: search, sift, answer — and the same
/// answer again, for when the sift kept rows and the answer is shown back
/// for naming no table (#960).
fn three_turns(hit_ids: &[&str], read: Option<(&str, &str)>) -> Vec<Value> {
    let answer = json!({"tick": tick(2, "sorted"), "answer": {"body": "done"}});
    vec![
        json!({"steps": steps(&[1, 2]), "call": search(1, hits(hit_ids))}),
        json!({"tick": tick(1, "listed"), "call": sift(2, read)}),
        answer.clone(),
        answer,
    ]
}

/// The sift summary the model saw on the turn after the sift.
fn summary_seen(script: &Script, turn: usize) -> Value {
    let v: Value = serde_json::from_str(&script.messages()[turn]).unwrap();
    v["current_step"]["last_result"]["output"].clone()
}

async fn rows(pool: &sqlx::PgPool, task: i64, sift: i32) -> Vec<scrapbook::Row> {
    scrapbook::rows(pool, task, sift).await.unwrap()
}

/// Every leg below runs on one cluster, on a thread with a big stack: this
/// test needed 1.75 to 1.9 MiB of a test thread's 2 MiB when it moved, a
/// few legs short of the overflow `the_notebook_loop` met (see
/// `test_harness::big_stack`).
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn the_sift_loop() {
    block_on_big_stack("the_sift_loop", the_sift_loop_legs);
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
async fn the_sift_loop_legs() {
    if kastellan_tests_common::skip_if_no_supervisor() {
        return;
    }
    let Some(bin_dir) = kastellan_tests_common::pg_bin_dir_or_skip() else { return };
    let suffix = format!("sft-{}", kastellan_tests_common::unique_suffix());
    let service = format!("kastellan-sched-test-pg-{suffix}");
    let cluster =
        tokio::task::block_in_place(|| kastellan_tests_common::bring_up_pg_cluster(&bin_dir, "sf-d", "sf-l", &service));
    kastellan_db::probe::run(&cluster.conn_spec, "core", "startup", json!({"purpose": "sift-loop-unit"}))
        .await
        .expect("cluster is up: a failed startup probe is a failure, not a skip (issue 1005)");
    // The cluster is up, so a failed connect is a failure, not a skip.
    let pool = kastellan_db::pool::connect_runtime_pool(&cluster.conn_spec).await.expect("runtime pool");

    a_sift_reviews_its_reads_as_one_plan_and_keeps_true_positives(&pool).await;
    a_failed_read_does_not_stop_the_sift(&pool).await;
    an_injected_item_is_withheld_and_never_sorted(&pool).await;
    a_blocked_sift_is_a_failed_step_and_writes_no_rows(&pool).await;
    more_items_than_max_reads_reports_remaining(&pool).await;
    a_sorter_reply_that_does_not_parse_is_undecided(&pool).await;
    a_sift_over_a_non_list_is_refused_in_words(&pool).await;
    a_read_off_the_allowlist_is_refused_before_review(&pool).await;
    an_escalated_sift_resumes_without_redispatching(&pool).await;
    the_deadline_stops_sorting_and_keeps_the_partial_scrapbook(&pool).await;
    an_answer_table_renders_every_kept_row_after_the_body(&pool).await;
    an_answer_table_naming_another_conversations_scrapbook_is_not_included(&pool).await;
    a_follow_up_sifts_an_earlier_scrapbook_without_searching(&pool).await;
    an_answer_table_of_an_earlier_turns_scrapbook_carries_its_class(&pool).await;
    a_scrapbook_ref_outside_the_conversation_is_refused(&pool).await;
    may_read_only_this_task_and_its_conversation(&pool).await;
    an_injected_kept_field_leaves_the_summary_readable(&pool).await;
    a_read_template_that_names_no_field_says_so(&pool).await;
    a_cancel_during_sorting_ends_the_task_and_keeps_the_rows(&pool).await;
    a_sorter_failure_stops_the_sift_and_its_item_is_next(&pool).await;
    a_sorter_call_failing_past_the_deadline_is_a_time_stop(&pool).await;
    a_second_sift_over_the_same_step_walks_on_from_next_from(&pool).await;
    a_criterion_the_screen_blocks_leaves_the_ref_and_the_counts(&pool).await;
    an_ordinary_plan_stops_at_its_first_failed_step(&pool).await;
    a_forced_answer_turn_never_dispatches_steps(&pool).await;
    a_table_naming_the_last_of_a_chain_shows_every_link(&pool).await;
    a_sift_from_past_the_end_is_refused_before_sorting(&pool).await;
    a_row_kept_in_two_links_counts_once_in_distinct(&pool).await;
    an_answer_without_the_table_is_shown_back_once(&pool).await;
    an_answer_table_naming_no_scrapbook_is_shown_back_once(&pool).await;
    a_forced_answer_without_the_table_gets_it_by_code(&pool).await;
    a_forced_answer_gets_the_rows_of_the_question_asked_last(&pool).await;
    one_item_kept_by_two_sifts_counts_once(&pool).await;
    a_draft_used_for_its_rewrite_gets_the_table(&pool).await;
    a_sift_over_a_stashed_search_reads_the_stash(&pool).await;
    a_sift_over_a_purged_stash_says_how_and_the_call_is_made_again(&pool).await;
    a_repeat_of_a_held_stash_names_it(&pool).await;
    a_stashed_read_reaches_the_sorter_as_its_text(&pool).await;
    an_evicted_stashed_read_is_a_failed_read(&pool).await;
    a_table_with_no_order_named_is_newest_first(&pool).await;
    an_item_with_no_attachment_takes_the_next_read(&pool).await;
    a_fan_out_element_without_the_path_is_counted(&pool).await;
    a_resume_seeds_past_the_last_sift_when_the_column_lags(&pool).await;
    a_body_table_stays_when_the_code_table_has_no_rows(&pool).await;
    an_empty_unfinished_sift_adds_its_remaining_not_its_columns(&pool).await;
    each_read_is_screened_with_its_own_tools_profile(&pool).await;
    a_chain_link_that_cannot_be_read_gives_no_distinct(&pool).await;
    a_sift_ticks_at_the_class_it_ran_at(&pool).await;
    a_sift_past_the_deadline_makes_no_reads(&pool).await;
    failed_reads_count_items_and_read_errors_name_the_codes(&pool).await;
    a_sift_whose_every_read_failed_sorts_nothing(&pool).await;
    a_failed_only_read_beside_an_item_with_none_still_sorts(&pool).await;
    the_item_the_sorter_failed_on_counts_no_read_error(&pool).await;
    a_db_error_mid_sift_writes_its_finished_row(&pool).await;
    an_earlier_turns_table_keeps_its_sifts_column_order(&pool).await;
    an_earlier_turns_chain_is_tabled_whole(&pool).await;
    an_earlier_turns_table_counts_what_its_sifts_looked_at(&pool).await;
    a_sift_over_a_step_whose_newest_call_failed_says_so(&pool).await;
    a_sift_over_a_step_whose_newest_call_was_blocked_says_so(&pool).await;
    an_error_dispatching_the_reads_writes_its_finished_row(&pool, &cluster.conn_spec).await;
    a_failed_cancel_check_fails_the_task_with_its_error(&pool, &cluster.conn_spec).await;
    a_sift_whose_turn_cannot_be_recorded_is_refused(&pool, &cluster.conn_spec).await;
    sift_finished_counts_why_each_item_was_undecided(&pool).await;
    a_sorter_call_the_backend_could_not_read_is_asked_again(&pool).await;
    any_other_sorter_5xx_stops_the_sift_at_once(&pool).await;
    a_second_unread_sorter_reply_stops_the_sift_and_its_item_is_next(&pool).await;
    an_unread_sorter_reply_past_the_deadline_is_not_asked_again(&pool).await;
    a_group_of_items_is_judged_by_one_call(&pool).await;
    an_item_a_group_left_undecided_is_asked_about_alone(&pool).await;
    a_withheld_item_is_in_no_group_and_shifts_no_number(&pool).await;
    a_failed_group_call_is_followed_by_one_call_per_item(&pool).await;
    an_item_decided_past_the_one_that_failed_is_not_counted(&pool).await;
    no_item_of_a_group_is_asked_alone_past_the_deadline(&pool).await;
    a_sift_at_the_end_of_a_page_names_the_next_one(&pool).await;
    a_next_page_the_task_already_has_is_named_by_its_step(&pool).await;
    a_page_another_page_replaced_is_fetched_again(&pool).await;
    a_next_page_no_longer_held_is_offered_again(&pool).await;
    a_sift_goes_through_the_pages_of_its_search(&pool).await;
    a_page_that_kept_nothing_is_the_last(&pool).await;
    an_empty_first_page_is_followed_by_the_second(&pool).await;
    an_empty_later_page_the_planner_listed_is_the_last(&pool).await;
    a_first_page_without_a_hit_is_followed_by_the_second(&pool).await;
    the_page_limit_holds_after_an_empty_first_page(&pool).await;
    a_second_page_that_cannot_be_fetched_after_an_empty_first_says_so(&pool).await;
    the_end_of_an_empty_first_page_leads_on(&pool).await;
    the_page_limit_ends_the_pages_and_offers_the_next(&pool).await;
    a_page_that_would_not_fit_in_half_the_time_is_not_begun(&pool).await;
    a_page_that_cannot_be_fetched_keeps_the_rows_before_it(&pool).await;
    a_sift_stopped_in_a_later_page_goes_on_from_there(&pool).await;
    blocked_reads_of_a_later_page_stop_the_sift_at_its_start(&pool).await;
    a_new_criterion_starts_at_the_first_page_and_fetches_none_twice(&pool).await;
    a_cancel_between_two_pages_ends_the_task_and_keeps_the_rows(&pool).await;
    an_escalated_page_suspends_the_task(&pool).await;
    a_cursor_that_leads_back_ends_the_pages(&pool).await;
    the_end_of_a_page_that_kept_something_leads_on(&pool).await;
    a_page_that_was_read_takes_back_why_none_was(&pool).await;
    a_page_used_again_keeps_its_class(&pool).await;
    a_page_begun_at_its_start_is_judged_by_itself(&pool).await;
    a_sifts_floor_request_raises_all_it_does(&pool).await;
    a_sift_without_reads_records_the_floor_it_raised(&pool).await;
    a_refused_sift_keeps_the_floor_it_raised(&pool).await;
    a_sift_that_waits_for_the_operator_keeps_the_floor_it_raised(&pool).await;
    a_raising_sift_fetches_its_next_page_at_the_raised_class(&pool).await;
}
