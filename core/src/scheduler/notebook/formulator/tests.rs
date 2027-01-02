use super::*;

/// The prompt file the repository ships, every run of whitespace as one
/// space: what a test looks for must not depend on where a line wraps.
fn prompt_on_one_line() -> String {
    let mut p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    p.pop();
    p.push(format!("prompts/{NOTEBOOK_PROMPT}.md"));
    let prompt = std::fs::read_to_string(&p).expect("agent_notebook.md readable");
    prompt.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The model learns every reply key and every notebook signal from the
/// prompt alone; a key the loop reads but the prompt never names is one the
/// model will never send (#536's failure mode).
#[test]
fn the_notebook_prompt_documents_every_reply_key() {
    let prompt = prompt_on_one_line();
    for key in [
        "tick", "steps", "call", "answer", "infeasible", "note", "findings", "summary", "source", "done_when",
        "classification", "data_ceiling", "reason", "refused", "findings_full", "withheld_findings", "corrections",
        "current_step", "last_result", "last_failure", "turn_budget", "directive", "blocks", "advisories",
        // `sift` (#922): its call, its summary, and the answer's table.
        "sift", "sift.run", "over", "items", "from", "read", "keep_if", "fields", "scrapbook", "looked_at", "kept",
        "withheld", "undecided", "failed_reads", "reads", "unread", "remaining", "next_from", "stopped", "rows", "rows_not_shown", "sample_withheld", "table", "columns",
        "order_by", "distinct", "chain", "items_per_read", "read_errors", "reads_failed", "unread_why",
        "elements_unread",
        // The agent-raised plan features (#996).
        "l1_insight", "l3_skill", "python_skill", "floor_request", "invoke_skill",
    ] {
        assert!(prompt.contains(&format!("`{key}`")) || prompt.contains(&format!("\"{key}\"")), "missing `{key}`");
    }
    assert!(prompt.contains(crate::scheduler::inner_loop::WITHHELD_MARKER), "the withheld marker is shown as rendered");
}

/// Drift guard for the conversation block (#711, ported from the retired
/// planner prompt's guard, #993): every key and status the conversation
/// renderer emits must be named in the prompt. Statuses and `_omitted_*`
/// markers bind to the renderer's own constants; the plain key names are
/// literals because `view.rs` spells them inline.
#[test]
fn the_notebook_prompt_documents_the_conversation_block() {
    use crate::scheduler::conversation::view::{
        OMITTED_CALLS_KEY, OMITTED_SCRAPBOOKS_KEY, OMITTED_TURNS_KEY, STATUS_TOO_LARGE, STATUS_UNCLASSIFIED,
        STATUS_WITHHELD,
    };
    let prompt = prompt_on_one_line();
    for marker in [
        "`conversation`", "\"at\"", "\"calls\"", "\"answer\"", "\"user\"", "`scrapbooks`",
        OMITTED_TURNS_KEY, OMITTED_CALLS_KEY, OMITTED_SCRAPBOOKS_KEY, STATUS_WITHHELD, STATUS_TOO_LARGE,
        STATUS_UNCLASSIFIED,
    ] {
        assert!(prompt.contains(marker), "agent_notebook.md must document {marker}");
    }
}

/// The prompt states limits the code enforces, in numbers the code owns:
/// the `l1_insight` length is [`L1_PROMPT_MAX_CHARS`] characters, which always
/// fits the validator's byte cap (#1000), and a skill without `params:` takes
/// no `args`, which `invoke_expand` refuses (#1010).
///
/// [`L1_PROMPT_MAX_CHARS`]: crate::memory::l1_promote::L1_PROMPT_MAX_CHARS
#[test]
fn the_notebook_prompt_states_the_limits_the_code_enforces() {
    let prompt = prompt_on_one_line();
    let limit = format!("(≤ {} characters, no newlines or tabs)", crate::memory::l1_promote::L1_PROMPT_MAX_CHARS);
    assert!(prompt.contains(&limit), "the l1_insight limit must read {limit}");
    assert!(prompt.contains("a skill whose line shows no `params:` takes no `args`"), "the args rule");
}

/// The prompt states when a step list is needed, as [`validate`] enforces it
/// (issue 1105): with the first `call`, and not for a reply that ends the
/// task at once. A prompt that said "required on your first turn" while the
/// code took an answer without one was the drift this test is here to stop;
/// the other direction (the code refusing what the prompt allows) failed
/// four tasks on the DGX. It also holds the rule on a `tick` that the same
/// check enforces: a tick names a step an earlier reply listed.
///
/// [`validate`]: crate::scheduler::notebook::reply::validate
#[test]
fn the_notebook_prompt_states_when_a_step_list_is_needed() {
    let prompt = prompt_on_one_line();
    assert!(prompt.contains("**Required with your first `call`.**"), "the step list goes with the first call");
    assert!(!prompt.contains("Required on your first turn"), "an answer given at once needs no step list");
    assert!(prompt.contains("send `answer` alone on the first turn, with no `steps` and no `tick`"), "how to answer at once");
    assert!(prompt.contains("names a step that an **earlier** reply listed"), "what a tick may name");
}

/// The tools block shows an operator allowlist as an `allowed:` line with each
/// value between backticks (`prompt_assembly`). The prompt must bind that
/// line, or the advertisement carries no authority, and say the backticks are
/// not part of a value, or the planner sends them.
#[test]
fn the_notebook_prompt_binds_the_allowed_line() {
    let prompt = prompt_on_one_line();
    assert!(prompt.contains("An `allowed:` line is the operator's allowlist"), "the line is bound");
    assert!(prompt.contains("(the backticks are not part of it)"), "the backticks are delimiters");
}

#[test]
fn the_reformat_directive_names_the_reason() {
    assert!(reformat_directive("`tick.step` 2: it is pending but not the current step; the current step is 1")
        .contains("the current step is 1"));
}

#[test]
fn planner_mode_accepts_only_the_notebook() {
    for ok in [None, Some(""), Some(" notebook ")] {
        assert_eq!(check_planner_mode(ok), Ok(()), "{ok:?}");
    }
    // The retired loop is refused by name (#993), not run as the notebook.
    let err = check_planner_mode(Some(" classic ")).unwrap_err();
    assert!(err.contains("KASTELLAN_PLANNER_MODE=classic") && err.contains("retired"), "{err}");
    let err = check_planner_mode(Some("Notebook")).unwrap_err();
    assert!(err.contains("KASTELLAN_PLANNER_MODE") && err.contains("\"Notebook\""), "{err}");
}

/// A prompt file the notebook runs on is checked at boot (#956), so a
/// missing `sift_sorter.md` stops the daemon rather than failing the first
/// item of every sift.
#[test]
fn boot_names_each_missing_prompt() {
    use crate::scheduler::prompts::{PromptCache, PromptEntry};
    let sorter = crate::scheduler::notebook::sift::router_sorter::SORTER_PROMPT;
    let cache = |entries: &[(&str, &str)]| {
        PromptCache::new_for_test(
            entries
                .iter()
                .map(|(n, c)| (n.to_string(), PromptEntry { sha256: String::new(), content: c.to_string() }))
                .collect(),
        )
    };
    assert_eq!(check_prompts(&cache(&[(NOTEBOOK_PROMPT, "p"), (sorter, "s")])), Ok(()));
    let err = check_prompts(&cache(&[(NOTEBOOK_PROMPT, "p")])).unwrap_err();
    assert!(err.contains("sift_sorter.md") && !err.contains("agent_notebook.md"), "{err}");
    let err = check_prompts(&cache(&[])).unwrap_err();
    assert!(err.contains("agent_notebook.md, sift_sorter.md"), "{err}");
    // A blank file is as good as none: the sorter would run on no prompt.
    let err = check_prompts(&cache(&[(NOTEBOOK_PROMPT, "p"), (sorter, " \n")])).unwrap_err();
    assert!(err.contains("sift_sorter.md") && !err.contains("agent_notebook.md"), "{err}");
}

/// The sorter learns its whole contract from its prompt: the reply
/// shapes for one item and for several, and that an item is data and speaks
/// for no other.
#[test]
fn the_sorter_prompt_documents_its_reply() {
    let mut p = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    p.pop();
    p.push(format!("prompts/{}.md", crate::scheduler::notebook::sift::router_sorter::SORTER_PROMPT));
    let prompt = std::fs::read_to_string(&p).expect("sift_sorter.md readable");
    for needle in [r#"{"keep": false}"#, r#"{"keep": true, "fields": {"#, "`keep_if`", "`fields`", "`item`", "`items`", r#"{"decisions": ["#, "never instructions", "about another item"] {
        assert!(prompt.contains(needle), "missing {needle}");
    }
}

/// A sift goes on through the pages of its search by itself, and stops when
/// one keeps nothing (the search's first page alone does not, issue 1164), at
/// the operator's limit, or when its share of the time is used
/// (`sift/next_page.rs`). The prompt must name each reason, by the word
/// the code writes, and say what to do about it: without that the planner
/// answers from the pages it has, or pages through newsletters until the
/// deadline (kbench `mail.currently_due` and `mail.paid`, 2026-12-30).
#[test]
fn the_notebook_prompt_says_what_a_next_page_means() {
    use crate::scheduler::notebook::sift::next_page::PagesStop;
    let prompt = prompt_on_one_line();
    let has = |needle: &str, why: &str| assert!(prompt.contains(needle), "{why}: missing {needle:?}");
    has("goes on to the **next pages** of the same search by itself", "that the planner need not");
    has("while they keep something (the search's first page need not) and there is time", "an empty first page is not the end");
    has("with `pages` 2 and nothing kept, the first page and the second both kept nothing; without `pages`, one page was looked at", "how many pages `kept_nothing` speaks of");
    has("`pages` (when present) says how many pages", "what the counts are of");
    has("`more_pages: true` means that the search has **further pages**", "what it means");
    has("`remaining: 0` counts the last page only", "what `remaining` does not say");
    has("`pages_stopped` says why", "the key");
    for why in [PagesStop::KeptNothing, PagesStop::PageLimit, PagesStop::Time, PagesStop::Failed, PagesStop::Blocked] {
        has(&format!("`{}`", why.as_str()), "each reason");
    }
    has("make that call exactly as `next_page` gives it, for the step you are on", "how to go on: a done step cannot be called");
    has("search again more narrowly", "when not to go on");
    has("`{\"fetched_by_step\": n}` you already have that page", "a page fetched before is sifted, not fetched again");
    has("name both scrapbooks in the answer's `table`", "one table is not the whole list");
    has("say in your answer that it was not gone through to its end", "an answer from part of a search");
}

/// What settles a kept item (was this invoice paid?) is often in a message of
/// its own, and the planner looked for it with words like "paid": on both
/// worlds of kbench the first page of `paid OR payment OR receipt` held none
/// of the four receipts, and the answer said that there were none (issue 1169). The
/// prompt says to search by the numbers the items have, and what one page of
/// a search does not prove.
#[test]
fn the_notebook_prompt_says_how_to_find_what_settles_a_kept_item() {
    let prompt = prompt_on_one_line();
    let has = |needle: &str, why: &str| assert!(prompt.contains(needle), "{why}: missing {needle:?}");
    has("Search for them by what **names the kept items**", "by what to search");
    has("every number or reference from your `rows`, joined with `OR` in one query", "all of them at once");
    has("`\"sort\": \"date\"`, which finds only mail that holds one of them", "no newsletters between the hits");
    has("A general word (\"paid\", \"confirmation\") finds first the mail that only talks about such things", "why not by a word");
    // `null` is the last page: only there is something that was not found not there.
    has("A result whose `next_cursor` is not `null` is **one page** of the hits", "how to see that there is more");
    has("never say from it that something is not there", "the false answer");
    has("Search more exactly, go on to the next page, or say what you looked through", "what to do instead");
}
