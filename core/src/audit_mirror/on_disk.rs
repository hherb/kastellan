//! What the JSONL files already hold, read at a start so that the mirror
//! goes on where the last run stopped (issue 1120).
//!
//! Before this, every start wrote the whole `audit_log` table to the files
//! again: nothing looked at what was there. [`read`] looks at the **end** of
//! the newest files only, at most [`TAIL_BYTES`] in all, so a start costs the
//! same whether the files hold a day or a year.
//!
//! "Newest" goes by the date in a file's name, never by when it was last
//! written: a row is filed under the day of its own timestamp, so the files
//! with the latest dates hold the highest ids whatever was written last.
//!
//! The result is a function of the directory's content alone. No Postgres,
//! no clock: the tests below run against a temporary directory.
//!
//! ## A known limit: one row twice, never a row lost
//!
//! A row is filed by the day of its timestamp, which is the time its
//! transaction began. A transaction that begins before midnight and commits
//! after it puts its row at the end of yesterday's file, among ids that are
//! otherwise in today's. If today's file alone uses up the budget,
//! yesterday's is not read, that id looks absent, and the cursor fetches the
//! row once more. It takes a transaction across midnight and a start while
//! that id is still within the bytes read; the result is one line twice.

use std::collections::BTreeSet;
use std::fs::File;
use std::io::{self, Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};

use kastellan_db::audit::AuditRow;
use time::format_description::well_known::Rfc3339;
use time::OffsetDateTime;

use super::cursor::MAX_MISSING;
use crate::audit_tail::parse_audit_filename;

/// How many bytes of the files' end a start reads, over all files.
///
/// An audit line is a few kilobytes at most, so this is thousands of rows:
/// far more than the [`MAX_MISSING`](super::cursor::MAX_MISSING) ids the
/// cursor looks back over.
pub(super) const TAIL_BYTES: u64 = 4 * 1024 * 1024;

/// What the end of the newest files holds: the id and the timestamp of
/// every whole line that was read.
///
/// The timestamp is kept because an id alone does not say which table a
/// line came from. A state directory can outlive its database (a cluster
/// set up again, a backup restored), and the new table hands out the same
/// numbers. See [`OnDisk::confirmed`].
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct OnDisk {
    rows: BTreeSet<(i64, OffsetDateTime)>,
}

impl OnDisk {
    /// The id of every line read, each once.
    pub(super) fn ids(&self) -> BTreeSet<i64> {
        self.rows.iter().map(|(id, _)| *id).collect()
    }

    /// The ids to ask the table about before going on: the highest on disk
    /// and those up to [`MAX_MISSING`] below it, lowest first. The cursor
    /// looks back no further than that, so nothing lower is needed.
    pub(super) fn to_confirm(&self) -> Vec<i64> {
        let ids = self.ids();
        let Some(&highest) = ids.last() else { return Vec::new() };
        ids.range(highest - MAX_MISSING as i64..).copied().collect()
    }

    /// The ids on disk that `in_table` (the table's rows for
    /// [`OnDisk::to_confirm`]) holds with the same timestamp: the lines that
    /// were written from **this** table.
    ///
    /// The mirror goes on from these and from nothing else:
    ///
    /// - all of them confirmed: the ordinary start;
    /// - none: the files are another database's, and the whole table is
    ///   still to be written (the fix for issue 1120 must not leave a new
    ///   cluster unmirrored until its ids pass the old files');
    /// - the highest ones not confirmed: the table lost its newest rows (a
    ///   restored backup), and the mirror goes on from the last row both
    ///   sides hold.
    pub(super) fn confirmed(&self, in_table: &[AuditRow]) -> BTreeSet<i64> {
        in_table
            .iter()
            .filter(|row| self.rows.contains(&(row.id, row.ts)))
            .map(|row| row.id)
            .collect()
    }
}

/// Read the end of the newest `audit-YYYY-MM-DD.jsonl` files under
/// `state_dir`: the newest first, then the one before, until `budget` bytes
/// have been read or no file is left.
///
/// More than one file is read because a day's file can be short (just after
/// midnight the newest holds a line or two, and the rows before them are in
/// yesterday's).
///
/// A line counts when it is whole and holds an integer `id` and an RFC 3339
/// `ts`, which is every line the mirror writes. Anything else is passed
/// over: a line cut off by a crash, a blank line, a file that is not ours.
///
/// An error means the directory or a file could not be read. The caller
/// must not treat that as "nothing on disk": starting from the table's
/// first row is exactly the fault this module exists to end.
pub(super) fn read(state_dir: &Path, budget: u64) -> io::Result<OnDisk> {
    let mut on_disk = OnDisk::default();
    let mut left = budget;
    for path in files_newest_first(state_dir)? {
        if left == 0 {
            break;
        }
        let (tail, spent) = tail_of(&path, left)?;
        left -= spent;
        for line in tail.split(|byte| *byte == b'\n') {
            if let Some(row) = id_and_ts(line) {
                on_disk.rows.insert(row);
            }
        }
    }
    Ok(on_disk)
}

/// The audit files of a directory, the newest date first.
fn files_newest_first(state_dir: &Path) -> io::Result<Vec<PathBuf>> {
    let mut dated = Vec::new();
    for entry in std::fs::read_dir(state_dir)? {
        let path = entry?.path();
        let date = path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(parse_audit_filename);
        // `is_file` follows a link, as the writer's `open` does.
        if let (Some(date), true) = (date, path.is_file()) {
            dated.push((date, path));
        }
    }
    dated.sort_by_key(|(date, _)| std::cmp::Reverse(*date));
    Ok(dated.into_iter().map(|(_, path)| path).collect())
}

/// The last `budget` bytes of a file, cut down to whole lines: when the
/// read starts inside the file, everything up to the first line break is
/// dropped, because it is the end of a line whose beginning was not read.
///
/// Returns the bytes and how many were taken from the budget.
fn tail_of(path: &Path, budget: u64) -> io::Result<(Vec<u8>, u64)> {
    let mut file = File::open(path)?;
    let len = file.metadata()?.len();
    let take = len.min(budget);
    let start = len - take;
    // Read one byte more than asked when the read starts inside the file.
    // If that byte is a line break, the piece after it is a whole line and
    // is kept; if not, the piece is the end of a longer line and goes.
    let from = start.saturating_sub(1);
    file.seek(SeekFrom::Start(from))?;
    let mut bytes = Vec::with_capacity((len - from) as usize);
    // `take`: the file may grow while it is read (a running daemon's is
    // appended to); what was there at the start is enough.
    file.take(len - from).read_to_end(&mut bytes)?;
    if start > 0 {
        match bytes.iter().position(|byte| *byte == b'\n') {
            Some(line_break) => drop(bytes.drain(..=line_break)),
            None => bytes.clear(),
        }
    }
    Ok((bytes, take))
}

/// The `id` and `ts` of one line, when it is a line the mirror wrote.
fn id_and_ts(line: &[u8]) -> Option<(i64, OffsetDateTime)> {
    /// The two fields of a line that are needed; serde skips the rest
    /// (the payload is most of a line) without building it.
    #[derive(serde::Deserialize)]
    struct Head {
        id: i64,
        ts: String,
    }
    // serde would also read a JSON array as this struct, field by field.
    // The mirror writes objects only.
    if line.first() != Some(&b'{') {
        return None;
    }
    let head: Head = serde_json::from_slice(line).ok()?;
    let ts = OffsetDateTime::parse(&head.ts, &Rfc3339).ok()?;
    Some((head.id, ts))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A line as the mirror writes it, with the day as its timestamp.
    fn line(id: i64, day: &str) -> String {
        format!(
            "{{\"action\":\"a\",\"actor\":\"core\",\"id\":{id},\"payload\":{{\"n\":{id}}},\"ts\":\"{day}T10:00:00Z\"}}\n"
        )
    }

    fn write_day(dir: &Path, day: &str, ids: std::ops::RangeInclusive<i64>) {
        let body: String = ids.map(|id| line(id, day)).collect();
        std::fs::write(dir.join(format!("audit-{day}.jsonl")), body).unwrap();
    }

    fn set(ids: std::ops::RangeInclusive<i64>) -> BTreeSet<i64> {
        ids.collect()
    }

    /// The table's row for a line written by `line(id, day)`.
    fn table_row(id: i64, day: &str) -> AuditRow {
        AuditRow {
            id,
            ts: OffsetDateTime::parse(&format!("{day}T10:00:00Z"), &Rfc3339).unwrap(),
            actor: "core".into(),
            action: "a".into(),
            payload: serde_json::json!({"n": id}),
        }
    }

    #[test]
    fn an_empty_directory_holds_nothing() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(read(dir.path(), TAIL_BYTES).unwrap(), OnDisk::default());
    }

    #[test]
    fn a_directory_that_cannot_be_read_is_an_error_not_an_empty_one() {
        let dir = tempfile::tempdir().unwrap();
        let gone = dir.path().join("not-there");
        assert!(read(&gone, TAIL_BYTES).is_err());
    }

    #[test]
    fn the_ids_of_a_file_are_read() {
        let dir = tempfile::tempdir().unwrap();
        write_day(dir.path(), "2026-12-26", 1..=3);
        assert_eq!(read(dir.path(), TAIL_BYTES).unwrap().ids(), set(1..=3));
    }

    /// The line the mirror really writes, not this file's imitation of it.
    #[test]
    fn a_line_written_by_the_mirror_is_read_back_as_its_row() {
        let dir = tempfile::tempdir().unwrap();
        let row = AuditRow {
            id: 41,
            // Microseconds, as Postgres keeps them.
            ts: OffsetDateTime::from_unix_timestamp_nanos(1_798_286_400_123_456_000).unwrap(),
            actor: "tool:shell-exec".into(),
            action: "call".into(),
            payload: serde_json::json!({"req": {"argv": ["echo", "{\"id\": 7}\n"]}}),
        };
        std::fs::write(
            dir.path().join("audit-2026-12-26.jsonl"),
            crate::audit_mirror::format_jsonl_line(&row),
        )
        .unwrap();
        let got = read(dir.path(), TAIL_BYTES).unwrap();
        assert_eq!(got.ids(), set(41..=41));
        assert_eq!(got.confirmed(&[row]), set(41..=41));
    }

    /// A crash can leave the last line cut off; the line before it is the
    /// last whole one.
    #[test]
    fn a_line_that_was_cut_off_is_passed_over() {
        let dir = tempfile::tempdir().unwrap();
        let mut body = line(1, "2026-12-26") + &line(2, "2026-12-26");
        body.push_str("{\"action\":\"a\",\"actor\":\"core\",\"id\":3,\"payl");
        std::fs::write(dir.path().join("audit-2026-12-26.jsonl"), body).unwrap();
        assert_eq!(read(dir.path(), TAIL_BYTES).unwrap().ids(), set(1..=2));
    }

    #[test]
    fn a_line_without_an_integer_id_and_a_timestamp_is_passed_over() {
        let dir = tempfile::tempdir().unwrap();
        let body = [
            line(1, "2026-12-26"),
            "\n".into(),
            "not json\n".into(),
            "{\"id\":\"2\",\"ts\":\"2026-12-26T10:00:00Z\"}\n".into(),
            "{\"id\":3}\n".into(),
            "{\"id\":5,\"ts\":\"yesterday\"}\n".into(),
            "[4,\"2026-12-26T10:00:00Z\"]\n".into(),
        ]
        .concat();
        std::fs::write(dir.path().join("audit-2026-12-26.jsonl"), body).unwrap();
        assert_eq!(read(dir.path(), TAIL_BYTES).unwrap().ids(), set(1..=1));
    }

    /// The budget is what keeps a start cheap on a file of gigabytes. The
    /// first line of what is read is the end of a line whose beginning was
    /// not read, and must not be taken for a line.
    #[test]
    fn only_the_end_of_a_long_file_is_read_and_its_first_piece_is_dropped() {
        let dir = tempfile::tempdir().unwrap();
        write_day(dir.path(), "2026-12-26", 1..=100);
        let three: u64 = (98..=100).map(|id| line(id, "2026-12-26").len() as u64).sum();
        // The last three lines and half of the one before them.
        let half = line(97, "2026-12-26").len() as u64 / 2;
        let got = read(dir.path(), three + half).unwrap();
        assert_eq!(got.ids(), set(98..=100));
    }

    #[test]
    fn a_read_that_starts_exactly_at_a_line_keeps_that_line() {
        let dir = tempfile::tempdir().unwrap();
        write_day(dir.path(), "2026-12-26", 1..=100);
        let three: u64 = (98..=100).map(|id| line(id, "2026-12-26").len() as u64).sum();
        assert_eq!(read(dir.path(), three).unwrap().ids(), set(98..=100));
        // One byte less, and the first of the three is no longer whole.
        assert_eq!(read(dir.path(), three - 1).unwrap().ids(), set(99..=100));
    }

    /// The rule is "whole lines only", whatever the piece looks like. A
    /// line of the mirror's own cannot be cut so that its end reads as a row
    /// (the end lacks the opening brace), so the file here is not one the
    /// mirror wrote: its second line has a row's text after a prefix.
    #[test]
    fn the_end_of_a_line_is_never_taken_for_a_line_even_when_it_reads_like_one() {
        let dir = tempfile::tempdir().unwrap();
        let whole = line(77, "2026-12-26");
        let body = format!("{}prefix {whole}", line(1, "2026-12-26"));
        std::fs::write(dir.path().join("audit-2026-12-26.jsonl"), body).unwrap();
        // Exactly the bytes after "prefix ".
        let got = read(dir.path(), whole.len() as u64).unwrap();
        assert_eq!(got, OnDisk::default());
    }

    /// Just after midnight the newest file holds a line or two.
    #[test]
    fn a_short_newest_file_is_read_together_with_the_one_before() {
        let dir = tempfile::tempdir().unwrap();
        write_day(dir.path(), "2026-12-25", 7..=9);
        write_day(dir.path(), "2026-12-26", 10..=10);
        assert_eq!(read(dir.path(), TAIL_BYTES).unwrap().ids(), set(7..=10));
    }

    #[test]
    fn the_budget_is_spent_over_all_files_together() {
        let dir = tempfile::tempdir().unwrap();
        write_day(dir.path(), "2026-12-24", 1..=5);
        write_day(dir.path(), "2026-12-25", 6..=9);
        write_day(dir.path(), "2026-12-26", 10..=11);
        let one = line(5, "2026-12-26").len() as u64; // one-digit ids: the shortest line
        let two_digit = line(10, "2026-12-26").len() as u64;
        // The newest file whole, then three lines of the one before.
        let got = read(dir.path(), two_digit * 2 + one * 3).unwrap();
        assert_eq!(got.ids(), set(7..=11));
    }

    /// A row is filed under its own day, so a late row can make an older
    /// file the one written last. The name decides, not the time of writing.
    #[test]
    fn files_are_taken_by_the_date_in_their_name_not_by_when_they_were_written() {
        let dir = tempfile::tempdir().unwrap();
        write_day(dir.path(), "2026-12-26", 51..=60);
        write_day(dir.path(), "2026-12-25", 1..=50); // written last
        let one = line(60, "2026-12-26").len() as u64;
        let got = read(dir.path(), one * 2).unwrap();
        assert_eq!(got.ids(), set(59..=60));
    }

    #[test]
    fn files_that_are_not_audit_files_are_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        write_day(dir.path(), "2026-12-26", 1..=2);
        std::fs::write(dir.path().join("audit-2026-12-27.jsonl~"), line(900, "2026-12-27")).unwrap();
        std::fs::write(dir.path().join("notes.jsonl"), line(901, "2026-12-27")).unwrap();
        // A directory with an audit file's name: not ours, and reading it
        // as a file would be an error that stops the mirror.
        std::fs::create_dir(dir.path().join("audit-2026-12-28.jsonl")).unwrap();
        assert_eq!(read(dir.path(), TAIL_BYTES).unwrap().ids(), set(1..=2));
    }

    /// The files of a host that ran before this fix hold each row once per
    /// daemon start. The set of ids does not mind.
    #[test]
    fn an_id_that_occurs_twice_is_counted_once() {
        let dir = tempfile::tempdir().unwrap();
        let body = [line(1, "2026-12-26"), line(2, "2026-12-26"), line(1, "2026-12-26"), line(2, "2026-12-26")].concat();
        std::fs::write(dir.path().join("audit-2026-12-26.jsonl"), body).unwrap();
        assert_eq!(read(dir.path(), TAIL_BYTES).unwrap().ids(), set(1..=2));
    }

    #[test]
    fn the_table_is_asked_about_the_highest_ids_only() {
        let dir = tempfile::tempdir().unwrap();
        write_day(dir.path(), "2026-12-26", 1..=3000);
        let asked = read(dir.path(), TAIL_BYTES).unwrap().to_confirm();
        assert_eq!(asked.first(), Some(&(3000 - MAX_MISSING as i64)));
        assert_eq!(asked.last(), Some(&3000));
        assert_eq!(asked.len(), MAX_MISSING + 1);
        assert!(OnDisk::default().to_confirm().is_empty());
    }

    #[test]
    fn a_line_is_confirmed_by_a_table_row_with_its_id_and_its_timestamp() {
        let dir = tempfile::tempdir().unwrap();
        write_day(dir.path(), "2026-12-26", 1..=4);
        let on_disk = read(dir.path(), TAIL_BYTES).unwrap();
        let in_table = [
            table_row(1, "2026-12-26"),
            table_row(2, "2026-12-26"),
            // The same number, another row: a table that began again.
            table_row(3, "2026-12-27"),
            // Id 4 is not in the table at all. Id 9 is not on disk.
            table_row(9, "2026-12-26"),
        ];
        assert_eq!(on_disk.confirmed(&in_table), set(1..=2));
    }

    /// The same instant written with another offset is the same row.
    #[test]
    fn a_timestamp_is_compared_as_an_instant_not_as_text() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("audit-2026-12-26.jsonl"),
            "{\"id\":1,\"ts\":\"2026-12-26T11:00:00+01:00\"}\n",
        )
        .unwrap();
        let on_disk = read(dir.path(), TAIL_BYTES).unwrap();
        assert_eq!(on_disk.confirmed(&[table_row(1, "2026-12-26")]), set(1..=1));
    }
}
