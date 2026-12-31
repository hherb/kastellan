//! An answer's `table` (#922, S5, K10, K11): the scrapbook rows it names,
//! rendered by code after the body, with the counts.

use kastellan_db::scrapbook::{self, Row, RowKind};
use sqlx::PgPool;

use super::params::ScrapRef;
use super::table::{default_order, empty_columns, items, orders_anything, render_table, Counts, SOURCE_COLUMN};
use super::{chain, may_read};
use coverage::{coverage, pages_left, stop_lines, Link};
pub(crate) use left_out::{forced_table, found_table, table_left_out};
use crate::cassandra::types::DataClass;
use crate::scheduler::inner_loop::{notebook_block_audit_payload, PlanRecord, TaskContext};
use crate::scheduler::notebook::reply::TableSpec;

/// The most scrapbooks one table names: as many as a turn records. Each
/// brings its whole chain, which this does not cap.
pub(crate) const TABLE_REFS_MAX: usize = crate::scheduler::conversation::record::SCRAPBOOKS_PER_TURN;

/// `body`, then the table `t` names, and the highest class of its rows. A
/// ref names its whole chain ([`table_refs`]). A ref that is malformed,
/// unreadable here (K11), unreadable from the database, or empty and not
/// this run's (no summary to count) is not shown: a line says so instead,
/// and the rest still render. `strip_own`:
/// `t` was attached by code to a forced answer ([`forced_table`]), so a
/// table in `body` is the model's copy of those rows ([`without_own_tables`]).
pub(crate) async fn with_table(pool: &PgPool, ctx: &TaskContext, body: &str, t: &TableSpec, strip_own: bool) -> (String, DataClass) {
    let mut rows: Vec<Row> = Vec::new();
    let mut counts = Counts::default();
    let mut fields: Vec<String> = Vec::new();
    // A ref with no rows (a forced table's unfinished sift, #1015) adds
    // columns only if no ref with rows names any: they would stay empty.
    let mut empty_fields: Vec<String> = Vec::new();
    let mut included = false;
    let (named, mut refused) = table_refs(&ctx.plans, &ctx.conversation, t.scrapbook.refs());
    let mut links = Vec::new();
    for raw in &named {
        let r = match ScrapRef::parse(raw) {
            Ok(r) if may_read(ctx, r) => r,
            Ok(_) => {
                refused.push(format!("(table {raw} could not be included: it is not from this conversation)"));
                continue;
            }
            Err(e) => {
                refused.push(format!("(table {raw} could not be included: {e})"));
                continue;
            }
        };
        match scrapbook::rows(pool, r.task_id, r.sift).await {
            // An empty ref counts only from a summary or an earlier turn's record of its counts (#956).
            Ok(got) if got.is_empty() && own_summary(ctx, &r).is_none() && chain::recorded(&ctx.conversation, &r.to_string()).map_or(true, |e| e["looked_at"].is_null()) => {
                refused.push(format!("(table {raw} could not be included: it has no rows)"));
            }
            Ok(got) => {
                included = true;
                let summary = own_summary(ctx, &r);
                add_counts(&mut counts, summary.as_ref());
                // An earlier turn's sift has no summary here: its record does.
                let facts = summary.as_ref().or_else(|| chain::recorded(&ctx.conversation, &r.to_string()));
                links.push(Link::of(r.to_string(), facts, chain::span_of(&ctx.plans, &r.to_string()), chain::pages_left(&ctx.plans, &r.to_string()), got.len()));
                // Every included sift's fields, in order: separate sifts of a
                // forced table (#1012) may each have asked for others.
                let into = if got.is_empty() { &mut empty_fields } else { &mut fields };
                let asked = summary.as_ref().and_then(summary_fields).or_else(|| recorded_fields(&ctx.conversation, &r.to_string()));
                for f in asked.or_else(|| first_row_fields(&got)).unwrap_or_default() {
                    if !into.contains(&f) {
                        into.push(f);
                    }
                }
                rows.extend(got);
            }
            Err(e) => {
                tracing::warn!(task_id = ctx.task_id, scrapbook = %r, error = %e, "answer table: rows not read");
                refused.push(format!("(table {raw} could not be included: it could not be read)"));
            }
        }
    }
    (counts.looked_at, counts.remaining) = coverage(&links);
    counts.more_pages = pages_left(&links);
    counts.kept = items(rows.iter().filter(|r| r.kind == RowKind::Kept));
    counts.withheld = items(rows.iter().filter(|r| r.kind == RowKind::Withheld));
    refused.extend(stop_lines(&links));
    if fields.is_empty() {
        fields = empty_fields;
    }
    let class = rows.iter().map(row_class).fold(ctx.classification_floor, DataClass::max);
    let columns = t.columns.clone().filter(|c| !c.is_empty()).unwrap_or_else(|| {
        let mut c = fields;
        c.push(SOURCE_COLUMN.into());
        c
    });
    // The prompt says never to copy the rows into `body`; a model that did
    // showed two tables, its own partial one first (DGX task 351). Only on
    // the forced answer: a table the model named may sit beside a body table
    // that is not a copy (totals), and only when the code's table has rows
    // to take its place (review findings).
    let own = (strip_own && !rows.is_empty()).then(|| without_own_tables(body)).flatten();
    if own.is_some() {
        tracing::info!(task_id = ctx.task_id, "answer table: the body's own markdown table taken out");
        refused.push(OWN_TABLE_NOTE.into());
    }
    let mut out = own.unwrap_or_else(|| body.to_string());
    if included {
        out.push_str("\n\n");
        // The model names an order only sometimes (#960), and sometimes one
        // that names no field (#965): the default order (newest first, when
        // dated) — said under the table, as a `limit` then cuts other rows.
        let asked = t.order_by.clone().filter(|o| orders_anything(o, &rows));
        if t.order_by.is_some() && asked.is_none() && !rows.is_empty() {
            tracing::info!(task_id = ctx.task_id, "answer table: order_by names no column; default order used");
            refused.push("(the order named matches no column: the table is in its default order)".into());
        }
        for c in empty_columns(&columns, &rows) {
            refused.push(format!("(the column `{c}` is empty: no kept row has a value under that name)"));
        }
        let order = asked.or_else(|| default_order(&columns, &rows));
        let (table, blocks) = render_table(&rows, &columns, order.as_ref(), t.limit, &counts);
        out.push_str(&table);
        // As for any screened model text: the withheld cell is otherwise
        // invisible. An answer has no notebook step: `step` 0.
        for block in blocks {
            let payload = notebook_block_audit_payload(ctx.task_id, 0, "answer_table_cell", &block);
            if let Err(e) = kastellan_db::audit::insert(pool, "policy", "injection.blocked", payload).await {
                tracing::error!(task_id = ctx.task_id, error = %e, "answer table injection.blocked audit insert failed");
            }
        }
    }
    for line in refused {
        out.push_str("\n\n");
        out.push_str(&line);
    }
    (out, class)
}

/// The line under a table when the body's own table was taken out.
pub(crate) const OWN_TABLE_NOTE: &str = "(a table written in the answer is left out: its rows are in the table above)";

/// `body` without the markdown tables the model wrote into it, or `None`
/// when it has none. A table is a run of lines starting with `|` whose
/// second line is a delimiter row (`|---|:--:|`). A table inside a fenced
/// code block stays, and the blank lines right after a cut table go when a
/// blank line (or the start of the body) is right before it (#970). Only
/// called when code renders the scrapbook's table, which is the faithful
/// one. Pure.
pub(crate) fn without_own_tables(body: &str) -> Option<String> {
    let lines: Vec<&str> = body.lines().collect();
    let piped = |l: &str| l.trim_start().starts_with('|');
    let delimiter = |l: &str| {
        let t = l.trim();
        t.contains('-') && t.chars().all(|c| matches!(c, '|' | '-' | ':' | ' '))
    };
    // shortcut: any ``` or ~~~ line opens or closes a fence, whatever its
    // length or character, and an unclosed one keeps every table after it;
    // track the opener if a model nests fences. A backtick line with a
    // backtick after the opener is an inline span, not a fence (CommonMark).
    let fence = |l: &str| {
        let t = l.trim_start();
        t.starts_with("~~~") || t.strip_prefix("```").is_some_and(|r| !r.trim_start_matches('`').contains('`'))
    };
    let (mut kept, mut cut, mut fenced, mut i) = (Vec::<&str>::with_capacity(lines.len()), false, false, 0);
    while i < lines.len() {
        if fence(lines[i]) {
            fenced = !fenced;
        } else if !fenced && piped(lines[i]) && lines.get(i + 1).is_some_and(|l| piped(l) && delimiter(l)) {
            cut = true;
            while i < lines.len() && piped(lines[i]) {
                i += 1;
            }
            // A blank line before the table (or the start of the body)
            // already separates what follows.
            while kept.last().map_or(true, |l| l.trim().is_empty()) && lines.get(i).is_some_and(|l| l.trim().is_empty()) {
                i += 1;
            }
            continue;
        }
        kept.push(lines[i]);
        i += 1;
    }
    cut.then(|| kept.join("\n").trim_end().to_string())
}

/// The scrapbooks a table named `named` joins, each once, and a line for
/// each named past [`TABLE_REFS_MAX`]. The cap is on the refs named, before
/// each is expanded into its chain ([`chain::expand`], oldest first): the
/// last sift of a chain of nine shows every link, not the first eight
/// without the one named (review finding). A ref is written canonically
/// (`sb:9:04` is `sb:9:4`), so its chain is found; a malformed one is kept
/// as written for its refusal. Pure.
fn table_refs(plans: &[PlanRecord], conversation: &[serde_json::Value], named: &[String]) -> (Vec<String>, Vec<String>) {
    let canonical = |raw: &String| ScrapRef::parse(raw).map_or_else(|_| raw.clone(), |r| r.to_string());
    let mut distinct: Vec<String> = Vec::new();
    for r in named.iter().map(canonical) {
        if !distinct.contains(&r) {
            distinct.push(r);
        }
    }
    let past = distinct.split_off(distinct.len().min(TABLE_REFS_MAX));
    let refused = past.iter().map(|r| format!("(table {r} could not be included: a table names at most {TABLE_REFS_MAX})")).collect();
    let mut refs: Vec<String> = Vec::new();
    for r in distinct.iter().flat_map(|r| chain::expand(plans, conversation, r)) {
        if !refs.contains(&r) {
            refs.push(r);
        }
    }
    (refs, refused)
}

/// The summary this task's own sift recorded for `r`, if it ran in this run.
fn own_summary(ctx: &TaskContext, r: &ScrapRef) -> Option<serde_json::Value> {
    chain::summary_of(&ctx.plans, &r.to_string()).cloned()
}

fn summary_fields(v: &serde_json::Value) -> Option<Vec<String>> {
    serde_json::from_value(v["fields"].clone()).ok()
}

/// An earlier turn's sift's `fields`, in the order it asked for them, from
/// the turn record the conversation shows (#956). `None` when no shown turn
/// lists `name` with fields: a turn withheld or cut, or its sift's summary
/// withheld. Pure.
fn recorded_fields(conversation: &[serde_json::Value], name: &str) -> Option<Vec<String>> {
    let entry = chain::recorded(conversation, name)?;
    serde_json::from_value::<Vec<String>>(entry["fields"].clone()).ok().filter(|f| !f.is_empty())
}

/// No record names the sift's fields: the first kept row's keys, in the
/// alphabetical order `serde_json` reads them back in, not the sift's.
fn first_row_fields(rows: &[Row]) -> Option<Vec<String>> {
    let first = rows.iter().find(|r| r.kind == RowKind::Kept)?;
    Some(first.fields.as_object()?.keys().cloned().collect())
}

/// The note's `undecided` and `failed_reads`, from the sift's summary when
/// it is at hand (else 0). `kept` and `withheld` are the table's items
/// ([`items`], issue 1026); `looked_at` and `remaining` are counted once per
/// list ([`coverage`]).
fn add_counts(c: &mut Counts, summary: Option<&serde_json::Value>) {
    let n = |k: &str| summary.and_then(|s| s[k].as_u64()).map(|v| v as usize);
    c.undecided += n("undecided").unwrap_or(0);
    c.failed_reads += n("failed_reads").unwrap_or(0);
}

/// A row's class; one that does not parse counts as the highest (fail
/// closed: the ceiling must never be too low).
pub(crate) fn row_class(r: &Row) -> DataClass {
    serde_json::from_value(serde_json::Value::String(r.classification.clone())).unwrap_or_else(|_| {
        tracing::warn!(task_id = r.task_id, sift = r.sift, row = r.row, "scrapbook row class does not parse; counted as Secret");
        DataClass::Secret
    })
}

mod coverage;
mod left_out;

#[cfg(test)]
mod tests;
