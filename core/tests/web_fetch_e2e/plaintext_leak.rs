//! The whole path of issue 1124, item 2, with nothing stubbed: a vault secret
//! named in a call's params → `dispatch` writes its fingerprint into the
//! sidecar's file → the worker sends it over plain `http` to a declared local
//! endpoint → the sidecar ends the connection before the request is forwarded,
//! and `audit_log` says so.
//!
//! The proxy's own tests cover the relay (split secrets, responses, a worker
//! whose TLS is left alone). What only this one can show is that the pieces
//! meet: that the file `dispatch` writes is the one the sidecar reads on the
//! branch that terminates no TLS.

use std::time::{Duration, Instant};

use super::*;

const SECRET: &str = "sk-plain-http-e2e-secret-0001";
const REF_HEX: &str = "5ec2e701";

#[test]
fn a_secret_in_a_plain_http_request_is_stopped_at_the_sidecar() {
    let Some((env, proxy)) = local_ready_or_skip() else {
        return;
    };
    dispatch_runtime().block_on(async {
        let pool = probe_and_pool(&env.cluster.conn_spec).await;
        let Some(origin) = serve_local_page("127.0.0.1:0") else {
            return;
        };
        let entry = local_entry(&env, &origin);
        let (mut sworker, scratch_root) =
            spawn_in(web_local::Egress::ForceRouted, "web-fetch", &entry, &proxy, &pool);
        let vault = Vault::new();
        let secret_ref = vault
            .seed_known_ref_for_test(REF_HEX, SECRET.as_bytes())
            .expect("seed the test secret");

        // Call 1 hands the worker the secret, in a param `web.fetch` ignores (a
        // ref is replaced only when it is a whole string, so it cannot sit in
        // the URL), and fetches a clean page. That arms the scan, and shows that
        // an armed scan lets clean traffic through.
        let clean = serde_json::json!({
            "url": origin.url("/page"),
            "credential": secret_ref.as_str(),
        });
        dispatch(&pool, &vault, None, &mut sworker, "web-fetch", "web.fetch", clean)
            .await
            .expect("a request without the secret in it succeeds");

        // Call 2 plays the compromised worker: the value it was handed goes out.
        let url = origin.url(&format!("/page?key={SECRET}"));
        let leaking = serde_json::json!({ "url": url });
        let refused =
            dispatch(&pool, &vault, None, &mut sworker, "web-fetch", "web.fetch", leaking).await;
        assert!(refused.is_err(), "the fetch must fail: {refused:?}");

        let row = leak_row(&pool).await;
        tear_down(sworker, scratch_root);
        assert_eq!(row["worker"], "web-fetch", "{row}");
        assert_eq!(row["port"], origin.addr.port(), "{row}");
        assert_eq!(row["host"], origin.addr.ip().to_string(), "{row}");
        assert_eq!(row["leak_direction"], "request", "{row}");
        let sha256 = &kastellan_leak_scan::fingerprint_value(SECRET.as_bytes()).unwrap().sha256;
        let sha256: String = sha256.iter().map(|b| format!("{b:02x}")).collect();
        assert_eq!(row["leaked_sha256"], sha256, "the row names the secret: {row}");
        assert_eq!(row["tls_intercepted"], false, "{row}");
        assert!(!row.to_string().contains(SECRET), "the row repeats the secret");
        // The sidecar dials before it relays, so the origin does accept a second
        // connection. Not one byte of the request may have arrived on it: the
        // origin records that as an empty head, on its own thread, so wait for it.
        let deadline = Instant::now() + Duration::from_secs(10);
        while origin.heads().len() < 2 && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        let heads = origin.heads();
        assert_eq!(heads.len(), 2, "one connection per call: {heads:?}");
        assert!(!heads[0].is_empty() && !heads[0].contains(SECRET), "{heads:?}");
        assert_eq!(heads[1], "", "bytes of the leaking request arrived");

        SANDBOX_KNOB.announce_demanded(
            "a secret in a plain-http request was stopped at the egress sidecar",
        );
        pool.close().await;
    });
}

/// The payload of the first `egress.blocked.credential_leak` row. The sidecar's
/// decisions reach the table on their own thread, so this waits for it.
async fn leak_row(pool: &sqlx::PgPool) -> serde_json::Value {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let rows = kastellan_db::audit::fetch_since(pool, 0, 1000).await.expect("fetch audit rows");
        if let Some(row) = rows
            .iter()
            .find(|r| r.actor == "egress_proxy" && r.action == "egress.blocked.credential_leak")
        {
            return row.payload.clone();
        }
        assert!(
            Instant::now() < deadline,
            "no egress.blocked.credential_leak row; got {:?}",
            rows.iter().map(|r| (&r.actor, &r.action)).collect::<Vec<_>>()
        );
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}
