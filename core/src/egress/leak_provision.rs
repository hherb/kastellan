//! Host side of egress slice #3b: provision per-worker secret-value
//! fingerprints into the sidecar scratch dir (the proxy re-reads them for every chunk it relays)
//! and shape the provisioning audit row. The fingerprints themselves are
//! computed by [`crate::secrets::vault::Vault::value_fingerprint`]; this module
//! writes the `secret_hashes.json` file and builds the audit row.
//!
//! Spawn-wiring writes the fingerprints known at spawn (none in production).
//! Each call's secrets are merged in before the call by [`merge_secret_hashes`],
//! from the dispatch chokepoint.

use std::io;
use std::path::Path;

use kastellan_leak_scan::{parse_hashes, read_hashes_file, serialize_hashes, SecretFingerprint};

use super::audit::{EgressAuditRow, ACTOR};

/// File name written into the sidecar scratch dir (sibling of the UDS + ca.pem).
/// MUST match the name the proxy reads (`egress-proxy::main`).
pub const SECRET_HASHES_FILE_NAME: &str = "secret_hashes.json";

/// Atomically write `fps` to `<scratch>/secret_hashes.json`. Writes to a temp
/// file in the same dir then renames, so the proxy, which reads it at any moment,
/// never observes a torn file. An empty slice writes an empty list (the proxy
/// treats that as "no scanning").
pub fn write_secret_hashes(scratch: &Path, fps: &[SecretFingerprint]) -> io::Result<()> {
    let final_path = scratch.join(SECRET_HASHES_FILE_NAME);
    let tmp_path = scratch.join(format!("{SECRET_HASHES_FILE_NAME}.tmp"));
    // 0600 + O_EXCL (audit 2026-09-02, F4): this file holds an unsalted
    // SHA-256 and the exact length of every provisioned secret — an offline
    // dictionary target — and `fs::write` created it 0644 while following
    // any symlink planted at the tmp name. A stale tmp from an interrupted
    // write is ours (the scratch dir is exclusively owned), so clear it first.
    let _ = std::fs::remove_file(&tmp_path);
    {
        use std::io::Write as _;
        let mut f = kastellan_sandbox::private_dir::create_private_file(&tmp_path)?;
        f.write_all(serialize_hashes(fps).as_bytes())?;
        f.flush()?;
    }
    std::fs::rename(&tmp_path, &final_path)
}

/// Build the `policy / egress.secret_hash.provisioned` audit row that lets a
/// later leak hash (which carries only the value SHA-256) be correlated back to
/// a secret *name*. The value hash is one-way, so `name + value_sha256` is safe
/// to persist. Pure — the caller inserts it.
pub fn provision_audit_row(worker: &str, name: &str, fp: &SecretFingerprint) -> EgressAuditRow {
    let value_sha256 = fp
        .sha256
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    EgressAuditRow {
        actor: ACTOR,
        action: "egress.secret_hash.provisioned".to_string(),
        payload: serde_json::json!({
            "worker": worker,
            "name": name,
            "value_sha256": value_sha256,
        }),
    }
}

/// Merge `new` fingerprints into `<scratch>/secret_hashes.json`, keeping the
/// UNION across the worker's lifetime (dedup by `sha256`), and return the
/// newly-added fingerprints (those not already present). Reads the existing
/// file strictly ([`read_existing`]), then atomically rewrites only if the union
/// grew. Union (not overwrite) means a later connection reusing an earlier
/// secret is still scanned (egress slice #3b, #268, decision D2).
///
/// A failure to read the existing file or to write the new one surfaces as
/// `Err`, so the dispatch caller can fail closed (decision D1) rather than let a
/// secret-bearing worker egress unscanned.
///
/// **Concurrency:** this is read-merge-(atomic-rename)-write with no internal
/// lock, so callers MUST serialize calls that target the same `scratch` dir —
/// two concurrent merges would each read the same prior union and the later
/// rename would clobber the earlier, silently dropping a fingerprint (fail-open
/// for that secret). The sole production caller is the dispatch chokepoint via
/// [`super::net_worker::EgressSidecar::provision_dispatch_secrets`], which holds
/// the worker as `&mut SupervisedWorker` for the whole dispatch — so dispatches
/// to a given worker (hence its one scratch dir) are already serialized. Do not
/// add a caller that provisions a worker's scratch concurrently without a lock.
pub fn merge_secret_hashes(
    scratch: &Path,
    new: &[SecretFingerprint],
) -> io::Result<Vec<SecretFingerprint>> {
    let existing = read_existing(scratch)?;
    let mut have: std::collections::HashSet<[u8; 32]> =
        existing.iter().map(|f| f.sha256).collect();
    let mut added: Vec<SecretFingerprint> = Vec::new();
    for fp in new {
        if have.insert(fp.sha256) {
            added.push(fp.clone());
        }
    }
    if !added.is_empty() {
        let mut union = existing;
        union.extend(added.iter().cloned());
        write_secret_hashes(scratch, &union)?;
    }
    Ok(added)
}

/// The fingerprints already provisioned in `scratch`. **Only a file that is not
/// there reads as "none"** (issue 1133).
///
/// A file that is there and cannot be read or understood is an error, and the
/// merge stops before it writes. Read as empty, such a file was rewritten with
/// this call's secrets alone: every secret of an earlier call was dropped from
/// the scan, and nothing said so. The proxy refuses to serve on such a file too
/// (`egress-proxy::scanner`), by the same two functions, so the two cannot come
/// to differ on what "unusable" means.
fn read_existing(scratch: &Path) -> io::Result<Vec<SecretFingerprint>> {
    let unusable = |e: kastellan_leak_scan::HashesError| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("the secrets provisioned so far cannot be read back: {e}"),
        )
    };
    match read_hashes_file(&scratch.join(SECRET_HASHES_FILE_NAME)).map_err(unusable)? {
        None => Ok(Vec::new()),
        Some(text) => parse_hashes(&text).map_err(unusable),
    }
}

/// Build the fail-closed `policy / egress.secret_hash.provision_failed` audit
/// row for when dispatch could not write the scanner patterns for a
/// secret-bearing net worker (the dispatch is then refused; the worker never
/// egresses). Carries the worker name, how many fingerprints were pending, and
/// the error string — no plaintext. Pure; the caller inserts it.
pub fn provision_failed_audit_row(worker: &str, pending: usize, err: &str) -> EgressAuditRow {
    EgressAuditRow {
        actor: ACTOR,
        action: "egress.secret_hash.provision_failed".to_string(),
        payload: serde_json::json!({
            "worker": worker,
            "pending": pending,
            "error": err,
        }),
    }
}

/// Build the `policy / egress.secret_hash.unscannable` audit row: a call handed
/// a force-routed net worker a secret that **no scan looks for**, because its
/// length is outside `MIN_SECRET_LEN..=MAX_SECRET_LEN` (issue 1135). The call
/// goes ahead (the limit is by design), and this row is the only trace that a
/// secret left the vault for the network unwatched. Pure; the caller inserts it.
///
/// `ref_hash` ties it to the call's `secret.redeemed` row, which names the
/// secret. The row says neither the length nor which side of the range it is
/// on: "under 8 bytes" in a log tells its reader how little there is to guess.
pub fn unscannable_audit_row(worker: &str, ref_hash: &str) -> EgressAuditRow {
    EgressAuditRow {
        actor: ACTOR,
        action: "egress.secret_hash.unscannable".to_string(),
        payload: serde_json::json!({
            "worker": worker,
            "ref_hash": ref_hash,
            "reason": UNSCANNABLE_REASON,
        }),
    }
}

/// The `reason` of an [`unscannable_audit_row`]. One word for both sides of the
/// range, on purpose (see there).
pub const UNSCANNABLE_REASON: &str = "length_outside_scannable_range";

/// Build the `policy / egress.secret_hash.provision_failed` audit row for a
/// secret reference the vault **no longer held** when its value was to be
/// fingerprinted (issue 1135): it expired, or was removed, after the call's
/// params were filled in. The call is refused. Same action as
/// [`provision_failed_audit_row`], since it is the same outcome; this one names
/// the reference where that one counts what was pending. Pure.
pub fn provision_gone_audit_row(worker: &str, ref_hash: &str) -> EgressAuditRow {
    EgressAuditRow {
        actor: ACTOR,
        action: "egress.secret_hash.provision_failed".to_string(),
        payload: serde_json::json!({
            "worker": worker,
            "ref_hash": ref_hash,
            "error": SECRET_GONE,
        }),
    }
}

/// What a refused call and its audit row say when a secret reference was gone.
pub const SECRET_GONE: &str = "a secret reference of this call expired or was removed before \
     its value could be fingerprinted for the leak scan; the call was not made";

#[cfg(test)]
mod tests {
    use super::*;
    use kastellan_leak_scan::{fingerprint_value, parse_hashes};

    #[test]
    fn unscannable_row_names_the_ref_and_never_a_length() {
        let row = unscannable_audit_row("web-fetch", "abc123");
        assert_eq!(row.actor, "egress_proxy");
        assert_eq!(row.action, "egress.secret_hash.unscannable");
        assert_eq!(
            row.payload,
            serde_json::json!({
                "worker": "web-fetch",
                "ref_hash": "abc123",
                "reason": "length_outside_scannable_range",
            }),
            "exactly these keys: a length, or which side of the range, must not be added"
        );
    }

    #[test]
    fn provision_gone_row_is_a_provision_failure_that_names_the_ref() {
        let row = provision_gone_audit_row("web-fetch", "abc123");
        assert_eq!(row.action, "egress.secret_hash.provision_failed");
        assert_eq!(row.payload["worker"], "web-fetch");
        assert_eq!(row.payload["ref_hash"], "abc123");
        assert_eq!(row.payload["error"], SECRET_GONE);
    }

    #[test]
    fn write_then_read_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let fps = vec![fingerprint_value(b"provisioned-secret-1").unwrap()];
        write_secret_hashes(dir.path(), &fps).unwrap();
        let s = std::fs::read_to_string(dir.path().join(SECRET_HASHES_FILE_NAME)).unwrap();
        assert_eq!(parse_hashes(&s), Ok(fps));
        // No leftover temp file.
        assert!(!dir.path().join("secret_hashes.json.tmp").exists());
    }

    #[test]
    fn empty_write_is_an_empty_list() {
        let dir = tempfile::tempdir().unwrap();
        write_secret_hashes(dir.path(), &[]).unwrap();
        let s = std::fs::read_to_string(dir.path().join(SECRET_HASHES_FILE_NAME)).unwrap();
        assert_eq!(parse_hashes(&s), Ok(Vec::new()));
    }

    #[test]
    fn provision_audit_row_shape() {
        let fp = fingerprint_value(b"provisioned-secret-2").unwrap();
        let row = provision_audit_row("web-fetch", "OPENAI_KEY", &fp);
        assert_eq!(row.actor, "egress_proxy");
        assert_eq!(row.action, "egress.secret_hash.provisioned");
        assert_eq!(row.payload["worker"], "web-fetch");
        assert_eq!(row.payload["name"], "OPENAI_KEY");
        assert_eq!(row.payload["value_sha256"].as_str().unwrap().len(), 64);
    }

    #[test]
    fn merge_into_empty_writes_and_reports_all_added() {
        let dir = tempfile::tempdir().unwrap();
        let a = fingerprint_value(b"first-secret-value").unwrap();
        let added = merge_secret_hashes(dir.path(), std::slice::from_ref(&a)).unwrap();
        assert_eq!(added, vec![a.clone()]);
        let s = std::fs::read_to_string(dir.path().join(SECRET_HASHES_FILE_NAME)).unwrap();
        assert_eq!(parse_hashes(&s), Ok(vec![a]));
    }

    #[test]
    fn merge_unions_across_calls_dedup_by_sha256() {
        let dir = tempfile::tempdir().unwrap();
        let a = fingerprint_value(b"first-secret-value").unwrap();
        let b = fingerprint_value(b"second-secret-value").unwrap();
        merge_secret_hashes(dir.path(), std::slice::from_ref(&a)).unwrap();
        let added = merge_secret_hashes(dir.path(), &[a.clone(), b.clone()]).unwrap();
        assert_eq!(added, vec![b.clone()]);
        let s = std::fs::read_to_string(dir.path().join(SECRET_HASHES_FILE_NAME)).unwrap();
        let got = parse_hashes(&s).unwrap();
        assert_eq!(got.len(), 2);
        assert!(got.contains(&a) && got.contains(&b));
    }

    #[test]
    fn merge_of_already_present_adds_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let a = fingerprint_value(b"first-secret-value").unwrap();
        merge_secret_hashes(dir.path(), std::slice::from_ref(&a)).unwrap();
        let added = merge_secret_hashes(dir.path(), std::slice::from_ref(&a)).unwrap();
        assert!(added.is_empty());
    }

    #[test]
    fn merge_refuses_a_file_it_cannot_read_back_and_leaves_it_alone() {
        // Read as empty (issue 1133), each of these files was rewritten with the
        // new call's secret alone: the earlier ones were dropped from the scan.
        let a = fingerprint_value(b"first-secret-value").unwrap();
        for unusable in ["not json", r#"{"version":2,"secrets":[]}"#, ""] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join(SECRET_HASHES_FILE_NAME);
            std::fs::write(&path, unusable).unwrap();

            let err = merge_secret_hashes(dir.path(), std::slice::from_ref(&a)).unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::InvalidData, "{unusable:?}");
            assert!(
                err.to_string().starts_with("the secrets provisioned so far cannot be read back: "),
                "{err}"
            );
            // Not replaced: what was there is evidence, and overwriting it would
            // make the next call's merge succeed on a file that lost secrets.
            assert_eq!(std::fs::read_to_string(&path).unwrap(), unusable);
        }
    }

    #[test]
    fn merge_refuses_a_file_that_is_there_and_unreadable() {
        // A directory in the file's place: not "missing".
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir(dir.path().join(SECRET_HASHES_FILE_NAME)).unwrap();
        let a = fingerprint_value(b"first-secret-value").unwrap();
        let err = merge_secret_hashes(dir.path(), &[a]).unwrap_err();
        // Refused at the read, and in its words. (Read as "missing", the merge
        // would fail too, later and for another reason: the rename over a
        // directory. That failure must not pass for this one.)
        assert_eq!(err.kind(), io::ErrorKind::InvalidData);
        assert!(
            err.to_string().starts_with(
                "the secrets provisioned so far cannot be read back: the fingerprint file cannot be read: "
            ),
            "{err}"
        );
        // Nothing was written beside it either.
        assert!(!dir.path().join("secret_hashes.json.tmp").exists());
    }

    #[test]
    fn merge_errors_when_scratch_unwritable() {
        let missing = std::path::Path::new("/nonexistent-kastellan-268/scratch");
        let a = fingerprint_value(b"first-secret-value").unwrap();
        assert!(merge_secret_hashes(missing, &[a]).is_err());
    }

    #[test]
    fn provision_failed_row_shape() {
        let row = provision_failed_audit_row("web-fetch", 2, "disk full");
        assert_eq!(row.actor, "egress_proxy");
        assert_eq!(row.action, "egress.secret_hash.provision_failed");
        assert_eq!(row.payload["worker"], "web-fetch");
        assert_eq!(row.payload["pending"], 2);
        assert_eq!(row.payload["error"], "disk full");
    }
}
