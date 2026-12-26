//! The writer against a scripted table and a temporary directory: the
//! orders of issue 1120 (a second start) and issue 1096 (a row that commits
//! after a higher id), with no Postgres.
//!
//! "A start" here is what `spawn_mirror` does: read the end of the files
//! (`on_disk::read`) and make a `MirrorState` from it.

use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Mutex;

use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;

use super::super::on_disk::{self, TAIL_BYTES};
use super::*;

/// The table as the mirror sees it: only what has "committed" is in `rows`.
#[derive(Default)]
struct Table {
    rows: Mutex<Vec<AuditRow>>,
    /// Every fetch fails while this is set.
    down: AtomicBool,
    /// Answer `by_ids` with every row of the table, asked for or not.
    sloppy: AtomicBool,
    /// Set to `true` in every `since` call: a stop of the daemon arriving
    /// while a drain is under way. The sender is kept, not dropped after
    /// use: a dropped sender is a stop of its own kind (its own test), and
    /// this one must be seen by its value.
    stop_in_since: Mutex<Option<watch::Sender<bool>>>,
    since_calls: AtomicUsize,
    asked_by_ids: Mutex<Vec<Vec<i64>>>,
}

impl Table {
    fn holding(rows: impl IntoIterator<Item = AuditRow>) -> Table {
        let table = Table::default();
        table.commit(rows);
        table
    }

    /// Rows become visible, as when their transaction commits.
    fn commit(&self, rows: impl IntoIterator<Item = AuditRow>) {
        let mut held = self.rows.lock().unwrap();
        held.extend(rows);
        held.sort_by_key(|row| row.id);
    }

    /// Rows vanish, as when a backup is restored over the table.
    fn lose(&self, ids: std::ops::RangeInclusive<i64>) {
        self.rows.lock().unwrap().retain(|row| !ids.contains(&row.id));
    }
}

impl Rows for Table {
    async fn since(&self, id: i64, limit: i64) -> Result<Vec<AuditRow>, String> {
        self.since_calls.fetch_add(1, Ordering::SeqCst);
        if self.down.load(Ordering::SeqCst) {
            return Err("the table is down".into());
        }
        if let Some(stop) = self.stop_in_since.lock().unwrap().as_ref() {
            stop.send(true).unwrap();
        }
        let held = self.rows.lock().unwrap();
        Ok(held.iter().filter(|row| row.id > id).take(limit as usize).cloned().collect())
    }

    async fn by_ids(&self, ids: &[i64]) -> Result<Vec<AuditRow>, String> {
        self.asked_by_ids.lock().unwrap().push(ids.to_vec());
        if self.down.load(Ordering::SeqCst) {
            return Err("the table is down".into());
        }
        let sloppy = self.sloppy.load(Ordering::SeqCst);
        let held = self.rows.lock().unwrap();
        Ok(held.iter().filter(|row| sloppy || ids.contains(&row.id)).cloned().collect())
    }
}

/// A row of the given day; its time of day is its id in seconds, so two rows
/// with one id on different days (or made by `other`) are different rows.
fn row(id: i64, day: &str) -> AuditRow {
    let midnight = OffsetDateTime::parse(&format!("{day}T00:00:00Z"), &Rfc3339).unwrap();
    AuditRow {
        id,
        ts: midnight + time::Duration::seconds(id),
        actor: "core".into(),
        action: "a".into(),
        payload: serde_json::json!({"n": id}),
    }
}

fn rows(ids: std::ops::RangeInclusive<i64>, day: &str) -> Vec<AuditRow> {
    ids.map(|id| row(id, day)).collect()
}

const DAY: &str = "2026-12-26";

/// A watch nobody has flipped: the daemon is not stopping.
fn running() -> (watch::Sender<bool>, watch::Receiver<bool>) {
    watch::channel(false)
}

/// What a start does before its first fetch.
fn start(dir: &Path) -> MirrorState {
    MirrorState::new(on_disk::read(dir, TAIL_BYTES).unwrap())
}

/// One wake-up of a running mirror.
async fn wake(table: &Table, dir: &Path, state: &mut MirrorState) {
    let (_keep, cancel) = running();
    catch_up(table, dir, state, &cancel).await.expect("catch_up");
}

/// The ids in one day's file, in the order of its lines. Every line must be
/// a whole JSON object: a line a reader could not parse fails the test.
fn ids_in(dir: &Path, day: &str) -> Vec<i64> {
    let path = dir.join(format!("audit-{day}.jsonl"));
    let Ok(body) = std::fs::read_to_string(&path) else { return Vec::new() };
    assert!(body.is_empty() || body.ends_with('\n'), "{path:?} does not end with a line break");
    body.lines()
        .map(|line| {
            let value: serde_json::Value = serde_json::from_str(line)
                .unwrap_or_else(|e| panic!("{path:?} holds a line no reader can parse ({e}): {line:?}"));
            value["id"].as_i64().expect("an id")
        })
        .collect()
}

#[tokio::test]
async fn a_first_start_writes_every_row_to_the_file_of_its_day() {
    let dir = tempfile::tempdir().unwrap();
    let table = Table::holding(rows(1..=3, "2026-12-25"));
    table.commit(rows(4..=5, DAY));

    wake(&table, dir.path(), &mut start(dir.path())).await;

    assert_eq!(ids_in(dir.path(), "2026-12-25"), vec![1, 2, 3]);
    assert_eq!(ids_in(dir.path(), DAY), vec![4, 5]);
}

/// Issue 1120: every start wrote the whole table again.
#[tokio::test]
async fn a_second_start_writes_no_row_twice() {
    let dir = tempfile::tempdir().unwrap();
    let table = Table::holding(rows(1..=5, DAY));
    wake(&table, dir.path(), &mut start(dir.path())).await;

    // The daemon stops and starts again; nothing was written meanwhile.
    wake(&table, dir.path(), &mut start(dir.path())).await;

    assert_eq!(ids_in(dir.path(), DAY), vec![1, 2, 3, 4, 5]);
}

#[tokio::test]
async fn a_start_writes_only_the_rows_that_came_since_the_last_run() {
    let dir = tempfile::tempdir().unwrap();
    let table = Table::holding(rows(1..=5, DAY));
    wake(&table, dir.path(), &mut start(dir.path())).await;

    table.commit(rows(6..=7, DAY)); // while no daemon ran
    let mut state = start(dir.path());
    wake(&table, dir.path(), &mut state).await;
    table.commit(rows(8..=8, DAY)); // and one while it runs
    wake(&table, dir.path(), &mut state).await;

    assert_eq!(ids_in(dir.path(), DAY), vec![1, 2, 3, 4, 5, 6, 7, 8]);
}

/// Issue 1096: id 7 is inserted first and commits last.
#[tokio::test]
async fn a_row_that_turns_up_after_a_higher_id_is_written() {
    let dir = tempfile::tempdir().unwrap();
    let table = Table::holding([row(6, DAY), row(8, DAY)]);
    let mut state = start(dir.path());
    wake(&table, dir.path(), &mut state).await;
    assert_eq!(ids_in(dir.path(), DAY), vec![6, 8]);

    table.commit([row(7, DAY)]);
    wake(&table, dir.path(), &mut state).await;
    assert_eq!(ids_in(dir.path(), DAY), vec![6, 8, 7], "the late row, after the others");

    wake(&table, dir.path(), &mut state).await;
    assert_eq!(ids_in(dir.path(), DAY), vec![6, 8, 7], "and once only");
}

/// The same order, with the daemon stopped between the two commits: what
/// the running mirror knew is gone, and the files have to say it.
#[tokio::test]
async fn a_row_still_out_at_a_stop_is_written_by_the_next_start() {
    let dir = tempfile::tempdir().unwrap();
    let table = Table::holding([row(5, DAY), row(6, DAY), row(8, DAY)]);
    wake(&table, dir.path(), &mut start(dir.path())).await;

    table.commit([row(7, DAY)]);
    wake(&table, dir.path(), &mut start(dir.path())).await;

    assert_eq!(ids_in(dir.path(), DAY), vec![5, 6, 8, 7]);
}

/// A state directory can outlive its database. The new table's ids begin
/// again below the files', and it must still be mirrored, from its first
/// row: a mirror that waited for an id above the old files' would write
/// nothing for months.
#[tokio::test]
async fn files_of_another_database_do_not_hold_the_mirror_back() {
    let dir = tempfile::tempdir().unwrap();
    let old = Table::holding(rows(900..=905, "2026-11-30"));
    wake(&old, dir.path(), &mut start(dir.path())).await;

    let new = Table::holding(rows(1..=3, DAY));
    wake(&new, dir.path(), &mut start(dir.path())).await;

    assert_eq!(ids_in(dir.path(), DAY), vec![1, 2, 3]);
    assert_eq!(ids_in(dir.path(), "2026-11-30"), vec![900, 901, 902, 903, 904, 905]);
}

/// The same numbers on both sides, and still another database: an id alone
/// does not confirm a line.
#[tokio::test]
async fn another_database_with_the_same_ids_is_mirrored_from_its_first_row() {
    let dir = tempfile::tempdir().unwrap();
    let old = Table::holding(rows(1..=3, "2026-11-30"));
    wake(&old, dir.path(), &mut start(dir.path())).await;

    let new = Table::holding(rows(1..=3, DAY));
    wake(&new, dir.path(), &mut start(dir.path())).await;

    assert_eq!(ids_in(dir.path(), DAY), vec![1, 2, 3]);
}

/// A backup restored over the table: its newest rows are gone and their
/// numbers are handed out again. The mirror goes on from the last row both
/// sides hold; it neither waits for the lost ids nor writes the table again.
#[tokio::test]
async fn rows_the_table_lost_are_not_waited_for() {
    let dir = tempfile::tempdir().unwrap();
    let table = Table::holding(rows(1..=5, "2026-12-25"));
    wake(&table, dir.path(), &mut start(dir.path())).await;

    table.lose(4..=5);
    table.commit(rows(4..=4, DAY)); // id 4 again, another row
    let mut state = start(dir.path());
    wake(&table, dir.path(), &mut state).await;
    table.commit(rows(5..=5, DAY));
    wake(&table, dir.path(), &mut state).await;

    assert_eq!(ids_in(dir.path(), "2026-12-25"), vec![1, 2, 3, 4, 5], "the old rows, once");
    assert_eq!(ids_in(dir.path(), DAY), vec![4, 5], "the rows that took their numbers");
}

#[tokio::test]
async fn a_long_backlog_is_drained_batch_by_batch() {
    let dir = tempfile::tempdir().unwrap();
    let last = CATCHUP_BATCH * 3 + 5;
    let table = Table::holding(rows(1..=last, DAY));

    wake(&table, dir.path(), &mut start(dir.path())).await;

    assert_eq!(ids_in(dir.path(), DAY), (1..=last).collect::<Vec<_>>());
    assert_eq!(table.since_calls.load(Ordering::SeqCst), 4, "three full batches and the rest");
}

/// Issue 1120: the first drain did not look at the stop signal, so a daemon
/// with a long backlog could not be stopped until it was through.
#[tokio::test]
async fn a_stop_during_a_long_drain_ends_it_after_the_batch_in_hand() {
    let dir = tempfile::tempdir().unwrap();
    let table = Table::holding(rows(1..=CATCHUP_BATCH * 3, DAY));
    let (stop, cancel) = running();
    *table.stop_in_since.lock().unwrap() = Some(stop);

    let mut state = start(dir.path());
    catch_up(&table, dir.path(), &mut state, &cancel).await.expect("a stop is no error");

    assert_eq!(
        ids_in(dir.path(), DAY),
        (1..=CATCHUP_BATCH).collect::<Vec<_>>(),
        "the batch that was fetched is written whole, and no other is fetched"
    );
}

/// A handle that was dropped is a stop too.
#[tokio::test]
async fn a_dropped_handle_ends_a_drain_like_a_stop() {
    let dir = tempfile::tempdir().unwrap();
    let table = Table::holding(rows(1..=CATCHUP_BATCH * 3, DAY));
    let (stop, cancel) = running();
    drop(stop);

    catch_up(&table, dir.path(), &mut start(dir.path()), &cancel).await.expect("no error");

    assert_eq!(table.since_calls.load(Ordering::SeqCst), 0);
}

/// A crash can leave the last line of a file cut off. The next row must not
/// be glued to it: the two would be one line that no reader can parse.
#[tokio::test]
async fn a_row_starts_on_a_fresh_line_after_a_cut_off_one() {
    let dir = tempfile::tempdir().unwrap();
    let table = Table::holding(rows(1..=2, DAY));
    wake(&table, dir.path(), &mut start(dir.path())).await;
    let path = dir.path().join(format!("audit-{DAY}.jsonl"));
    let mut body = std::fs::read_to_string(&path).unwrap();
    body.push_str("{\"action\":\"a\",\"id\":3,\"payl");
    std::fs::write(&path, body).unwrap();

    table.commit(rows(3..=3, DAY));
    wake(&table, dir.path(), &mut start(dir.path())).await;

    let body = std::fs::read_to_string(&path).unwrap();
    let lines: Vec<&str> = body.lines().collect();
    assert_eq!(lines.len(), 4, "{body:?}");
    assert_eq!(lines[2], "{\"action\":\"a\",\"id\":3,\"payl", "the cut-off line is left as it is");
    let last: serde_json::Value = serde_json::from_str(lines[3]).expect("row 3 on a line of its own");
    assert_eq!(last["id"], 3);
}

/// A table that cannot be asked at a start says nothing about the files.
/// Taking that for "nothing confirmed" would write the whole table again.
#[tokio::test]
async fn a_table_that_is_down_at_a_start_does_not_make_the_mirror_begin_again() {
    let dir = tempfile::tempdir().unwrap();
    let table = Table::holding(rows(1..=5, DAY));
    wake(&table, dir.path(), &mut start(dir.path())).await;

    let mut state = start(dir.path());
    let (_keep, cancel) = running();
    table.down.store(true, Ordering::SeqCst);
    let failed = catch_up(&table, dir.path(), &mut state, &cancel).await;
    assert!(matches!(failed, Err(CatchUpError::Fetch(_))), "{failed:?}");
    assert_eq!(ids_in(dir.path(), DAY), vec![1, 2, 3, 4, 5]);

    table.down.store(false, Ordering::SeqCst);
    table.commit(rows(6..=6, DAY));
    wake(&table, dir.path(), &mut state).await;
    assert_eq!(ids_in(dir.path(), DAY), vec![1, 2, 3, 4, 5, 6]);
}

/// The writer's own guard: whatever a fetch returns, a row that is in a
/// file is not written again.
#[tokio::test]
async fn a_row_that_was_not_asked_for_is_not_written() {
    let dir = tempfile::tempdir().unwrap();
    let table = Table::holding([row(6, DAY), row(8, DAY)]);
    let mut state = start(dir.path());
    wake(&table, dir.path(), &mut state).await;

    table.sloppy.store(true, Ordering::SeqCst); // asked for 7, answers 6, 7 and 8
    table.commit([row(7, DAY)]);
    wake(&table, dir.path(), &mut state).await;

    assert_eq!(ids_in(dir.path(), DAY), vec![6, 8, 7]);
}

/// Asking by name costs a query at every wake-up, so it is done only while
/// something is missing; and a start asks once, to hold the files against
/// the table.
#[tokio::test]
async fn the_table_is_asked_by_name_only_when_there_is_something_to_ask() {
    let dir = tempfile::tempdir().unwrap();
    let table = Table::holding(rows(1..=5, DAY));
    let mut state = start(dir.path());
    wake(&table, dir.path(), &mut state).await;
    table.commit(rows(6..=6, DAY));
    wake(&table, dir.path(), &mut state).await;
    assert!(table.asked_by_ids.lock().unwrap().is_empty(), "nothing on disk, nothing missing");

    let mut state = start(dir.path());
    wake(&table, dir.path(), &mut state).await;
    wake(&table, dir.path(), &mut state).await;
    assert_eq!(
        *table.asked_by_ids.lock().unwrap(),
        vec![vec![1, 2, 3, 4, 5, 6]],
        "one question at the start: are these lines this table's?"
    );
}
