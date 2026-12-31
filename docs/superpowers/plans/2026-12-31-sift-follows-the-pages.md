# A sift goes through the pages of its search: implementation plan

**Goal:** one `sift` call goes on to the next pages of its search, within a page limit and half of the time left.

**Spec:** [`2026-12-31-sift-follows-the-pages-design.md`](../specs/2026-12-31-sift-follows-the-pages-design.md)

**Architecture:** `sift/next_page.rs` (pure) decides whether to go on and finds the pages a sift fetched. `sift/run.rs`
keeps the start and the end of a sift; a new `sift/run/pages.rs` goes through the pages. The page fetched is a
plan of its own whose decision begins with `SIFT_READS_DECISION`, so every reader that leaves out a sift's reads
(repeat guard, turn record, `list_index`) leaves it out too.

**Constraints:** files under 500 lines; every plan through `execute::review_and_dispatch`; clippy clean; the
prompt and the binary are deployed together.

## Tasks

1. **The knob.** `SiftConfig.max_pages`, `DEFAULT_MAX_PAGES = 5`, `MAX_PAGES = 20`, `sift_config(max_reads, batch,
   pages, methods, advertised)`, `main.rs`, the env template, operator-env, manual. Tests: default, bad values name the key.
2. **The rule** (`sift/next_page.rs`, pure). `Next::{Call, FetchedBy}`; `may_follow`; `PagesStop`; `page_fits`;
   `sift_page(plans, call, held)`. Tests: each reason, the time rule with and without a deadline, the method list.
3. **The run.** `run/pages.rs`; `Sorting::sort` adds to a `Sorted` it is given; `resolve_over` walks fetched pages for `from`.
   Tests (`the_sift_loop`): pages followed into one scrapbook; a page that kept nothing ends it; the page limit;
   the time share; a failed and a blocked page keep the rows; stopping part way and going on with `from`; a new
   criterion starts at page 1 and fetches nothing twice; a page held by a planner step is named; a method not on the list is offered only.
4. **The summary and the audit rows.** `pages`, `pages_stopped`, `more_pages`; `sift.finished` has them with a list of
   per-page items, kept rows and time.
5. **The table's note and the turn record.** `chain::pages_left`, `Counts.more_pages`, `TurnScrapbook.more_pages`.
6. **The prompt**, its drift test, manual, mail doc, threat model, original sift spec.
7. **Verify:** mutants, full sweep, cold clippy, `pg-lib` gate; then the mail campaign; handover, roadmap, PR.

## Review focus

- A cursor that never ends (a page whose `next_cursor` is its own): the page limit ends it; the walk over fetched pages must end too.
- An empty page with a further cursor: it kept nothing, so the sift stops.
- The stash of a fetched page is gone when a later sift goes on `from` it: refused in words, never a wrong item.
- The operator's cancel between two pages: ends the task, rows written.
- The planner's cost counted once per turn, not once per page.
