//! `matrix_boot`'s unit tests. Split out of `matrix_boot.rs` to keep it under the 500-LOC
//! soft cap; `#[path]`-included there, so `super::` is `matrix_boot`.

use super::*;
use crate::audit_sink::Unwritten;
use kastellan_core::worker_stderr::AuditLostWriter;
use kastellan_db::audit::InsertOutcome;

/// The classification #514's fix depends on: a `localhost`-NAME homeserver
/// under force-routing can NEVER succeed (the proxy resolves the name to
/// loopback and range-denies every CONNECT), so it must be FATAL. Were it
/// merely retryable, the new supervisor would spin on it forever —
/// precisely the respawn loop #459's check exists to prevent.
#[test]
fn a_force_routed_localhost_homeserver_is_fatal_not_retryable() {
    let outcome = classify_homeserver("http://localhost:8008", true);
    assert!(matches!(outcome, Some(BootOutcome::Fatal(_))), "{outcome:?}");
}

/// The same URL without force-routing is reachable — the worker resolves
/// localhost itself (dev conduit) — so nothing is refused up front.
#[test]
fn a_localhost_homeserver_without_force_routing_is_not_refused() {
    assert!(classify_homeserver("http://localhost:8008", false).is_none());
}

/// A routable homeserver is never refused up front: an unreachable one is
/// a *transient* condition and belongs to the retry loop, not to this
/// static check.
#[test]
fn a_routable_homeserver_is_not_refused() {
    assert!(classify_homeserver("https://matrix.kastellan.dev", true).is_none());
}

/// Issue 1124, item 8: a micro-VM image that holds another worker than this
/// host's does not mend by trying again, so it ends the boot. An image that
/// could not be compared does not.
#[test]
fn a_micro_vm_image_of_another_build_is_fatal_and_an_unchecked_one_is_not() {
    use kastellan_core::workers::rootfs_freshness::Verdict;
    let refused = Verdict::Refused { detail: "the image holds another worker".to_string() };
    match classify_vm_image(Ok(Some(refused))) {
        Some(BootOutcome::Fatal(e)) => {
            assert_eq!(e.to_string(), "the image holds another worker");
        }
        other => panic!("expected a fatal outcome, got {other:?}"),
    }
    let unchecked = Verdict::Unchecked { why: "no debugfs".to_string() };
    assert!(classify_vm_image(Ok(Some(unchecked))).is_none());
    // The reader gave no answer: nothing is known, and it may pass. Tried
    // again, never fatal (a slow disk at boot must not turn the channel off
    // for the life of the daemon), and never started meanwhile.
    let unanswered = Verdict::Unanswered { detail: "debugfs did not finish".to_string() };
    match classify_vm_image(Ok(Some(unanswered))) {
        Some(BootOutcome::Retry(e)) => assert_eq!(e.to_string(), "debugfs did not finish"),
        other => panic!("expected a retry, got {other:?}"),
    }
    assert!(classify_vm_image(Ok(Some(Verdict::Fresh))).is_none());
    // Not in a micro-VM: nothing was asked.
    assert!(classify_vm_image(Ok(None)).is_none());
}

/// The check runs on a blocking thread. If that thread did not finish, the
/// image is neither known good nor known bad: the boot is tried again, and the
/// worker is not started on an image nobody looked at.
#[test]
fn a_micro_vm_image_check_that_did_not_finish_is_retried() {
    use kastellan_core::workers::rootfs_freshness::Verdict;
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    // A task that is cancelled before it answers gives the same kind of error
    // as one that panicked, without a panic message in the test's output.
    let join_err = rt.block_on(async {
        let asked = tokio::spawn(std::future::pending::<Option<Verdict>>());
        asked.abort();
        asked.await.expect_err("an aborted task does not answer")
    });
    match classify_vm_image(Err(join_err)) {
        Some(BootOutcome::Retry(e)) => {
            assert!(e.to_string().contains("micro-VM image did not finish"), "{e}");
        }
        other => panic!("expected a retry, got {other:?}"),
    }
}

/// #789's twin: the reply-undelivered sink returns at once against a
/// Postgres that never answers — it is called on the driver's thread.
#[test]
fn the_reply_undelivered_sink_does_not_hold_the_driver_thread() {
    use crate::audit_sink::test_support::{
        assert_insert_attempted, assert_returns_at_once, stalled_pool,
    };
    use kastellan_core::channel::{
        ChannelId, ConversationId, OutgoingMessage, PeerId, UndeliveredReason, UndeliveredReply,
    };
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let (pool, listener) = rt.block_on(async { stalled_pool() });
    static LEDGER: crate::audit_sink::Ledger = crate::audit_sink::Ledger::new(crate::audit_sink::Bounds { queued: 8, connections: 8 });
    let sink = reply_undelivered_audit_sink(
        std::sync::Arc::new(crate::audit_sink::SinkWriter::with_ledger(
            &LEDGER,
            pool,
            rt.handle().clone(),
            crate::audit_sink::SinkChannel::Matrix,
        )),
        |_, _| {},
    );
    let out = OutgoingMessage {
        channel: ChannelId("matrix".into()),
        peer: PeerId("@me:srv".into()),
        conversation: ConversationId("!room:srv".into()),
        body: "b".into(),
    };
    assert_returns_at_once("the Matrix reply-undelivered sink", || {
        sink(UndeliveredReply::of(&out, UndeliveredReason::GaveUp, time::OffsetDateTime::now_utc()))
    });
    assert_insert_attempted("the Matrix reply-undelivered sink", &listener);
    // #792: the sink holds its lease until the driver drops it, so the
    // shutdown drain waits for the driver that owns it.
    assert_eq!(LEDGER.snapshot().sinks_live, 1, "the Matrix reply-undelivered sink holds a lease");
    drop(sink);
    assert_eq!(LEDGER.snapshot().sinks_live, 0, "and gives it back when dropped");
}

static MATRIX_SAID: std::sync::Mutex<Vec<(AuditLostWriter, String)>> =
    std::sync::Mutex::new(Vec::new());

/// #799: the Matrix sink's failure closure reaches the reporter, as the
/// MATRIX writer, naming the conversation and the reason.
#[test]
fn the_matrix_sink_reports_a_row_it_could_not_write() {
    use kastellan_core::channel::{
        ChannelId, ConversationId, OutgoingMessage, PeerId, UndeliveredReason, UndeliveredReply,
    };
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let (pool, _listener) = rt.block_on(async { crate::audit_sink::test_support::stalled_pool() });
    static LEDGER: crate::audit_sink::Ledger =
        crate::audit_sink::Ledger::new(crate::audit_sink::Bounds { queued: 0, connections: 1 });
    let sink = reply_undelivered_audit_sink(
        std::sync::Arc::new(crate::audit_sink::SinkWriter::with_ledger(
            &LEDGER,
            pool,
            rt.handle().clone(),
            crate::audit_sink::SinkChannel::Matrix,
        )),
        |w, line| MATRIX_SAID.lock().unwrap().push((w, line.to_string())),
    );
    let out = OutgoingMessage {
        channel: ChannelId("matrix".into()),
        peer: PeerId("@me:srv".into()),
        conversation: ConversationId("!shed-me:srv".into()),
        body: "b".into(),
    };
    sink(UndeliveredReply::of(&out, UndeliveredReason::QueueFull, time::OffsetDateTime::now_utc()));
    let said = MATRIX_SAID.lock().unwrap();
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(said[0].0, AuditLostWriter::Matrix);
    assert!(
        said[0].1.contains("!shed-me:srv") && said[0].1.contains("queue_full"),
        "{said:?}"
    );
}

/// #798: a conversation id is bounded where it is quoted.
#[test]
fn a_hostile_conversation_id_is_capped_in_the_lost_row_line() {
    let long = "!".repeat(10_000);
    let line = format_reply_row_lost(&long, "gave_up", &Unwritten::failed_insert(InsertOutcome::NotWritten, "x"));
    assert!(line.len() < 1_000, "{} bytes", line.len());
}

/// #792: a reply row that was not written says which reply's drop it
/// belonged to, and why it was not written.
#[test]
fn a_lost_reply_row_names_its_conversation_reason_and_cause() {
    let refused = Unwritten::failed_insert(InsertOutcome::NotWritten, "read-only");
    let line = format_reply_row_lost("!room:srv", "gave_up", &refused);
    assert_eq!(
        line,
        "channel.reply_undelivered row for a reply to conversation \"!room:srv\" (gave_up) not \
         written: postgres query failed: read-only; row 1 of this burst. The dropped \
         reply's [worker-refusal] line stands"
    );
    // #858: a row whose insert lost its connection may be in the table.
    let unknown = Unwritten::failed_insert(InsertOutcome::Unknown, "reset");
    assert!(format_reply_row_lost("!room:srv", "gave_up", &unknown)
        .contains("(gave_up) may not have been written: "));
}

/// #802: the sink `attempt` builds takes a *starting* lease — not waited for,
/// no loss — that becomes a live lease of a driver that audits on exit once
/// started.
#[test]
fn attempt_s_sink_starts_as_starting_and_audits_on_exit_once_started() {
    use crate::audit_sink::{Bounds, InFlight, Ledger};
    static LEDGER: Ledger = Ledger::new(Bounds { queued: 8, connections: 0 });
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let (pool, _listener) = rt.block_on(async { crate::audit_sink::test_support::stalled_pool() });
    let (sink, starting) = driver_sinks(&LEDGER, pool, rt.handle().clone(), |_, _| {});
    assert_eq!(LEDGER.snapshot(), InFlight { starting: 1, ..InFlight::default() });
    starting.started();
    assert_eq!(
        LEDGER.snapshot(),
        InFlight { sinks_live: 1, auditing_live: 1, ..InFlight::default() }
    );
    drop(sink);
    assert_eq!(LEDGER.snapshot(), InFlight::default());
}

/// #802: the row `attempt`'s sink spawns is named for the shutdown line by
/// its conversation, quoted, and its reason. No connection is ever free, so
/// the row stays pending — and named — for as long as the test reads it.
#[test]
fn attempt_s_sink_names_its_pending_row() {
    use crate::audit_sink::{Bounds, Ledger};
    use kastellan_core::channel::{
        ChannelId, ConversationId, OutgoingMessage, PeerId, UndeliveredReason, UndeliveredReply,
    };
    static LEDGER: Ledger = Ledger::new(Bounds { queued: 8, connections: 0 });
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let (pool, _listener) = rt.block_on(async { crate::audit_sink::test_support::stalled_pool() });
    let (audit, _starting) = driver_sinks(&LEDGER, pool, rt.handle().clone(), |_, _| {});
    let sink = audit.reply_undelivered.expect("the reply-undelivered hook");
    let out = OutgoingMessage {
        channel: ChannelId("matrix".into()),
        peer: PeerId("@me:srv".into()),
        conversation: ConversationId("!room:srv".into()),
        body: "b".into(),
    };
    sink(UndeliveredReply::of(&out, UndeliveredReason::GaveUp, time::OffsetDateTime::now_utc()));
    assert_eq!(
        LEDGER.named_pending(),
        [r#"matrix reply to conversation "!room:srv" (gave_up)"#]
    );
}

/// #802: only a login that came up starts the sink's lease. A failed, a
/// cancelled or panicked, and a timed-out login leave it *starting* — the
/// timed-out one being the abandoned bring-up whose lease made a shutdown
/// after it wait and report a loss.
#[test]
fn only_a_login_that_came_up_starts_the_sink_s_lease() {
    use crate::audit_sink::{Bounds, InFlight, Ledger};
    static LEDGER: Ledger = Ledger::new(Bounds { queued: 8, connections: 0 });
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let (pool, _listener) = rt.block_on(async { crate::audit_sink::test_support::stalled_pool() });
    let mut sinks = Vec::new();
    let mut sink = || {
        let (s, starting) = driver_sinks(&LEDGER, pool.clone(), rt.handle().clone(), |_, _| {});
        sinks.push(s);
        starting
    };

    let failed = login_outcome::<u8>(Ok(Ok(Err(anyhow::anyhow!("login refused")))), sink());
    assert!(matches!(failed, Err(BootOutcome::Retry(_))));
    let cancelled = {
        let task = rt.spawn(std::future::pending::<anyhow::Result<u8>>());
        task.abort();
        rt.block_on(task).expect_err("aborted")
    };
    assert!(matches!(login_outcome::<u8>(Ok(Err(cancelled)), sink()), Err(BootOutcome::Retry(_))));
    let elapsed = rt
        .block_on(async {
            tokio::time::timeout(std::time::Duration::ZERO, std::future::pending::<()>()).await
        })
        .expect_err("timed out");
    assert!(matches!(login_outcome::<u8>(Err(elapsed), sink()), Err(BootOutcome::Retry(_))));
    assert_eq!(LEDGER.snapshot(), InFlight { starting: 3, ..InFlight::default() }, "none started");

    assert!(matches!(login_outcome(Ok(Ok(Ok(7u8))), sink()), Ok(7)));
    assert_eq!(
        LEDGER.snapshot(),
        InFlight { starting: 3, sinks_live: 1, auditing_live: 1, ..InFlight::default() },
        "the one that came up did"
    );
    drop(sinks);
}

/// The row the Matrix driver's sink writes: the bus's actor, the
/// reply-undelivered action, and a payload that names the reason but
/// never carries the reply body (#782). A recording sink in the driver
/// tests sees only what the driver passed; this pins what is stored.
#[test]
fn the_reply_undelivered_row_is_the_bus_s_shape_without_the_body() {
    use kastellan_core::channel::{
        ChannelId, ConversationId, OutgoingMessage, PeerId, UndeliveredReason, UndeliveredReply,
    };
    let out = OutgoingMessage {
        channel: ChannelId("matrix".into()),
        peer: PeerId("@me:srv".into()),
        conversation: ConversationId("!room:srv".into()),
        body: "SECRET-BODY".into(),
    };
    let at = time::macros::datetime!(2026-09-30 12:34:56 UTC);
    let reply = UndeliveredReply::of(&out, UndeliveredReason::QueueFull, at);
    let (actor, action, payload) = reply_undelivered_row(&reply);
    assert_eq!(actor, "channel");
    assert_eq!(action, "channel.reply_undelivered");
    assert_eq!(
        payload,
        serde_json::json!({
            "channel": "matrix",
            "peer": "@me:srv",
            "reason": "queue_full",
            "observed_at": "2026-09-30T12:34:56Z",
        })
    );
    assert!(!payload.to_string().contains("SECRET-BODY"));
}

// ----- #826: the inbound-dropped hook -----

/// #826: `attempt`'s driver gets its inbound-dropped hook on the same ONE
/// writer as the others — one lease, so
/// the shutdown drain waits for the driver once — and the inbound-dropped
/// row is named for the shutdown line by its count. No connection is ever
/// free, so the row stays pending, and named, while the test reads it.
#[test]
fn attempt_s_inbound_dropped_hook_shares_the_lease_and_names_its_row() {
    use crate::audit_sink::{Bounds, InFlight, Ledger};
    use kastellan_core::channel::polled_driver::{InboundDropStage, InboundDropped};
    use kastellan_core::channel::ChannelId;
    static LEDGER: Ledger = Ledger::new(Bounds { queued: 8, connections: 0 });
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let (pool, _listener) = rt.block_on(async { crate::audit_sink::test_support::stalled_pool() });
    let (audit, starting) = driver_sinks(&LEDGER, pool, rt.handle().clone(), |_, _| {});
    starting.started();
    assert_eq!(
        LEDGER.snapshot(),
        InFlight { sinks_live: 1, auditing_live: 1, ..InFlight::default() },
        "three hooks, one lease"
    );
    let hook = audit.inbound_dropped.as_ref().expect("the inbound-dropped hook");
    let channel = ChannelId("matrix".into());
    crate::audit_sink::test_support::assert_returns_at_once("the Matrix inbound-dropped sink", || {
        let dropped = std::num::NonZeroUsize::new(3).unwrap();
        let stage = InboundDropStage::Polled;
        hook(InboundDropped { channel: &channel, stage, dropped, observed_at: time::OffsetDateTime::now_utc() })
    });
    assert_eq!(LEDGER.named_pending(), ["matrix inbound messages dropped (3)"]);
    drop(audit);
    assert_eq!(LEDGER.snapshot().sinks_live, 0, "and gives the lease back when dropped");
}

/// #836: `attempt`'s driver also gets the undecodable hook, on the SAME
/// writer — still one lease — and its row is named for the shutdown line.
#[test]
fn attempt_s_undecodable_hook_shares_the_lease_and_names_its_row() {
    use crate::audit_sink::{Bounds, InFlight, Ledger};
    use kastellan_core::channel::polled_driver::{InboundUndecodable, UndecodablePart};
    use kastellan_core::channel::ChannelId;
    static LEDGER: Ledger = Ledger::new(Bounds { queued: 8, connections: 0 });
    let rt = tokio::runtime::Runtime::new().expect("a runtime");
    let (pool, _listener) = rt.block_on(async { crate::audit_sink::test_support::stalled_pool() });
    let (audit, starting) = driver_sinks(&LEDGER, pool, rt.handle().clone(), |_, _| {});
    starting.started();
    assert_eq!(
        LEDGER.snapshot(),
        InFlight { sinks_live: 1, auditing_live: 1, ..InFlight::default() },
        "three hooks, one lease"
    );
    let hook = audit.inbound_undecodable.as_ref().expect("the undecodable hook");
    let channel = ChannelId("matrix".into());
    let part = UndecodablePart::Batch;
    hook(InboundUndecodable { channel: &channel, part, observed_at: time::OffsetDateTime::now_utc() });
    assert_eq!(LEDGER.named_pending(), ["matrix inbound batch lost undecodable"]);
    drop(audit);
    assert_eq!(LEDGER.snapshot().sinks_live, 0, "and gives the lease back when dropped");
}
