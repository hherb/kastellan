//! Step 1 of a sift (see [`super`]): everything that refuses it before
//! anything runs, and the list it goes through.

use kastellan_db::scrapbook::{self, RowKind};
use serde_json::json;
use sqlx::PgPool;

use super::super::next_page::{is_first_page, Next};
use super::super::params::{check_read, parse_params, Over, SiftParams};
use super::pages::{open, open_fetched, ListPage};
use super::super::answer::row_class;
use super::super::{may_read, SIFT_METHOD, SIFT_TOOL};
use super::SiftRun;
use crate::cassandra::types::DataClass;
use crate::scheduler::inner_loop::{StepDispatcher, StepOutcome, TaskContext};
use crate::scheduler::notebook::repeat::{call_key, CallKey};
use crate::scheduler::notebook::reply::CallSpec;

/// The list a sift goes through: the page its `from` falls in, the tool whose
/// output the items are (it selects the screen's profile) and their class.
pub(super) struct OverList {
    pub page: ListPage,
    /// The place of the page's first item in the whole list, which `from`
    /// counts through: the items of the pages before it.
    pub first: usize,
    /// Is it the first page of its search? A list that begins at a later one,
    /// because its call had a `cursor`, has none.
    pub first_page: bool,
    /// The calls of the pages up to and including this one.
    pub seen: Vec<CallKey>,
    pub tool: String,
    pub class: DataClass,
}

/// Step 1: everything that refuses a sift before anything runs.
pub(super) async fn check<'a>(
    r: &SiftRun<'a>,
    ctx: &TaskContext,
    call: &CallSpec,
    cfg: &super::super::config::SiftConfig,
) -> Result<(SiftParams, &'a dyn super::super::sorter::Sorter, OverList), String> {
    if call.method != SIFT_METHOD {
        return Err(format!("`{}` is not a method of `{SIFT_TOOL}`: its one method is `{SIFT_METHOD}`", call.method));
    }
    let sorter = r.nb.sorter().ok_or("this planner has no sorter, so it cannot sift")?;
    let p = parse_params(&call.parameters)?;
    for t in &p.read {
        check_read(t, cfg)?;
    }
    let over = resolve_over(r.pool, r.dispatcher, ctx, &p).await?;
    check_from(p.from, over.first + over.page.items.len(), over.page.next.as_ref())?;
    // Last, so a sift refused for its own parameters costs no write.
    record_turn(r.pool, ctx).await?;
    Ok((p, sorter, over))
}

/// Write this turn to `tasks.plan_count`, and refuse the sift when that
/// fails. The sift's number is the turn, and a resumed run seeds its turn
/// from that column. The loop's own write of it after each reply is best
/// effort (a warning), so a sift could run under a number the column never
/// got; a resumed run then gave a later sift the same number, and the first
/// one's summary named the later one's rows (#956). The write sets the
/// absolute count, so repeating it here changes nothing when it had worked.
/// The planner is told to call again: the next turn's write catches up.
async fn record_turn(pool: &PgPool, ctx: &TaskContext) -> Result<(), String> {
    kastellan_db::tasks::increment_plan_count(pool, ctx.task_id, ctx.plan_count as i32).await.map_err(|e| {
        tracing::warn!(task_id = ctx.task_id, error = %e, "sift: the turn was not recorded, so the sift is refused");
        "the database did not record this turn, so the sift did not run: make the same call again".to_string()
    })
}

/// A `from` at or past the end of the list would take no items and report
/// an empty sift as a success (DGX task 322: a scrapbook of 27 rows sifted
/// `from` the search's `next_from`, 64). Refuse it, naming the length; an
/// empty list from 0 is a real empty sift and runs. `next`: the page after
/// those `len` items, if there is one. The list then does not end there, and
/// `from` may be a `next_from` code gave when that page was still held (its
/// stash went since, or a step of the planner's fetched it again), so the
/// refusal says how to get at the page.
pub(super) fn check_from(from: usize, len: usize, next: Option<&Next>) -> Result<(), String> {
    if from == 0 || from < len {
        return Ok(());
    }
    Err(match next {
        None => format!("`from` {from} is at or past the end of this list ({len} items): `next_from` counts items of the list it came from"),
        Some(Next::FetchedBy(n)) => format!("this list has {len} items, and the page after them is step {n}'s list: sift `over` step {n}, without `from`"),
        Some(Next::Call(_)) => format!(
            "`from` {from} is past the {len} items of this list that are held, and the page after them is not held: \
sift without `from`, or fetch that page for a step of its own and sift `over` that step"
        ),
    })
}

/// The list `p.over` names. A step's list is the raw result of its last
/// successful call that was not itself a sift (so a second sift over the
/// same step, `from` further on, still finds the search) — read back whole
/// from the handoff cache when it was stashed. The pages of the search that
/// earlier sifts fetched after it continue that list, so a `from` past the
/// first page finds its own; without one the list begins at the first page,
/// also for a sift that asks something else. A scrapbook's is
/// its kept rows, each `{fields, source}`, if this task may read it (K11);
/// their class is the highest of theirs.
async fn resolve_over(
    pool: &PgPool,
    dispatcher: &dyn StepDispatcher,
    ctx: &TaskContext,
    p: &SiftParams,
) -> Result<OverList, String> {
    match &p.over {
        Over::Step(n) => {
            let record = super::super::chain::list_index(&ctx.plans, *n)
                .map(|i| &ctx.plans[i])
                .ok_or_else(|| format!("step {n} has no successful result to sift"))?;
            // A step that ran an invoked skill (#996) sifts its skill's last
            // step, its product.
            let last = record.outcomes().len() - 1;
            let (Some(StepOutcome::Ok(result)), Some(step)) = (record.outcomes().get(last), record.plan.steps.get(last)) else {
                unreachable!("the record was found by its last outcome being Ok, and outcomes follow steps")
            };
            // A result too big for the planner was stashed whole (DGX task
            // 337, a 68 KB search): the sift reads it back. The stash was not
            // screened past the dispatch screen's window, so each item is
            // screened on its own before the sorter sees it (K4); rows and read
            // parameters taken from items are screened where they are shown
            // (table cells) or reviewed (the reads plan). The list carries the
            // step's class, as the result itself would (K7).
            let path = p.items.as_deref();
            let mut seen = vec![call_key(step)];
            let mut page = open(dispatcher, ctx, step, result, path, &seen)?.ok_or_else(|| {
                format!(
                    "step {n}'s result was too big to show and is no longer held: list the same call in `steps` \
under a new id, call it, and sift `over` that id"
                )
            })?;
            let mut first = 0;
            while p.from >= first + page.items.len() {
                let Some(call) = page.next.as_ref().and_then(Next::followable).cloned() else { break };
                // Each page once: `seen` ends a cursor that leads back.
                seen.push(call_key(&call));
                let Some(after) = open_fetched(dispatcher, ctx, &call, path, &seen) else {
                    // No sift fetched it: `seen` holds the pages passed, and
                    // this one was not. A first page without a hit is still
                    // the first (`from` 0 is at its end too).
                    seen.pop();
                    break;
                };
                first += page.items.len();
                page = after;
            }
            // By the pages passed, not by `first`: an empty page adds no items.
            let first_page = seen.len() == 1 && is_first_page(step);
            Ok(OverList { page, first, first_page, seen, tool: step.tool.clone(), class: step.classification })
        }
        Over::Scrapbook(r) => {
            if !may_read(ctx, *r) {
                return Err(format!("scrapbook {r} is not from this conversation"));
            }
            let rows = scrapbook::rows(pool, r.task_id, r.sift).await.map_err(|e| {
                tracing::warn!(task_id = ctx.task_id, scrapbook = %r, error = %e, "sift: scrapbook rows not read");
                format!("scrapbook {r} could not be read")
            })?;
            let kept: Vec<&scrapbook::Row> = rows.iter().filter(|row| row.kind == RowKind::Kept).collect();
            let class = kept.iter().map(|row| row_class(row)).fold(ctx.classification_floor, DataClass::max);
            let items = kept.iter().map(|row| json!({"fields": row.fields, "source": row.source})).collect();
            Ok(OverList { page: ListPage { items, next: None, class }, first: 0, first_page: false, seen: Vec::new(), tool: SIFT_TOOL.into(), class })
        }
    }
}
