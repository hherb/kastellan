//! Dispatch-time egress leak-scanner provisioning (egress slice #3b, #268).
//!
//! Pulled out of the dispatch chokepoint so `tool_host.rs` stays near the
//! 500-LOC cap and so the fail-closed (D1) + audit (D3) decision is testable
//! with a fake [`AuditSink`]. [`compute_provision`] runs **synchronously** (no
//! `.await`) so the `&EgressSidecar` borrow of the worker is released before
//! `worker.call`; [`emit_provision`] then writes the audit rows.
//!
//! **Every secret reference of a call ends in one of three ways, and each
//! leaves a row** (issue 1135; two of them used to be dropped by a
//! `filter_map`, with the call going ahead and nothing written):
//!
//! | The vault says ([`ValueFingerprint`]) | The call | The row |
//! | --- | --- | --- |
//! | `Scannable` | goes ahead once the fingerprint is in the sidecar's file | `egress.secret_hash.provisioned` (when newly added) |
//! | `Unscannable` (length no scan looks for) | goes ahead | `egress.secret_hash.unscannable` |
//! | `Gone` (expired or removed) | **refused** | `egress.secret_hash.provision_failed` |

use std::collections::HashSet;

use kastellan_leak_scan::SecretFingerprint;

use super::audit_sink::AuditSink;
use super::ToolHostError;
use crate::egress::leak_provision::{
    provision_audit_row, provision_failed_audit_row, provision_gone_audit_row,
    unscannable_audit_row, SECRET_GONE,
};
use crate::egress::net_worker::EgressSidecar;
use crate::secrets::{collect_refs_in_params, SecretRef, ValueFingerprint, Vault};

/// A fingerprint the dispatch-time merge actually newly added, paired with the
/// `ref_hash` of the secret reference it came from. `ref_hash` is one-way (safe
/// to audit) and ties the `egress.secret_hash.provisioned` row to the matching
/// `secret.redeemed` rows for the same dispatch.
pub(crate) struct ProvisionedSecret {
    pub(crate) ref_hash: String,
    pub(crate) fp: SecretFingerprint,
}

/// Outcome of attempting dispatch-time provisioning. Computed without `.await`.
pub(crate) enum Provision {
    /// No egress sidecar, or no secret reference in this call — no-op.
    Noop,
    /// The call may go ahead. `added` are the secrets the union gained (one
    /// audit row each — D3). `unscannable` are the `ref_hash`es of secrets the
    /// worker gets and no scan looks for (one audit row each — issue 1135).
    Provisioned {
        added: Vec<ProvisionedSecret>,
        unscannable: Vec<String>,
    },
    /// Write failed for a secret-bearing net worker — caller fails closed (D1).
    Failed { pending: usize, err: String },
    /// The vault no longer held these references (their `ref_hash`es) — caller
    /// fails closed (issue 1135).
    Gone(Vec<String>),
}

/// Decide + perform the file write synchronously. `egress` is the worker's
/// optional sidecar bundle; `req_for_audit` is the pre-substitution params
/// snapshot (so the `secret://` refs are still present). Secrets are
/// fingerprinted via the vault **without exposing plaintext**.
pub(crate) fn compute_provision(
    egress: Option<&EgressSidecar>,
    req_for_audit: &serde_json::Value,
    vault: &Vault,
) -> Provision {
    let Some(egress) = egress else {
        return Provision::Noop;
    };
    decide(
        collect_refs_in_params(req_for_audit),
        |r| vault.fingerprint_outcome(r),
        |fps| egress.provision_dispatch_secrets(fps),
    )
}

/// The decision of [`compute_provision`], over what the vault says of each
/// reference (`fingerprint`) and the write into the sidecar's file (`merge`,
/// which returns the fingerprints the file gained). Split from the vault and the
/// sidecar so every branch is unit-testable without either.
///
/// The order matters:
/// 1. **A reference that is gone refuses the call, before anything is written.**
///    The call's params were filled in before this runs, so the plaintext of a
///    reference that expired in between is already on its way to the worker,
///    and the scanner would not know it.
/// 2. Scannable values are merged into the file; a failed write refuses the call
///    (D1). With none to merge the file is left alone.
/// 3. Only then are the unscannable ones reported: a row that says "this secret
///    went to the worker unwatched" must not be written for a call that was
///    refused.
fn decide(
    refs: Vec<SecretRef>,
    fingerprint: impl Fn(&SecretRef) -> ValueFingerprint,
    merge: impl FnOnce(&[SecretFingerprint]) -> std::io::Result<Vec<SecretFingerprint>>,
) -> Provision {
    if refs.is_empty() {
        return Provision::Noop;
    }
    let mut pairs: Vec<ProvisionedSecret> = Vec::new();
    let mut unscannable: Vec<String> = Vec::new();
    let mut gone: Vec<String> = Vec::new();
    // `refs` holds each reference once (`collect_refs_in_params`), so each list
    // names a reference at most once.
    for r in &refs {
        let ref_hash = r.ref_hash();
        match fingerprint(r) {
            ValueFingerprint::Scannable(fp) => pairs.push(ProvisionedSecret { ref_hash, fp }),
            ValueFingerprint::Unscannable => unscannable.push(ref_hash),
            ValueFingerprint::Gone => gone.push(ref_hash),
        }
    }
    if !gone.is_empty() {
        return Provision::Gone(gone);
    }
    if pairs.is_empty() {
        return Provision::Provisioned { added: Vec::new(), unscannable };
    }
    let fps: Vec<SecretFingerprint> = pairs.iter().map(|p| p.fp.clone()).collect();
    match merge(&fps) {
        Ok(added) => Provision::Provisioned {
            added: select_provisioned_rows(pairs, &added),
            unscannable,
        },
        Err(e) => Provision::Failed {
            pending: fps.len(),
            err: e.to_string(),
        },
    }
}

/// Pure (D3): from the `pairs` we tried to provision and `added` (the subset the
/// merge reported as newly added to the union, dedup'd by sha256), pick exactly
/// one [`ProvisionedSecret`] to audit per newly-added value. Two orthogonal
/// filters in first-seen order: "was this value newly added?" then "is this the
/// first ref carrying it?" — so two refs sharing one secret value emit a single
/// `egress.secret_hash.provisioned` row, and a value already in the file emits
/// none. Split out of [`compute_provision`] so it is unit-testable without a
/// live [`EgressSidecar`].
fn select_provisioned_rows(
    pairs: Vec<ProvisionedSecret>,
    added: &[SecretFingerprint],
) -> Vec<ProvisionedSecret> {
    let added_sha: HashSet<[u8; 32]> = added.iter().map(|f| f.sha256).collect();
    let mut seen: HashSet<[u8; 32]> = HashSet::new();
    pairs
        .into_iter()
        .filter(|p| added_sha.contains(&p.fp.sha256))
        .filter(|p| seen.insert(p.fp.sha256))
        .collect()
}

/// Emit the audit rows for a provisioning outcome and, on failure, return the
/// fail-closed error (D1). Audit inserts are best-effort (logged, not
/// propagated) — consistent with the other dispatch audit rows — but the
/// fail-closed *decision* is hard: `Failed` and `Gone` always return `Err`.
pub(crate) async fn emit_provision(
    sink: &dyn AuditSink,
    tool: &str,
    provision: Provision,
) -> Result<(), ToolHostError> {
    match provision {
        Provision::Noop => Ok(()),
        Provision::Provisioned { added, unscannable } => {
            for ps in &added {
                insert(sink, tool, provision_audit_row(tool, &ps.ref_hash, &ps.fp)).await;
            }
            for ref_hash in &unscannable {
                insert(sink, tool, unscannable_audit_row(tool, ref_hash)).await;
            }
            Ok(())
        }
        Provision::Failed { pending, err } => {
            insert(sink, tool, provision_failed_audit_row(tool, pending, &err)).await;
            Err(ToolHostError::EgressProvisionFailed(err))
        }
        Provision::Gone(ref_hashes) => {
            for ref_hash in &ref_hashes {
                insert(sink, tool, provision_gone_audit_row(tool, ref_hash)).await;
            }
            Err(ToolHostError::EgressProvisionFailed(SECRET_GONE.to_string()))
        }
    }
}

/// Insert one provisioning row; a failed insert is logged and goes no further.
async fn insert(sink: &dyn AuditSink, tool: &str, row: crate::egress::audit::EgressAuditRow) {
    let action = row.action.clone();
    if let Err(error) = sink.insert(row.actor, &row.action, row.payload).await {
        tracing::error!(%tool, %error, %action, "egress provisioning audit insert failed");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use async_trait::async_trait;
    use kastellan_db::DbError;
    use kastellan_leak_scan::fingerprint_value;
    use serde_json::Value;
    use std::sync::Mutex;

    /// Records the (actor, action) of every insert; always succeeds.
    #[derive(Default)]
    struct RecordingSink {
        rows: Mutex<Vec<(String, String)>>,
    }

    #[async_trait]
    impl AuditSink for RecordingSink {
        async fn insert_stored(
            &self,
            actor: &str,
            action: &str,
            _payload: Value,
        ) -> Result<i64, DbError> {
            self.rows
                .lock()
                .unwrap()
                .push((actor.to_string(), action.to_string()));
            Ok(1)
        }
    }

    #[tokio::test]
    async fn noop_emits_nothing_and_is_ok() {
        let sink = RecordingSink::default();
        emit_provision(&sink, "web-fetch", Provision::Noop)
            .await
            .unwrap();
        assert!(sink.rows.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn added_emits_one_provisioned_row_per_fingerprint() {
        let sink = RecordingSink::default();
        let provisioned = vec![
            ProvisionedSecret {
                ref_hash: "aa".into(),
                fp: fingerprint_value(b"secret-value-one").unwrap(),
            },
            ProvisionedSecret {
                ref_hash: "bb".into(),
                fp: fingerprint_value(b"secret-value-two").unwrap(),
            },
        ];
        let provision = Provision::Provisioned { added: provisioned, unscannable: Vec::new() };
        emit_provision(&sink, "web-fetch", provision).await.unwrap();
        let rows = sink.rows.lock().unwrap();
        assert_eq!(rows.len(), 2);
        assert!(rows
            .iter()
            .all(|(_, action)| action == "egress.secret_hash.provisioned"));
    }

    #[tokio::test]
    async fn an_unscannable_secret_leaves_a_row_and_the_call_goes_ahead() {
        // Issue 1135: it used to leave nothing at all.
        let sink = RecordingSink::default();
        let provision = Provision::Provisioned {
            added: vec![pair("aa", b"secret-value-one")],
            unscannable: vec!["bb".into(), "cc".into()],
        };
        emit_provision(&sink, "web-fetch", provision).await.unwrap();
        let actions: Vec<String> =
            sink.rows.lock().unwrap().iter().map(|(_, action)| action.clone()).collect();
        assert_eq!(
            actions,
            [
                "egress.secret_hash.provisioned",
                "egress.secret_hash.unscannable",
                "egress.secret_hash.unscannable",
            ]
        );
    }

    #[tokio::test]
    async fn a_ref_that_is_gone_leaves_a_failure_row_each_and_refuses_the_call() {
        let sink = RecordingSink::default();
        let res =
            emit_provision(&sink, "web-fetch", Provision::Gone(vec!["aa".into(), "bb".into()]))
                .await;
        match res {
            Err(ToolHostError::EgressProvisionFailed(why)) => assert_eq!(why, SECRET_GONE),
            other => panic!("expected the call to be refused, got {other:?}"),
        }
        let rows = sink.rows.lock().unwrap();
        assert_eq!(rows.len(), 2);
        assert!(rows.iter().all(|(_, action)| action == "egress.secret_hash.provision_failed"));
    }

    #[tokio::test]
    async fn failed_emits_a_failure_row_and_returns_err_d1() {
        let sink = RecordingSink::default();
        let res = emit_provision(
            &sink,
            "web-fetch",
            Provision::Failed {
                pending: 1,
                err: "boom".to_string(),
            },
        )
        .await;
        assert!(matches!(res, Err(ToolHostError::EgressProvisionFailed(_))));
        let rows = sink.rows.lock().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].1, "egress.secret_hash.provision_failed");
    }

    fn pair(ref_hash: &str, value: &[u8]) -> ProvisionedSecret {
        ProvisionedSecret {
            ref_hash: ref_hash.into(),
            fp: fingerprint_value(value).unwrap(),
        }
    }

    fn at(tail: &str) -> SecretRef {
        SecretRef::from_raw(format!("secret://{tail}"))
    }

    /// A vault that holds `aaaaaaaa` (scannable), `bbbbbbbb` (a length no scan
    /// looks for) and nothing else.
    fn vault_says(r: &SecretRef) -> ValueFingerprint {
        match r.as_str() {
            "secret://aaaaaaaa" => {
                ValueFingerprint::Scannable(fingerprint_value(b"secret-value-one").unwrap())
            }
            "secret://bbbbbbbb" => ValueFingerprint::Unscannable,
            _ => ValueFingerprint::Gone,
        }
    }

    /// A sidecar file that takes every fingerprint as new.
    fn all_new(fps: &[SecretFingerprint]) -> std::io::Result<Vec<SecretFingerprint>> {
        Ok(fps.to_vec())
    }

    /// A merge that must not be reached.
    fn no_write(_: &[SecretFingerprint]) -> std::io::Result<Vec<SecretFingerprint>> {
        panic!("the sidecar's file was written")
    }

    #[test]
    fn a_call_without_secret_refs_is_a_noop() {
        assert!(matches!(decide(Vec::new(), vault_says, no_write), Provision::Noop));
    }

    #[test]
    fn a_scannable_and_an_unscannable_secret_are_both_accounted_for() {
        let refs = vec![at("aaaaaaaa"), at("bbbbbbbb")];
        match decide(refs, vault_says, all_new) {
            Provision::Provisioned { added, unscannable } => {
                assert_eq!(added.len(), 1);
                assert_eq!(added[0].ref_hash, at("aaaaaaaa").ref_hash());
                assert_eq!(unscannable, [at("bbbbbbbb").ref_hash()]);
            }
            _ => panic!("expected the call to go ahead"),
        }
    }

    #[test]
    fn a_call_with_only_an_unscannable_secret_reports_it_and_writes_no_file() {
        // It was `Noop`: the secret reached the worker and nothing said so.
        match decide(vec![at("bbbbbbbb")], vault_says, no_write) {
            Provision::Provisioned { added, unscannable } => {
                assert!(added.is_empty());
                assert_eq!(unscannable, [at("bbbbbbbb").ref_hash()]);
            }
            _ => panic!("expected the call to go ahead, with the secret reported"),
        }
    }

    #[test]
    fn a_ref_that_is_gone_refuses_the_call_before_anything_is_written() {
        // Beside a scannable one: nothing is merged for a call that is not made.
        let refs = vec![at("aaaaaaaa"), at("cccccccc"), at("bbbbbbbb"), at("dddddddd")];
        match decide(refs, vault_says, no_write) {
            Provision::Gone(ref_hashes) => {
                assert_eq!(ref_hashes, [at("cccccccc").ref_hash(), at("dddddddd").ref_hash()]);
            }
            _ => panic!("expected the call to be refused"),
        }
    }

    #[test]
    fn a_failed_write_refuses_the_call_and_reports_no_unscannable_secret() {
        let refs = vec![at("aaaaaaaa"), at("bbbbbbbb")];
        let disk_full = |_: &[SecretFingerprint]| Err(std::io::Error::other("disk full"));
        match decide(refs, vault_says, disk_full) {
            Provision::Failed { pending, err } => {
                assert_eq!(pending, 1);
                assert_eq!(err, "disk full");
            }
            _ => panic!("expected the call to be refused"),
        }
    }

    #[test]
    fn select_keeps_only_newly_added_values() {
        let a = pair("aa", b"secret-value-one");
        let b = pair("bb", b"secret-value-two");
        // The merge reported only `a`'s fingerprint as newly added (`b` was
        // already in the union from an earlier dispatch on the reused worker).
        let added = vec![fingerprint_value(b"secret-value-one").unwrap()];
        let kept = select_provisioned_rows(vec![a, b], &added);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].ref_hash, "aa");
    }

    #[test]
    fn select_dedups_two_refs_sharing_one_value_to_a_single_row() {
        // Two distinct refs carry the SAME secret value ⇒ identical fingerprint.
        // The merge adds that one value once; D3 audits one row (the first ref).
        let first = pair("aa", b"shared-secret-value");
        let second = pair("bb", b"shared-secret-value");
        assert_eq!(first.fp.sha256, second.fp.sha256, "same value ⇒ same sha256");
        let added = vec![fingerprint_value(b"shared-secret-value").unwrap()];
        let kept = select_provisioned_rows(vec![first, second], &added);
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].ref_hash, "aa", "first ref carrying the value wins");
    }

    #[test]
    fn select_emits_nothing_when_merge_added_nothing() {
        // Every value already present in the file (union didn't grow) ⇒ no rows.
        let a = pair("aa", b"secret-value-one");
        let kept = select_provisioned_rows(vec![a], &[]);
        assert!(kept.is_empty());
    }
}
