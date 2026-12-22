//! Is an installed worker venv still built from the checkout it came from?
//! (issue 1087)
//!
//! An installed host runs a Python worker from a **non-editable** venv under
//! the share root: a non-editable install (`uv sync --no-editable`, a plain
//! `pip install`) *copies* the worker's code into the venv. A later `git pull`
//! therefore changes nothing the daemon runs until the worker's `install.sh`
//! is run again — and before this module nothing said so.
//!
//! The fix has two halves that meet in one directory inside the venv,
//! [`STAMP_DIR`]:
//!
//! - **Install time** — `scripts/workers/stamp-venv-source.sh` copies the
//!   runtime-relevant inputs (the worker's `src`, `pyproject.toml`, lock file)
//!   *before* the venv is built from them, and once the build succeeds moves
//!   that copy to `<venv>/kastellan-built-from/tree/`, with the checkout's
//!   absolute worker dir in `<venv>/kastellan-built-from/source`.
//! - **Boot time** — [`check`] compares that copy, byte for byte, against the
//!   same paths in the checkout now. Any difference means the venv is stale.
//!
//! A byte comparison of a plain copy was chosen over a digest so that the shell
//! and Rust halves share no hashing format that could drift apart.
//!
//! A venv **without** a stamp is not checked: the checkout's own editable venv
//! (the test suites use it) runs the checkout's code directly and cannot go
//! stale this way, and a venv installed before this change has none until
//! `install.sh` runs again. [`refusal`] does not refuse an unstamped venv, but
//! warns unless [`is_editable`] shows it is the editable kind (issue 1092).

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::io;
use std::path::{Path, PathBuf};

/// The directory inside a venv that records what it was built from.
pub const STAMP_DIR: &str = "kastellan-built-from";
/// File in [`STAMP_DIR`] holding the absolute checkout worker dir, one line.
pub const SOURCE_FILE: &str = "source";
/// Directory in [`STAMP_DIR`] holding the copy of the build inputs.
pub const TREE_DIR: &str = "tree";

/// How many differing paths a [`Freshness::Stale`] detail names before it
/// says "and N more" — enough to point at the change, short enough for a log line.
const NAMED_PATHS: usize = 5;

/// What [`check`] found out about a venv.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Freshness {
    /// No stamp: an editable venv, or one installed before issue 1087.
    /// Nothing to compare against, so nothing is claimed.
    Unstamped,
    /// The stamp's copy matches the checkout.
    Fresh,
    /// The checkout the stamp names no longer exists (moved or deleted). The
    /// venv still works — it holds its own copy — but freshness is unknown.
    SourceGone { source: PathBuf },
    /// The venv was built from different files than the checkout holds now.
    /// `differing` lists paths relative to the worker dir, sorted.
    Stale { source: PathBuf, differing: Vec<PathBuf> },
    /// A stamp exists but could not be read (a broken install). Freshness
    /// cannot be vouched for.
    Unreadable { detail: String },
}

impl Freshness {
    /// A one-line operator explanation for the outcomes that need one, naming
    /// the script that fixes it. `None` for [`Freshness::Unstamped`] and
    /// [`Freshness::Fresh`].
    pub fn detail(&self, install_script: &str) -> Option<String> {
        match self {
            Freshness::Unstamped | Freshness::Fresh => None,
            Freshness::SourceGone { source } => Some(format!(
                "the venv was built from {}, which no longer exists; cannot tell whether \
                 it is current (run {install_script} from the checkout's new location)",
                source.display()
            )),
            Freshness::Stale { source, differing } => {
                let mut named: Vec<String> = differing
                    .iter()
                    .take(NAMED_PATHS)
                    .map(|p| p.display().to_string())
                    .collect();
                if differing.len() > NAMED_PATHS {
                    named.push(format!("and {} more", differing.len() - NAMED_PATHS));
                }
                Some(format!(
                    "the venv is stale: {} changed in {} since it was built (run {install_script})",
                    named.join(", "),
                    source.display()
                ))
            }
            Freshness::Unreadable { detail } => {
                Some(format!(
                    "cannot check the venv's build stamp: {detail} (run {install_script})"
                ))
            }
        }
    }
}

/// The refusal detail for a host-mode worker whose venv is `venv_dir`, or
/// `None` to register it. The one decision both venv workers' manifests share:
/// a stale or unreadable stamp refuses the worker (the operator runs
/// `install_script`); a gone checkout only warns, because the venv holds its
/// own copy and runs without one.
pub fn refusal(venv_dir: &Path, install_script: &str, worker: &str) -> Option<String> {
    let freshness = check(venv_dir);
    if freshness == Freshness::Unstamped {
        // Says why nothing was checked. An editable venv runs the checkout's
        // code and needs no stamp; any other may be exactly the stale one (one
        // installed before issue 1087, or a `*_VENV_DIR` override the install
        // script never stamped, issue 1092), so that one warns.
        if is_editable(venv_dir) {
            tracing::info!(
                worker,
                "venv {} is an editable install, so it is not checked for staleness",
                venv_dir.display()
            );
        } else {
            tracing::warn!(
                worker,
                "venv {} has no build stamp, so nothing checks that it is current: run \
                 {install_script} (export this worker's *_VENV_DIR first if the daemon's \
                 env sets it)",
                venv_dir.display()
            );
        }
    }
    let detail = freshness.detail(install_script)?;
    if matches!(freshness, Freshness::SourceGone { .. }) {
        tracing::warn!(worker, "{detail}");
        return None;
    }
    Some(detail)
}

/// Whether `venv_dir` holds the worker as an **editable** install, read from
/// the `direct_url.json` (PEP 610) that uv and pip write into each
/// `kastellan_worker_*` dist-info under `lib/*/site-packages`. `false` when
/// none says so, including a venv whose layout cannot be read: an unknown venv
/// is treated as one that can go stale.
pub fn is_editable(venv_dir: &Path) -> bool {
    let Ok(libs) = std::fs::read_dir(venv_dir.join("lib")) else { return false };
    libs.flatten()
        .filter_map(|lib| std::fs::read_dir(lib.path().join("site-packages")).ok())
        .flat_map(|dists| dists.flatten())
        .filter(|d| {
            let name = d.file_name().to_string_lossy().into_owned();
            name.starts_with("kastellan_worker_") && name.ends_with(".dist-info")
        })
        .filter_map(|d| std::fs::read_to_string(d.path().join("direct_url.json")).ok())
        .any(|json| direct_url_is_editable(&json))
}

/// Whether a PEP 610 `direct_url.json` records an editable install. Pure; only
/// a JSON `true` at `dir_info.editable` counts.
pub fn direct_url_is_editable(json: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(json)
        .ok()
        .and_then(|v| v.pointer("/dir_info/editable").and_then(serde_json::Value::as_bool))
        .unwrap_or(false)
}

/// Whether a path (relative to a compared root) takes part in the comparison.
///
/// Pure. Bytecode caches are written by whoever last ran the code (a test run
/// in the checkout leaves `__pycache__/` beside the sources), and dotfiles and
/// editor backups (`.DS_Store`, `x.py~`, `#x.py#`) are editor or OS litter:
/// none is an input to the build.
pub fn compared(rel: &Path) -> bool {
    rel.components().all(|c| {
        let name = c.as_os_str().to_string_lossy();
        name != "__pycache__"
            && !name.starts_with('.')
            && !name.starts_with('#')
            && !name.ends_with('~')
            && !name.ends_with(".pyc")
    })
}

/// The paths whose contents differ between what the venv was `built` from and
/// what the checkout holds `now`, including paths present on one side only.
///
/// Pure; both maps are keyed by path relative to the worker dir. The result is
/// sorted.
pub fn differing(
    built: &BTreeMap<PathBuf, Vec<u8>>,
    now: &BTreeMap<PathBuf, Vec<u8>>,
) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = built
        .iter()
        .filter(|(path, bytes)| now.get(*path) != Some(*bytes))
        .map(|(path, _)| path.clone())
        .chain(now.keys().filter(|p| !built.contains_key(*p)).cloned())
        .collect();
    out.sort();
    out
}

/// Compare `venv_dir`'s build stamp against the checkout it names.
///
/// Reads the filesystem; the decision itself is [`differing`].
pub fn check(venv_dir: &Path) -> Freshness {
    let stamp = venv_dir.join(STAMP_DIR);
    let unreadable = |what: &str, e: io::Error| Freshness::Unreadable {
        detail: format!("{what} in {}: {e}", stamp.display()),
    };
    // Only a stamp that is truly absent means "not checked": any other stat
    // error is a broken stamp, which refuses. (`symlink_metadata`, so a dangling
    // link counts as present and then fails to read below.)
    match std::fs::symlink_metadata(&stamp) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Freshness::Unstamped,
        Err(e) => return unreadable(STAMP_DIR, e),
        Ok(_) => {}
    }

    let source = match std::fs::read_to_string(stamp.join(SOURCE_FILE)) {
        Ok(s) => PathBuf::from(s.strip_suffix('\n').unwrap_or(&s)),
        Err(e) => return unreadable(SOURCE_FILE, e),
    };
    // A relative path would be read against the daemon's working directory,
    // which says nothing about the checkout.
    if !source.is_absolute() {
        return Freshness::Unreadable {
            detail: format!("{SOURCE_FILE} in {} is not an absolute path", stamp.display()),
        };
    }
    // Only a checkout that is truly gone (NotFound) warns and registers. One the
    // daemon cannot stat (EACCES, a macOS privacy-protected folder) is
    // unreadable, which refuses.
    match std::fs::metadata(&source) {
        Ok(m) if m.is_dir() => {}
        Ok(_) => {
            return Freshness::Unreadable {
                detail: format!("{} is not a directory", source.display()),
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Freshness::SourceGone { source },
        Err(e) => {
            return Freshness::Unreadable {
                detail: format!("reading {}: {e}", source.display()),
            }
        }
    }

    let tree = stamp.join(TREE_DIR);
    // The inputs are the tree's top-level entries: the install script decides
    // what to copy, so this side needs no list of its own.
    let inputs: Vec<OsString> = match std::fs::read_dir(&tree) {
        Ok(entries) => match entries.map(|e| e.map(|e| e.file_name())).collect() {
            Ok(names) => names,
            Err(e) => return unreadable(TREE_DIR, e),
        },
        Err(e) => return unreadable(TREE_DIR, e),
    };
    let built = match read_inputs(&tree, &inputs) {
        Ok(files) => files,
        Err(e) => return unreadable(TREE_DIR, e),
    };
    let now = match read_inputs(&source, &inputs) {
        Ok(files) => files,
        Err(e) => {
            return Freshness::Unreadable {
                detail: format!("reading {}: {e}", source.display()),
            }
        }
    };
    let differing = differing(&built, &now);
    if differing.is_empty() {
        Freshness::Fresh
    } else {
        Freshness::Stale { source, differing }
    }
}

/// Every compared file under `root/<input>` for each input, keyed by its path
/// relative to `root`. An input missing under `root` contributes nothing, so it
/// shows up in [`differing`] as present on one side only.
pub fn read_inputs(root: &Path, inputs: &[OsString]) -> io::Result<BTreeMap<PathBuf, Vec<u8>>> {
    let mut files = BTreeMap::new();
    for input in inputs {
        collect(root, Path::new(input), &mut files)?;
    }
    Ok(files)
}

/// Add `root/rel` to `files`: a regular file's bytes, or every compared file
/// below a directory. Symlinked directories are not followed, so the walk
/// cannot loop or descend outside the tree; a symlinked file is read through.
/// Anything else (a FIFO, a socket) is skipped: reading a FIFO would block the
/// daemon's boot forever.
fn collect(root: &Path, rel: &Path, files: &mut BTreeMap<PathBuf, Vec<u8>>) -> io::Result<()> {
    if !compared(rel) {
        return Ok(());
    }
    let path = root.join(rel);
    let meta = match std::fs::symlink_metadata(&path) {
        Ok(m) => m,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    if meta.is_dir() {
        for entry in std::fs::read_dir(&path)? {
            collect(root, &rel.join(entry?.file_name()), files)?;
        }
    } else if meta.is_file() || (meta.file_type().is_symlink() && path.is_file()) {
        files.insert(rel.to_path_buf(), std::fs::read(&path)?);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
