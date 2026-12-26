//! The mirror's writing half: fetch the rows the files do not hold yet and
//! append each to the JSONL file of its own UTC day.
//!
//! One wake-up of the mirror is one call of [`catch_up`]:
//!
//! 1. **At the first call of a run**, hold the files against the table
//!    ([`first_cursor`]): the mirror goes on after the last row that both
//!    hold, instead of writing the whole table again (issue 1120).
//! 2. Ask by name for the ids that were passed over earlier, because a row
//!    can commit after a row with a higher id (issue 1096; `cursor.rs`).
//! 3. Fetch what is above the highest id written, a batch at a time, and
//!    look at the stop signal between two batches.
//!
//! Which rows are still to be written is the [`Cursor`]'s business and is
//! pure; this file is the I/O around it.

use std::io::SeekFrom;
use std::path::{Path, PathBuf};
use std::time::Instant;

use kastellan_db::audit::{self, AuditRow};
use sqlx::PgPool;
use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
use tokio::sync::watch;
use tracing::{debug, info, warn};

use super::cursor::Cursor;
use super::on_disk::OnDisk;
use super::{audit_log_path_for, format_jsonl_line, CATCHUP_BATCH};

/// Where the mirror's rows come from: the `audit_log` table in the daemon,
/// a scripted table in the tests (`drain/tests.rs`). The seam is what lets
/// the orders of issues 1096 and 1120 be tested without Postgres.
///
/// Errors are text: the mirror only logs them and tries again at its next
/// wake-up.
pub(super) trait Rows {
    /// Up to `limit` rows with an id above `id`, lowest first.
    async fn since(&self, id: i64, limit: i64) -> Result<Vec<AuditRow>, String>;
    /// The rows whose id is in `ids`. An id with no row gives no row.
    async fn by_ids(&self, ids: &[i64]) -> Result<Vec<AuditRow>, String>;
}

impl Rows for PgPool {
    async fn since(&self, id: i64, limit: i64) -> Result<Vec<AuditRow>, String> {
        audit::fetch_since(self, id, limit).await.map_err(|e| e.to_string())
    }
    async fn by_ids(&self, ids: &[i64]) -> Result<Vec<AuditRow>, String> {
        audit::fetch_by_ids(self, ids).await.map_err(|e| e.to_string())
    }
}

/// What one run of the mirror task keeps between its wake-ups.
pub(super) struct MirrorState {
    /// What the end of the files held when the run started. Read once, to
    /// make the cursor.
    on_disk: OnDisk,
    /// Which rows are still to be written. `None` until the files have been
    /// held against the table: that needs a fetch, and a fetch can fail, in
    /// which case the next wake-up tries again. ⚠️ It must stay `None` on a
    /// failure. A cursor made without the table's answer would start at the
    /// table's first row, which is issue 1120 again.
    cursor: Option<Cursor>,
    files: Files,
}

impl MirrorState {
    /// The state of a run that starts with `on_disk` in its files
    /// (`on_disk::read`).
    pub(super) fn new(on_disk: OnDisk) -> MirrorState {
        MirrorState { on_disk, cursor: None, files: Files { open: None } }
    }

    /// Make sure every line written so far is on the disk, not only in the
    /// kernel's cache.
    pub(super) async fn sync(&mut self) -> Result<(), CatchUpError> {
        self.files.sync().await
    }
}

/// The file being appended to. Rows are filed by the UTC day of their own
/// timestamp, so the open file changes when a row of another day comes.
struct Files {
    open: Option<OpenFile>,
}

struct OpenFile {
    date: time::Date,
    file: tokio::fs::File,
    path: PathBuf,
}

/// Write every row the files do not hold yet. Updates `state` in place.
///
/// New rows are fetched in batches of [`CATCHUP_BATCH`] until a batch comes
/// back short. Between two batches the stop signal is read: a first start
/// against a table of millions of rows takes hours, and the daemon must be
/// stoppable meanwhile. A stop is not an error; the next run goes on from
/// what the files hold.
///
/// Each batch is fsynced once, not each line. Nothing is lost by that: a
/// line that a crash takes from the cache is missing from the files at the
/// next start, and is fetched again because the files say where to go on.
pub(super) async fn catch_up<R: Rows>(
    rows: &R,
    state_dir: &Path,
    state: &mut MirrorState,
    cancel: &watch::Receiver<bool>,
) -> Result<(), CatchUpError> {
    let now = Instant::now();
    let cursor = match &mut state.cursor {
        Some(cursor) => cursor,
        unmade => unmade.insert(first_cursor(rows, &state.on_disk, now).await?),
    };

    // Rows that were passed over and may have committed since.
    let given_up = cursor.give_up_old(now);
    if given_up > 0 {
        debug!(given_up, "audit ids that never showed are no longer asked for (rolled back)");
    }
    let missing = cursor.missing();
    if !missing.is_empty() {
        let late = rows.by_ids(&missing).await.map_err(CatchUpError::Fetch)?;
        state.files.write(state_dir, cursor, late, now).await?;
    }

    // Rows above the highest id written.
    while !stopping(cancel) {
        let batch = rows
            .since(cursor.max_id(), CATCHUP_BATCH)
            .await
            .map_err(CatchUpError::Fetch)?;
        let fetched = batch.len();
        state.files.write(state_dir, cursor, batch, now).await?;
        if (fetched as i64) < CATCHUP_BATCH {
            break;
        }
    }
    Ok(())
}

/// Has the daemon asked the mirror to stop? A handle that was dropped
/// without a word counts: nobody is left to say stop later.
fn stopping(cancel: &watch::Receiver<bool>) -> bool {
    *cancel.borrow() || cancel.has_changed().is_err()
}

/// The cursor of a run, made from what the files hold **and the table
/// confirms** (`OnDisk::confirmed` says why an id on disk is not enough).
///
/// A failed fetch is an error, never "nothing confirmed".
async fn first_cursor<R: Rows>(
    rows: &R,
    on_disk: &OnDisk,
    now: Instant,
) -> Result<Cursor, CatchUpError> {
    let asked = on_disk.to_confirm();
    if asked.is_empty() {
        info!("the audit files hold no row yet: mirroring audit_log from its first row");
        return Ok(Cursor::from_start());
    }
    let in_table = rows.by_ids(&asked).await.map_err(CatchUpError::Fetch)?;
    let confirmed = on_disk.confirmed(&in_table);
    let cursor = Cursor::resume(&confirmed, now);
    let unconfirmed = asked.len() - confirmed.len();
    if confirmed.is_empty() {
        warn!(
            rows_on_disk = asked.len(),
            "none of the newest rows in the audit files is in audit_log: the files are \
             taken to be another database's, and audit_log is mirrored from its first row"
        );
    } else if unconfirmed > 0 {
        warn!(
            unconfirmed,
            goes_on_after = cursor.max_id(),
            "rows at the end of the audit files are not in audit_log (a restored \
             database?): the mirror goes on after the last row both hold"
        );
    } else {
        info!(
            goes_on_after = cursor.max_id(),
            watched = cursor.missing().len(),
            "audit mirror goes on after the last row its files hold"
        );
    }
    Ok(cursor)
}

impl Files {
    /// Append the rows the cursor still wants, then fsync once.
    async fn write(
        &mut self,
        state_dir: &Path,
        cursor: &mut Cursor,
        rows: Vec<AuditRow>,
        now: Instant,
    ) -> Result<(), CatchUpError> {
        for row in rows {
            // The guard that keeps a row out of the files twice, whatever a
            // fetch returns.
            if !cursor.wants(row.id) {
                continue;
            }
            self.append(state_dir, &row).await?;
            let given_up = cursor.wrote(row.id, now);
            if given_up > 0 {
                warn!(
                    given_up,
                    below = row.id,
                    "the audit mirror passed over more ids than it watches; if rows with the \
                     lowest of them commit later, they will be in audit_log and not in the files"
                );
            }
        }
        self.sync().await
    }

    /// Append one row to the file of its day, opening that file if another
    /// (or none) is open.
    async fn append(&mut self, state_dir: &Path, row: &AuditRow) -> Result<(), CatchUpError> {
        let date = row.ts.date();
        if !matches!(&self.open, Some(open) if open.date == date) {
            // Leave the old file whole on the disk before going to another.
            self.sync().await?;
            let path = audit_log_path_for(state_dir, date);
            let file = open_on_a_fresh_line(&path)
                .await
                .map_err(|e| CatchUpError::OpenFile(path.clone(), e))?;
            self.open = Some(OpenFile { date, file, path });
        }
        let open = self.open.as_mut().expect("a file was just opened");
        open.file
            .write_all(format_jsonl_line(row).as_bytes())
            .await
            .map_err(|e| CatchUpError::Write(open.path.clone(), e))?;
        // tokio hands a write to a helper thread and reports its failure at
        // the next call. `flush` waits for it, so that a row is recorded as
        // written only when it was.
        open.file
            .flush()
            .await
            .map_err(|e| CatchUpError::Write(open.path.clone(), e))
    }

    async fn sync(&mut self) -> Result<(), CatchUpError> {
        match &mut self.open {
            Some(open) => open
                .file
                .sync_all()
                .await
                .map_err(|e| CatchUpError::Fsync(open.path.clone(), e)),
            None => Ok(()),
        }
    }
}

/// Open a day's file for appending, owner-private, and make sure the next
/// write starts a line.
///
/// A crash can cut the last line off. Appended to as it is, the next row
/// would be glued to the cut-off piece, and the two together are a line
/// that no reader can parse: the row would be in the file and invisible.
async fn open_on_a_fresh_line(path: &Path) -> std::io::Result<tokio::fs::File> {
    let mut file = tokio::fs::OpenOptions::new()
        .create(true)
        .append(true)
        // To look at the last byte. Writes still go to the end: that is
        // what `append` means, wherever the file was read.
        .read(true)
        // 0600 on creation (audit 2026-09-02): the mirror carries tool
        // requests, plans and ask text, with none of the table's role gating.
        .mode(0o600)
        .open(path)
        .await?;
    if file.metadata().await?.len() > 0 {
        let mut last = [0u8; 1];
        file.seek(SeekFrom::End(-1)).await?;
        file.read_exact(&mut last).await?;
        if last != *b"\n" {
            file.write_all(b"\n").await?;
            file.flush().await?;
        }
    }
    Ok(file)
}

#[derive(Debug, thiserror::Error)]
pub(super) enum CatchUpError {
    #[error("audit_log fetch: {0}")]
    Fetch(String),
    #[error("open {0}: {1}")]
    OpenFile(PathBuf, std::io::Error),
    #[error("write {0}: {1}")]
    Write(PathBuf, std::io::Error),
    #[error("fsync {0}: {1}")]
    Fsync(PathBuf, std::io::Error),
}

#[cfg(test)]
mod tests;
