//! The posture of a force-routed worker's sidecar: one pure decision that the
//! spawn acts on and the registry asks early.
//!
//! A file of its own because `force_route.rs` is past the line cap; the two
//! steps it joins ([`select_ca_for_allowlist`] and [`mitm_for`]) stay where
//! they were.

use crate::egress::spawn::Mitm;
use crate::egress::upstream_ca::{select_ca_for_allowlist, UpstreamCaMap};

use super::{mitm_for, ENV_UPSTREAM_EXTRA_CA};

/// Pure: the posture of this worker's sidecar, or the words of the refusal.
///
/// The two steps a force-routed spawn takes with the operator's extra trust
/// anchors, as one function: pick the anchor for this worker's allowlist
/// ([`select_ca_for_allowlist`], which refuses a worker that mixes the
/// anchor's origin with other hosts), then decide whether the sidecar
/// intercepts or tunnels ([`mitm_for`], which refuses an anchor for a worker
/// that tunnels). `upstream_cas` is `None` when no anchor is configured.
///
/// One function because two callers must agree: [`spawn_worker_maybe_forced`]
/// acts on the answer, and the registry asks the same question when it is
/// built (`registry_build::spawn_screen`), so that a tool whose every spawn
/// would be refused is not registered in the first place (issue 1124, item 4).
/// Two copies of this rule would let the registry advertise what the spawn
/// refuses, or refuse what the spawn would run.
pub(crate) fn sidecar_posture<'a>(
    upstream_cas: Option<&'a UpstreamCaMap>,
    worker_name: &str,
    allowlist: &[String],
) -> Result<Mitm<'a>, String> {
    let upstream_extra_ca = match upstream_cas {
        None => None,
        // A selection error REFUSES the spawn (#492): dropping the anchor
        // silently would leave the operator believing a self-signed origin is
        // reachable when it is not, and widening trust beyond a single private
        // origin is the hazard the rule exists to prevent.
        Some(map) => select_ca_for_allowlist(map, allowlist).map_err(|e| {
            format!("worker {worker_name:?}: refusing to spawn — {ENV_UPSTREAM_EXTRA_CA}: {e}")
        })?,
    };
    // Workers that do their own end-to-end TLS + can't trust our CA (browser,
    // matrix) → their sidecar transparently tunnels; a tunnel never
    // re-originates TLS, so an anchor there is inert. `mitm_for` refuses that
    // pair here, where the env var and the worker name are both in scope, so
    // the operator is pointed at the config line they actually have to change
    // (`spawn::check_upstream_extra_ca` remains the downstream backstop, but
    // its message names only the path).
    mitm_for(worker_name, upstream_extra_ca)
}
