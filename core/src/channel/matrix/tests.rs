use super::*;
// Internal helpers not part of the public surface (so not re-exported by the
// parent) are imported from their sibling modules directly.
use super::config::parse_daemon_spawn_config;
use super::policy::matrix_vm_password_path;
use crate::channel::polled_driver::WorkerHeld;
use crate::channel::{ConversationId, PeerId};
use kastellan_sandbox::{Net, Profile};

#[test]
fn parse_matrix_poll_decodes_wire_events() {
    let v = serde_json::json!({"events": [
        {"peer": "@me:srv", "conversation": "!room:srv", "body": "hi"}
    ]});
    let batch = parse_matrix_poll(v).unwrap();
    assert_eq!(batch.undecodable, None, "every event decoded");
    let evs = batch.events;
    assert_eq!(evs.len(), 1);
    assert_eq!(evs[0].peer, "@me:srv");
    assert_eq!(evs[0].conversation, "!room:srv");
    assert_eq!(evs[0].body, "hi");
    assert!(parse_matrix_poll(serde_json::json!("garbage")).is_err());
}

/// #852: Matrix does not redeliver, so one event the core cannot read must
/// not take its batch with it. The good events come back in order; the bad
/// ones are counted, with the first one's error.
#[test]
fn parse_matrix_poll_decodes_events_one_at_a_time() {
    let ok = |body: &str| serde_json::json!({"peer": "@me:srv", "conversation": "!room:srv", "body": body});
    let v = serde_json::json!({"events": [
        ok("first"),
        {"peer": 42, "conversation": "!room:srv", "body": "bad peer"},
        ok("second"),
        {"conversation": "!room:srv"},
        ok("third"),
    ]});
    let batch = parse_matrix_poll(v).unwrap();
    let bodies: Vec<&str> = batch.events.iter().map(|e| e.body.as_str()).collect();
    assert_eq!(bodies, ["first", "second", "third"]);
    let u = batch.undecodable.expect("two did not decode");
    assert_eq!(u.count.get(), 2);
    // The first bad one, by its index in the result — not the last.
    assert!(u.first_error.starts_with("decode poll event at index 1: invalid type: integer `42`"), "{}", u.first_error);
}

/// #852: only a result whose envelope does not decode — no `events` array —
/// fails as a whole.
#[test]
fn parse_matrix_poll_fails_whole_only_on_its_envelope() {
    for v in [serde_json::json!({}), serde_json::json!({"events": "nope"}), serde_json::json!([1])] {
        let e = parse_matrix_poll(v.clone()).expect_err("no events array");
        assert!(e.to_string().starts_with("decode poll result:"), "{v}: {e}");
    }
    let empty = parse_matrix_poll(serde_json::json!({"events": []})).unwrap();
    assert_eq!(empty, crate::channel::polled_driver::PolledBatch::whole(vec![]), "POSITIVE CONTROL");
}

/// #852: the decoder reads its own envelope, not the worker's `PollResult`
/// type, so the two must not drift: what the worker serializes decodes whole.
#[test]
fn parse_matrix_poll_reads_what_the_worker_writes() {
    use kastellan_matrix_wire::{Event, PollResult};
    let ev = |body: &str| Event { conversation: "!r:srv".into(), peer: "@p:srv".into(), body: body.into() };
    let wire = PollResult { events: vec![ev("a"), ev("b")] };
    let batch = parse_matrix_poll(serde_json::to_value(wire).unwrap()).unwrap();
    assert_eq!(batch.undecodable, None);
    assert_eq!(batch.events.iter().map(|e| e.body.as_str()).collect::<Vec<_>>(), ["a", "b"]);
}

/// #835: `parse_matrix_drain` maps the worker's wire type onto `WorkerHeld`
/// field-for-field, and a non-drain answer is an error (an unknown count),
/// never zero. The wire spelling itself is pinned in matrix-wire
/// (`drain_result_wire_shape_is_pinned`).
#[test]
fn parse_matrix_drain_decodes_the_worker_wire_type() {
    let wire = kastellan_matrix_wire::DrainResult { discarded: 4, interrupted: true };
    let held = parse_matrix_drain(serde_json::to_value(wire).unwrap()).unwrap();
    assert_eq!(held, WorkerHeld { discarded: 4, interrupted: true });
    assert!(parse_matrix_drain(serde_json::json!({"events": []})).is_err());
}

/// #835: the live worker queues events between polls, so Matrix's spec must
/// name the drain — without it, what the worker held dies uncounted.
#[test]
fn the_matrix_spec_drains_its_worker_on_exit() {
    let drain = MATRIX_POLLED_SPEC.drain.expect("Matrix names a drain method");
    assert_eq!(drain.method, "matrix.drain");
}

#[test]
fn encode_matrix_send_matches_the_wire_shape() {
    let msg = OutgoingMessage {
        channel: ChannelId("matrix".into()),
        peer: PeerId(String::new()),
        conversation: ConversationId("!room:srv".into()),
        body: "pong".into(),
    };
    assert_eq!(
        encode_matrix_send(&msg),
        serde_json::json!({"conversation": "!room:srv", "body": "pong"})
    );
}

#[test]
fn host_from_url_strips_scheme_path_and_port() {
    assert_eq!(host_from_url("https://matrix.kastellan.dev").unwrap(), "matrix.kastellan.dev");
    assert_eq!(host_from_url("https://matrix.example.org:8448/").unwrap(), "matrix.example.org");
    assert_eq!(host_from_url("http://127.0.0.1:6167").unwrap(), "127.0.0.1");
    assert_eq!(host_from_url("matrix.bare.host").unwrap(), "matrix.bare.host");
    // IPv6 literals: strip brackets + port.
    assert_eq!(host_from_url("https://[::1]:8448").unwrap(), "::1");
    assert_eq!(host_from_url("http://[2001:db8::1]/_matrix").unwrap(), "2001:db8::1");
    assert!(host_from_url("https://").is_err());
}

#[test]
fn host_port_from_url_extracts_port_and_scheme_defaults() {
    // Scheme defaults when no explicit port.
    assert_eq!(host_port_from_url("https://matrix.kastellan.dev").unwrap(), ("matrix.kastellan.dev".into(), 443));
    assert_eq!(host_port_from_url("http://127.0.0.1").unwrap(), ("127.0.0.1".into(), 80));
    assert_eq!(host_port_from_url("matrix.bare.host").unwrap(), ("matrix.bare.host".into(), 443));
    // Explicit port wins over the scheme default — the self-hosted-on-8448 case.
    assert_eq!(host_port_from_url("https://matrix.example.org:8448/").unwrap(), ("matrix.example.org".into(), 8448));
    assert_eq!(host_port_from_url("http://127.0.0.1:6167").unwrap(), ("127.0.0.1".into(), 6167));
    // IPv6 literals, with and without an explicit port.
    assert_eq!(host_port_from_url("https://[::1]:8448").unwrap(), ("::1".into(), 8448));
    assert_eq!(host_port_from_url("http://[2001:db8::1]/_matrix").unwrap(), ("2001:db8::1".into(), 80));
    // Malformed: empty host, non-numeric port.
    assert!(host_port_from_url("https://").is_err());
    assert!(host_port_from_url("https://h:notaport").is_err());
}

fn daemon_get(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
    let map: std::collections::HashMap<String, String> =
        pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    move |k: &str| map.get(k).cloned()
}

#[test]
fn daemon_cfg_none_when_required_unset() {
    let exe = std::path::Path::new("/exe");
    let st = std::path::Path::new("/st");
    // Nothing set.
    assert!(parse_daemon_spawn_config(daemon_get(&[]), Some(exe), Some(st)).is_none());
    // Homeserver set but user missing.
    let g = daemon_get(&[("KASTELLAN_MATRIX_HOMESERVER_URL", "https://m")]);
    assert!(parse_daemon_spawn_config(g, Some(exe), Some(st)).is_none());
}

#[test]
fn daemon_cfg_defaults_worker_bin_and_store_and_sandbox_on() {
    let g = daemon_get(&[
        ("KASTELLAN_MATRIX_HOMESERVER_URL", "https://m"),
        ("KASTELLAN_MATRIX_USER", "@b:m"),
    ]);
    let c = parse_daemon_spawn_config(
        g,
        Some(std::path::Path::new("/exe")),
        Some(std::path::Path::new("/st/matrix/store")),
    )
    .expect("config");
    assert_eq!(c.worker_bin, PathBuf::from("/exe/kastellan-worker-matrix"));
    assert_eq!(c.store_dir, PathBuf::from("/st/matrix/store"));
    assert!(c.enforce_sandbox, "sandbox must default ON");
    assert!(c.password.is_none(), "daemon relies on persisted session");
}

#[test]
fn daemon_cfg_enforce_sandbox_off_only_for_explicit_falsey() {
    let mk = |val: &str| {
        daemon_get(&[
            ("KASTELLAN_MATRIX_HOMESERVER_URL", "https://m"),
            ("KASTELLAN_MATRIX_USER", "@b:m"),
            ("KASTELLAN_MATRIX_ENFORCE_SANDBOX", val),
        ])
    };
    let exe = std::path::Path::new("/e");
    let st = std::path::Path::new("/s");
    assert!(!parse_daemon_spawn_config(mk("0"), Some(exe), Some(st)).unwrap().enforce_sandbox);
    assert!(!parse_daemon_spawn_config(mk("false"), Some(exe), Some(st)).unwrap().enforce_sandbox);
    assert!(!parse_daemon_spawn_config(mk("FALSE"), Some(exe), Some(st)).unwrap().enforce_sandbox);
    assert!(parse_daemon_spawn_config(mk("1"), Some(exe), Some(st)).unwrap().enforce_sandbox);
}

#[test]
fn daemon_cfg_env_overrides_worker_bin_and_store() {
    let g = daemon_get(&[
        ("KASTELLAN_MATRIX_HOMESERVER_URL", "https://m"),
        ("KASTELLAN_MATRIX_USER", "@b:m"),
        ("KASTELLAN_MATRIX_WORKER_BIN", "/opt/w"),
        ("KASTELLAN_MATRIX_STORE", "/data/store"),
    ]);
    // No exe_dir / default_store needed when both are overridden.
    let c = parse_daemon_spawn_config(g, None, None).expect("config");
    assert_eq!(c.worker_bin, PathBuf::from("/opt/w"));
    assert_eq!(c.store_dir, PathBuf::from("/data/store"));
}

#[test]
fn parse_daemon_config_defaults_use_microvm_false_and_password_none() {
    let g = daemon_get(&[
        ("KASTELLAN_MATRIX_HOMESERVER_URL", "https://matrix.kastellan.dev"),
        ("KASTELLAN_MATRIX_USER", "@kastellan:kastellan.dev"),
        ("KASTELLAN_MATRIX_STORE", "/state/matrix/store"),
        ("KASTELLAN_MATRIX_WORKER_BIN", "/bin/kastellan-worker-matrix"),
    ]);
    let cfg = parse_daemon_spawn_config(g, None, None).unwrap();
    assert!(!cfg.use_microvm);
    assert_eq!(cfg.password, None);
}

#[test]
fn parse_daemon_config_reads_use_microvm_and_password() {
    let g = daemon_get(&[
        ("KASTELLAN_MATRIX_HOMESERVER_URL", "https://matrix.kastellan.dev"),
        ("KASTELLAN_MATRIX_USER", "@kastellan:kastellan.dev"),
        ("KASTELLAN_MATRIX_STORE", "/state/matrix/store"),
        ("KASTELLAN_MATRIX_WORKER_BIN", "/bin/kastellan-worker-matrix"),
        ("KASTELLAN_MATRIX_USE_MICROVM", "1"),
        ("KASTELLAN_MATRIX_PASSWORD", "s3cret"),
    ]);
    let cfg = parse_daemon_spawn_config(g, None, None).unwrap();
    assert!(cfg.use_microvm);
    assert_eq!(cfg.password.as_deref(), Some("s3cret"));
}

#[test]
fn policy_builder_shape() {
    let p = build_matrix_policy(
        PathBuf::from("/opt/kastellan/kastellan-worker-matrix"),
        "matrix.example.org",
        443,
        PathBuf::from("/var/lib/kastellan/matrix/store"),
        Some(PathBuf::from("/run/egress.sock")),
        Some(PathBuf::from("/run/ca.pem")),
    );
    assert!(matches!(p.net, Net::Allowlist(ref v) if v == &["matrix.example.org:443"]));
    assert!(matches!(p.profile, Profile::WorkerMatrixClient));
    assert_eq!(p.fs_write, vec![PathBuf::from("/var/lib/kastellan/matrix/store")]);
    assert!(p.fs_read.contains(&PathBuf::from("/run/ca.pem")));
    assert!(p.fs_read.contains(&PathBuf::from("/etc/resolv.conf")));
    // System CA trust store must be bound regardless of force-routing —
    // matrix-sdk 0.18 validates homeserver TLS against it (transparent tunnel,
    // not MITM), so its absence fails the client build at startup.
    assert!(p.fs_read.contains(&PathBuf::from("/etc/ssl/certs")));
    assert_eq!(p.proxy_uds, Some(PathBuf::from("/run/egress.sock")));
}

#[test]
fn parse_peers_csv_trims_and_drops_empties() {
    assert!(parse_peers_csv("").is_empty());
    assert!(parse_peers_csv("  , ,, ").is_empty());
    assert_eq!(
        parse_peers_csv(" @a:s , @b:s ,, @c:s "),
        vec![PeerId("@a:s".into()), PeerId("@b:s".into()), PeerId("@c:s".into())]
    );
}

#[test]
fn policy_builder_omits_ca_when_not_force_routed() {
    let p = build_matrix_policy(
        PathBuf::from("/opt/k/kastellan-worker-matrix"),
        "m.example.org",
        443,
        PathBuf::from("/store"),
        None,
        None,
    );
    assert!(p.proxy_uds.is_none());
    assert!(!p.fs_read.iter().any(|x| x.to_string_lossy().contains("ca.pem")));
}

#[test]
fn vm_password_path_is_pid_scoped_under_tmp_anchor() {
    let p = matrix_vm_password_path(4242);
    assert_eq!(
        p,
        std::path::PathBuf::from("/tmp/kastellan-matrix-4242/.login-password")
    );
    // Must sit under the /tmp share anchor so the FC backend RO-shares it.
    assert!(p.starts_with("/tmp/"));
}

#[test]
fn vm_policy_has_persistent_store_at_data_and_microvm_env() {
    let store_image = std::path::PathBuf::from("/var/lib/kastellan/microvm/matrix-state.ext4");
    let p = super::build_matrix_vm_policy(
        "matrix.kastellan.dev",
        443,
        "/var/lib/kastellan/microvm".to_string(),
        store_image.clone(),
    );
    // Baked-in binary + CA ⇒ nothing to RO-share.
    assert!(p.fs_read.is_empty());
    assert!(p.fs_write.is_empty());
    assert_eq!(p.mem_mb, 512);
    assert_eq!(p.cpu_ms, 0);
    assert!(matches!(p.profile, Profile::WorkerMatrixClient));
    assert!(matches!(p.net, Net::Allowlist(ref v) if v == &["matrix.kastellan.dev:443"]));
    assert!(p.proxy_uds.is_none()); // force-routing sets this at spawn
    // Persistent store rides an ext4 image mounted at /data (survives respawn).
    let ps = p.persistent_store.expect("persistent_store set in VM mode");
    assert_eq!(ps.host_backing, store_image);
    assert_eq!(ps.guest_mount, std::path::PathBuf::from("/data"));
    assert_eq!(ps.size_mib, 256);
    // Backend boots the matrix rootfs from the shared image dir.
    assert!(p.env.iter().any(|(k, v)| k == "KASTELLAN_MICROVM_DIR"
        && v == "/var/lib/kastellan/microvm"));
    assert!(p.env.iter().any(|(k, v)| k == "KASTELLAN_MICROVM_ROOTFS"
        && v == "matrix.ext4"));
}

/// #846, #836: the hooks a caller hands `spawn_matrix_worker` reach the driver
/// (and, for `inbound_dropped`, the bus-side receiver it hands a clone to). A
/// conversion that dropped any would leave Matrix's rows unwritten with
/// nothing else failing.
#[test]
fn matrix_driver_audit_hands_every_hook_to_the_driver() {
    use crate::channel::polled_driver::{InboundDropped, InboundUndecodable};
    use crate::channel::UndeliveredReply;
    let inbound: InboundDroppedAudit = Arc::new(|_: InboundDropped<'_>| {});
    let audit = MatrixDriverAudit {
        reply_undelivered: Some(Box::new(|_: UndeliveredReply<'_>| {})),
        inbound_dropped: Some(inbound.clone()),
        inbound_undecodable: Some(Box::new(|_: InboundUndecodable<'_>| {})),
    }
    .into_driver_audit();
    assert!(audit.reply_undelivered.is_some(), "the reply hook reaches the driver");
    assert!(audit.inbound_undecodable.is_some(), "the undecodable hook reaches the driver");
    assert!(
        audit.inbound_dropped.as_ref().is_some_and(|h| Arc::ptr_eq(h, &inbound)),
        "the inbound-dropped hook reaches the driver, the same one"
    );
    assert!(audit.ack_only.is_none(), "Matrix has no ack cursor");
}

/// Issue 1124, item 8: what is compared before the Matrix worker starts in a
/// micro-VM. The image is the one the VM policy names, the worker inside it is
/// the program the VM runs, and the host's copy is beside the daemon.
#[cfg(target_os = "linux")]
#[test]
fn the_vm_image_question_names_the_image_a_spawn_boots_and_the_copy_beside_the_daemon() {
    use crate::workers::rootfs_freshness::BakedWorker;
    let cfg = |vm: &'static str| {
        parse_daemon_spawn_config(
            daemon_get(&[
                ("KASTELLAN_MATRIX_HOMESERVER_URL", "https://m"),
                ("KASTELLAN_MATRIX_USER", "@b:m"),
                ("KASTELLAN_MATRIX_USE_MICROVM", vm),
                // The host sandbox's binary: no image is built from it, and
                // the question below is not given it.
                ("KASTELLAN_MATRIX_WORKER_BIN", "/opt/other/worker"),
            ]),
            Some(std::path::Path::new("/exe")),
            Some(std::path::Path::new("/st/matrix/store")),
        )
        .expect("config")
    };
    let exe_dir = Some(std::path::Path::new("/exe"));
    let asked =
        vm_baked_worker(cfg("1").use_microvm, "/srv/images".to_string(), exe_dir, &|_| false);
    assert_eq!(
        asked,
        Some(BakedWorker {
            image: PathBuf::from("/srv/images/matrix.ext4"),
            in_image: "/usr/local/bin/kastellan-worker-matrix".to_string(),
            host_copy: Some(PathBuf::from("/exe/kastellan-worker-matrix")),
        })
    );
    // The image is the one the VM policy boots.
    let policy =
        build_matrix_vm_policy("m", 443, "/srv/images".to_string(), PathBuf::from("/s.ext4"));
    assert_eq!(
        kastellan_sandbox::linux_firecracker::resolve_image(&policy.env).rootfs_path,
        asked.unwrap().image
    );
    // In the host sandbox there is no image to ask about.
    assert_eq!(
        vm_baked_worker(cfg("0").use_microvm, "/srv/images".to_string(), exe_dir, &|_| false),
        None
    );
}
