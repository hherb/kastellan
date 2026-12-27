//! The credential-leak scan on a connection whose TLS the proxy terminates, from
//! [`handle_conn`] down to the decision it reports. `mitm::tests` stops below the
//! reporter, so only this file shows that such a leak is audited at all.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::os::unix::net::UnixStream;
use std::path::Path;
use std::sync::{mpsc, Arc};

use rustls::pki_types::pem::PemObject;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName};

use super::plaintext_scan::{
    assert_leak, provision, secret_fp, DEADLINE, ORIGIN_TIMEOUT, SECRET,
};
use super::*;

fn trusting(cert: CertificateDer<'static>) -> Arc<rustls::ClientConfig> {
    let mut roots = rustls::RootCertStore::empty();
    roots.add(cert).unwrap();
    Arc::new(rustls::ClientConfig::builder().with_root_certificates(roots).with_no_client_auth())
}

/// The secret is provisioned only once the TLS session is up and in use, which is
/// the harder case: a session opened with nothing to look for is scanned too.
#[test]
fn a_secret_provisioned_after_the_tls_session_opened_is_blocked_and_reported() {
    let (decisions, origin_saw) =
        tls_session(|hashes| provision(hashes, &[secret_fp()]), SECRET);
    assert_leak(&decisions, true, "request", 1);
    assert_eq!(origin_saw, b"G");
}

/// One TLS session through [`handle_conn`], opened with an empty fingerprint
/// file. The worker sends `G` and has the origin's answer to it; then `change`
/// is run on the fingerprint file and the worker sends `then`. Returns the
/// handler's decisions and every byte the origin read inside the session.
pub(super) fn tls_session(change: impl FnOnce(&Path), then: &[u8]) -> (Vec<Decision>, Vec<u8>) {
    install_provider();
    let key = rcgen::KeyPair::generate().unwrap();
    let params = rcgen::CertificateParams::new(vec!["127.0.0.1".to_string()]).unwrap();
    let cert = params.self_signed(&key).unwrap().der().clone();
    let server = Arc::new(
        rustls::ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(
                vec![cert.clone()],
                PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der())),
            )
            .unwrap(),
    );
    let origin = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = origin.local_addr().unwrap();
    let (saw_tx, origin_saw) = mpsc::channel();
    std::thread::spawn(move || {
        // `handle_conn` dials once to see that the origin answers, and drops that
        // connection; the TLS session comes on the second.
        for tcp in origin.incoming() {
            let tcp = tcp.unwrap();
            tcp.set_read_timeout(Some(ORIGIN_TIMEOUT)).unwrap();
            let session = rustls::ServerConnection::new(Arc::clone(&server)).unwrap();
            let mut tls = rustls::StreamOwned::new(session, tcp);
            let mut got = vec![0u8; 1];
            if tls.read_exact(&mut got).is_err() {
                continue;
            }
            tls.write_all(b"+").unwrap();
            let _ = tls.read_to_end(&mut got); // cut off, so an error is expected
            let _ = saw_tx.send(got);
            return;
        }
    });

    let dir = tempfile::tempdir().unwrap();
    let hashes = dir.path().join("secret_hashes.json");
    provision(&hashes, &[]);
    let ca = test_ca();
    let ca_cert = CertificateDer::from_pem_slice(ca.cert_pem().as_bytes()).unwrap();
    let (mut worker, conn) = UnixStream::pair().unwrap();
    let (dec_tx, decisions) = mpsc::channel();
    let hashes_for_handler = hashes.clone();
    std::thread::spawn(move || {
        let mut reporter = VecReporter::default();
        let mut cache = crate::leaf_cache::LeafCache::new();
        let mut mitm = MitmCtx {
            ca: &ca,
            leaf_cache: &mut cache,
            upstream_tls: trusting(cert),
            secret_hashes_path: Some(hashes_for_handler),
            disable_mitm: false,
        };
        let allow = eps(&[&addr.to_string()]);
        handle_conn(conn, "web-fetch", &allow, &StdResolve, &mut reporter, &mut mitm);
        let _ = dec_tx.send(reporter.0);
    });

    worker.set_read_timeout(Some(DEADLINE)).unwrap();
    write!(worker, "CONNECT {addr} HTTP/1.1\r\n\r\n").unwrap();
    let mut head = [0u8; 39]; // "HTTP/1.1 200 Connection Established\r\n\r\n"
    worker.read_exact(&mut head).unwrap();
    let name = ServerName::IpAddress(addr.ip().into());
    let session = rustls::ClientConnection::new(trusting(ca_cert), name).unwrap();
    let mut tls = rustls::StreamOwned::new(session, worker);
    tls.write_all(b"G").unwrap();
    let mut ack = [0u8; 1];
    tls.read_exact(&mut ack).unwrap();

    change(&hashes);
    tls.write_all(then).unwrap();

    let decisions = decisions.recv_timeout(DEADLINE).expect("the handler never returned");
    (decisions, origin_saw.recv_timeout(DEADLINE).unwrap())
}
