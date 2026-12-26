//! The mirror's writing half: fetch the rows the files do not hold yet and
//! append each to the JSONL file of its own UTC day.
//!
//! Moved out of `audit_mirror.rs` unchanged (issue 1120), so that file stays
//! under the size cap.

use std::path::{Path, PathBuf};

use kastellan_db::audit::{self, AuditRow};
use sqlx::PgPool;
use tokio::io::AsyncWriteExt;

use super::{audit_log_path_for, format_jsonl_line, CATCHUP_BATCH};

/// Per-task state: which date the currently-open file is for, and
/// the highest `audit_log.id` we have already mirrored. Both are kept
/// in sync with the file on disk.
pub(super) struct MirrorState {
    pub(super) last_seen_id: i64,
    pub(super) open_file: Option<OpenFile>,
}

pub(super) struct OpenFile {
    date: time::Date,
    pub(super) file: tokio::fs::File,
    pub(super) path: PathBuf,
}

/// Pull every row with `id > state.last_seen_id` and append each one
/// to the JSONL file. Updates `state` in place. Loops in batches of
/// [`CATCHUP_BATCH`] until the result is shorter than the batch
/// (canonical "drain a paginated stream" idiom).
pub(super) async fn catch_up(
    pool: &PgPool,
    state_dir: &Path,
    state: &mut MirrorState,
) -> Result<(), CatchUpError> {
    loop {
        let rows = audit::fetch_since(pool, state.last_seen_id, CATCHUP_BATCH)
            .await
            .map_err(|e| CatchUpError::Fetch(e.to_string()))?;
        let n = rows.len();
        for row in rows {
            write_row(state_dir, state, &row).await?;
        }
        if (n as i64) < CATCHUP_BATCH {
            return Ok(());
        }
    }
}

/// Append one row to today's file (rotating if the date has changed
/// since the file was opened) and fsync.
async fn write_row(
    state_dir: &Path,
    state: &mut MirrorState,
    row: &AuditRow,
) -> Result<(), CatchUpError> {
    let date = row.ts.date();
    // Rotate if today's file isn't the right one.
    let need_open = match &state.open_file {
        None => true,
        Some(of) => of.date != date,
    };
    if need_open {
        if let Some(of) = state.open_file.take() {
            // Close the old file with a final fsync so a tail -f
            // reader sees everything before the rotation. tokio's
            // `File::sync_all` takes `&self`; we rely on Drop to
            // close the underlying fd after the future resolves.
            let _ = of.file.sync_all().await;
        }
        let path = audit_log_path_for(state_dir, date);
        let file = tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            // 0600 on creation (audit 2026-09-02): see the dir comment above.
            .mode(0o600)
            .open(&path)
            .await
            .map_err(|e| CatchUpError::OpenFile(path.clone(), e))?;
        state.open_file = Some(OpenFile { date, file, path });
    }

    let line = format_jsonl_line(row);
    let of = state.open_file.as_mut().expect("open_file just set");
    of.file
        .write_all(line.as_bytes())
        .await
        .map_err(|e| CatchUpError::Write(of.path.clone(), e))?;
    of.file
        .sync_all()
        .await
        .map_err(|e| CatchUpError::Fsync(of.path.clone(), e))?;

    state.last_seen_id = row.id;
    Ok(())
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
