//! `ProxyConnectGet`: an `HttpGet` that reaches origins **only** through the
//! per-worker egress proxy's UDS via HTTP CONNECT. Used when force-routing is
//! active (`KASTELLAN_EGRESS_PROXY_UDS` set) — the worker has no other route
//! out. TLS stays end-to-end worker↔origin (the proxy tunnels ciphertext).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use http_body_util::BodyExt;
use hyper::Request;
use rustls_pki_types::pem::PemObject;
use rustls_pki_types::{CertificateDer, ServerName};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use url::{Host, Url};

use crate::http::{HttpGet, RawResponse, MAX_BODY_BYTES, TIMEOUT_SECS};

/// Read cap for the proxy's CONNECT response head (mirrors the proxy's 8 KiB).
const MAX_PROXY_HEAD_BYTES: usize = 8 * 1024;

/// Read a PEM CA bundle from `path` and add every certificate to `store`.
/// Fails closed: an unreadable/unparseable file, or one containing zero
/// certificates, is an error — we never silently proceed with a CA the caller
/// asked for but we could not load. `label` names the CA in error messages
/// ("MITM CA" vs "extra CA"). Shared by [`ProxyConnectGet::with_trust`]'s
/// `Some` branch and [`ProxyConnectGet::with_extra_ca`].
fn add_ca_pem(store: &mut rustls::RootCertStore, path: &Path, label: &str) -> anyhow::Result<()> {
    let pem = std::fs::read(path).map_err(|e| anyhow::anyhow!("read {label} {path:?}: {e}"))?;
    let mut added = 0usize;
    for der in CertificateDer::pem_slice_iter(&pem) {
        let der = der.map_err(|e| anyhow::anyhow!("parse {label} {path:?}: {e}"))?;
        store
            .add(der)
            .map_err(|e| anyhow::anyhow!("add {label} {path:?}: {e}"))?;
        added += 1;
    }
    if added == 0 {
        anyhow::bail!("{label} {path:?} contained no certificates");
    }
    Ok(())
}

/// `HttpGet` that reaches origins only via the egress-proxy UDS (HTTP CONNECT).
pub struct ProxyConnectGet {
    user_agent: String,
    uds: PathBuf,
    /// Shared TLS config built once at construction; cheap to clone per-connection.
    tls: Arc<rustls::ClientConfig>,
    rt: tokio::runtime::Runtime,
}

impl ProxyConnectGet {
    /// Webpki-public-roots constructor, infallible. The `proxy_connect` module is
    /// `pub(crate)`, and `make_get_inner` now builds the transport via
    /// `with_trust` (threading the optional MITM CA), so this convenience shim has
    /// no production caller — it is only used by the round-trip/EOF/403 unit tests
    /// below, hence `#[cfg(test)]`. `uds` is the proxy socket path
    /// (`KASTELLAN_EGRESS_PROXY_UDS`).
    #[cfg(test)]
    pub fn new(user_agent: &str, uds: PathBuf) -> Self {
        // Delegating to `with_trust(.., None)` keeps a single TLS-build path.
        // The `None` branch is infallible (it can only `extend` webpki roots),
        // so the `expect` here can never fire — proven by `new_without_ca_uses_webpki`.
        Self::with_trust(user_agent, uds, None).expect("webpki-only config is infallible")
    }

    /// Build the transport with an explicit trust posture. When `ca_path` is
    /// `Some`, the worker trusts ONLY that CA (the per-instance MITM CA) and
    /// public roots are dropped — egress fails closed unless the proxy
    /// terminates the TLS. A set-but-unreadable/invalid CA is an error (fail
    /// closed; never silently fall back to webpki). When `None`, webpki roots
    /// (slice #1/#2 back-compat, dev/no-proxy).
    pub fn with_trust(
        user_agent: &str,
        uds: PathBuf,
        ca_path: Option<PathBuf>,
    ) -> anyhow::Result<Self> {
        // Multi-thread (not current-thread): `web-research`'s parallel fetch phase
        // calls `get()`/`post()` on ONE shared transport from several scoped threads
        // at once, so `self.rt.block_on(..)` runs concurrently. A current-thread
        // runtime serialises (or deadlocks) under concurrent block_on; a multi-thread
        // runtime services them via its shared I/O driver. `worker_threads(4)` is the
        // shared driver pool — a separate knob from the fetch concurrency cap; each
        // concurrent block_on drives its own future on its calling thread. Workers
        // that issue one request at a time (web-fetch/web-search) are unaffected.
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .enable_all()
            .build()
            .expect("multi-thread runtime");

        // Build the trust anchors once — cloning the root set on every HTTPS
        // call is measurably expensive; the resulting config lives behind an Arc.
        let mut root_store = rustls::RootCertStore::empty();
        match ca_path {
            // MITM posture: trust ONLY this per-instance CA (public roots are
            // dropped). Any failure to read/parse/add it is fatal — we must NOT
            // fall back to webpki, or the fail-closed guarantee (egress only via
            // the proxy that terminates TLS) would silently degrade to "trust the
            // world".
            Some(path) => add_ca_pem(&mut root_store, &path, "MITM CA")?,
            None => {
                root_store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
            }
        }
        let tls = Arc::new(
            rustls::ClientConfig::builder()
                .with_root_certificates(root_store)
                .with_no_client_auth(),
        );

        Ok(Self { user_agent: user_agent.to_string(), uds, tls, rt })
    }

    /// Build the transport trusting the compiled-in **webpki public roots**
    /// plus, when `extra_ca` is `Some`, an additional CA (a self-signed test
    /// origin for hermetic e2e). Unlike [`with_trust`]'s `Some` branch, this does
    /// NOT drop the public roots — the worker validates real origins normally and
    /// *also* trusts the extra CA. A set-but-unreadable/invalid `extra_ca` is an
    /// error (fail closed; never silently ignore it). Used by transparent-tunnel
    /// workers (slice 5c) that do their own end-to-end TLS and cannot trust the
    /// proxy's per-instance MITM CA.
    pub fn with_extra_ca(
        user_agent: &str,
        uds: PathBuf,
        extra_ca: Option<PathBuf>,
    ) -> anyhow::Result<Self> {
        // Multi-thread (not current-thread): `web-research`'s parallel fetch phase
        // calls `get()`/`post()` on ONE shared transport from several scoped threads
        // at once, so `self.rt.block_on(..)` runs concurrently. A current-thread
        // runtime serialises (or deadlocks) under concurrent block_on; a multi-thread
        // runtime services them via its shared I/O driver. `worker_threads(4)` is the
        // shared driver pool — a separate knob from the fetch concurrency cap; each
        // concurrent block_on drives its own future on its calling thread. Workers
        // that issue one request at a time (web-fetch/web-search) are unaffected.
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .enable_all()
            .build()
            .expect("multi-thread runtime");

        let mut root_store = rustls::RootCertStore::empty();
        root_store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        if let Some(path) = extra_ca {
            add_ca_pem(&mut root_store, &path, "extra CA")?;
        }
        let tls = Arc::new(
            rustls::ClientConfig::builder()
                .with_root_certificates(root_store)
                .with_no_client_auth(),
        );
        Ok(Self { user_agent: user_agent.to_string(), uds, tls, rt })
    }

    #[allow(clippy::too_many_arguments)]
    async fn request_async(
        &self,
        url: &Url,
        method: &str,
        content_type: Option<&str>,
        body: Vec<u8>,
        bearer: Option<&str>,
        max_body: usize,
    ) -> Result<RawResponse, String> {
        let host = url.host_str().ok_or("url has no host")?;
        let port = url
            .port_or_known_default()
            .ok_or("url has no port and no known default")?;

        // 1. Dial the proxy UDS and issue CONNECT.
        let mut stream = tokio::net::UnixStream::connect(&self.uds)
            .await
            .map_err(|e| format!("connect proxy uds: {e}"))?;
        stream
            .write_all(build_connect_request(host, port).as_bytes())
            .await
            .map_err(|e| format!("write CONNECT: {e}"))?;

        // 2. Read the proxy status head (bounded), require 200.
        let head = read_proxy_head(&mut stream).await?;
        let status = parse_status_line(&head)?;
        if status != 200 {
            return Err(format!("proxy refused CONNECT: {status}"));
        }

        // 3. Layer transport and run one request.
        match url.scheme() {
            "https" => {
                let tls = tls_connect(stream, url, Arc::clone(&self.tls)).await?;
                run_request(tls, url, &self.user_agent, method, content_type, body, bearer, max_body).await
            }
            "http" => run_request(stream, url, &self.user_agent, method, content_type, body, bearer, max_body).await,
            other => Err(format!("unsupported scheme: {other}")),
        }
    }
}

impl HttpGet for ProxyConnectGet {
    fn get(&self, url: &Url) -> Result<RawResponse, String> {
        self.rt.block_on(async {
            match tokio::time::timeout(
                Duration::from_secs(TIMEOUT_SECS),
                self.request_async(url, "GET", None, Vec::new(), None, MAX_BODY_BYTES),
            ).await {
                Ok(r) => r,
                Err(_) => Err(format!("request exceeded {TIMEOUT_SECS}s")),
            }
        })
    }

    fn post(&self, url: &Url, content_type: &str, body: &[u8]) -> Result<RawResponse, String> {
        let ct = content_type.to_string();
        let body = body.to_vec();
        self.rt.block_on(async {
            match tokio::time::timeout(
                Duration::from_secs(TIMEOUT_SECS),
                self.request_async(url, "POST", Some(&ct), body, None, MAX_BODY_BYTES),
            ).await {
                Ok(r) => r,
                Err(_) => Err(format!("request exceeded {TIMEOUT_SECS}s")),
            }
        })
    }

    fn get_authed(&self, url: &Url, bearer: &str, max_body: usize) -> Result<RawResponse, String> {
        let bearer = bearer.to_string();
        self.rt.block_on(async {
            match tokio::time::timeout(
                Duration::from_secs(TIMEOUT_SECS),
                self.request_async(url, "GET", None, Vec::new(), Some(&bearer), max_body),
            ).await {
                Ok(r) => r,
                Err(_) => Err(format!("request exceeded {TIMEOUT_SECS}s")),
            }
        })
    }

    fn post_authed(&self, url: &Url, bearer: &str, content_type: &str, body: &[u8], max_body: usize)
        -> Result<RawResponse, String>
    {
        let ct = content_type.to_string();
        let bearer = bearer.to_string();
        let body = body.to_vec();
        self.rt.block_on(async {
            match tokio::time::timeout(
                Duration::from_secs(TIMEOUT_SECS),
                self.request_async(url, "POST", Some(&ct), body, Some(&bearer), max_body),
            ).await {
                Ok(r) => r,
                Err(_) => Err(format!("request exceeded {TIMEOUT_SECS}s")),
            }
        })
    }

    fn transport_kind(&self) -> &'static str {
        "proxy-connect"
    }
}

/// Read from `stream` until `\r\n\r\n` or EOF, bounded by `MAX_PROXY_HEAD_BYTES`.
/// Returns the first line of the response (the status line).
///
/// # Errors
/// Returns `Err` if the proxy closes the connection before the blank-line
/// terminator (`\r\n\r\n`) arrives — a truncated head must not be parsed as
/// success.
async fn read_proxy_head(stream: &mut tokio::net::UnixStream) -> Result<String, String> {
    // Read ONE byte at a time on purpose: the CONNECT response head is
    // immediately followed by the tunnelled stream (the origin's TLS
    // ClientHello/records). A buffered/chunked read would over-consume bytes
    // belonging to that tunnel and corrupt the handshake. Stopping exactly at
    // the `\r\n\r\n` terminator leaves the tunnel byte-aligned for `tls_connect`.
    // Heads are ~40 bytes, so the syscall count is trivial — do NOT "optimise"
    // this into a chunked read.
    let mut buf = [0u8; 1];
    let mut acc: Vec<u8> = Vec::new();
    let mut terminated = false;
    loop {
        let n = stream
            .read(&mut buf)
            .await
            .map_err(|e| format!("read proxy head: {e}"))?;
        if n == 0 {
            // EOF before the blank-line terminator — truncated head.
            break;
        }
        acc.push(buf[0]);
        if acc.len() > MAX_PROXY_HEAD_BYTES {
            return Err(format!("proxy head exceeds {MAX_PROXY_HEAD_BYTES} bytes"));
        }
        if acc.ends_with(b"\r\n\r\n") {
            terminated = true;
            break;
        }
    }

    if !terminated {
        return Err(
            "proxy closed connection before sending a complete response head (no \\r\\n\\r\\n)"
                .to_string(),
        );
    }

    // Extract the first line (status line).
    let head_str = String::from_utf8_lossy(&acc);
    let first_line = head_str
        .lines()
        .next()
        .ok_or_else(|| "empty proxy response".to_string())?;
    Ok(first_line.to_string())
}

/// Wrap the raw `UnixStream` in a TLS layer using the pre-built `ClientConfig`.
/// Builds the `ServerName` from `url.host()` (NOT the raw `host_str()`) so
/// that IPv6 literals are not passed with their URL-authority brackets.
async fn tls_connect(
    stream: tokio::net::UnixStream,
    url: &Url,
    tls_config: Arc<rustls::ClientConfig>,
) -> Result<tokio_rustls::client::TlsStream<tokio::net::UnixStream>, String> {
    let server_name: ServerName<'static> = match url.host() {
        Some(Host::Domain(d)) => ServerName::try_from(d.to_owned())
            .map_err(|e| format!("invalid dns name: {e}"))?,
        Some(Host::Ipv4(ip)) => ServerName::IpAddress(ip.into()),
        Some(Host::Ipv6(ip)) => ServerName::IpAddress(ip.into()),
        None => return Err("url has no host for TLS".to_string()),
    };

    let connector = tokio_rustls::TlsConnector::from(tls_config);
    connector
        .connect(server_name, stream)
        .await
        .map_err(|e| format!("TLS handshake failed: {e}"))
}

/// Drive a single HTTP/1.1 request over `io` (raw or TLS stream), return `RawResponse`.
/// The body is capped at `MAX_BODY_BYTES`; exceeding that returns `Err`.
#[allow(clippy::too_many_arguments)]
async fn run_request<IO>(
    io: IO,
    url: &Url,
    user_agent: &str,
    method: &str,
    content_type: Option<&str>,
    body: Vec<u8>,
    bearer: Option<&str>,
    max_body: usize,
) -> Result<RawResponse, String>
where
    IO: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
{
    let (mut sender, conn) = hyper::client::conn::http1::handshake(
        hyper_util::rt::TokioIo::new(io),
    )
    .await
    .map_err(|e| format!("http1 handshake: {e}"))?;

    // Drive the connection in the background.
    tokio::spawn(async move {
        let _ = conn.await;
    });

    let path_and_query = match url.query() {
        Some(q) => format!("{}?{}", url.path(), q),
        None => url.path().to_string(),
    };

    let mut builder = Request::builder()
        .method(method)
        .uri(&path_and_query)
        .header(hyper::header::HOST, host_header(url))
        .header(hyper::header::USER_AGENT, user_agent)
        .header(hyper::header::ACCEPT_ENCODING, "identity")
        .header(hyper::header::CONNECTION, "close");
    if let Some(ct) = content_type {
        builder = builder.header(hyper::header::CONTENT_TYPE, ct);
    }
    if let Some(b) = bearer {
        builder = builder.header(hyper::header::AUTHORIZATION, format!("Bearer {b}"));
    }
    let req = builder
        .body(http_body_util::Full::<bytes::Bytes>::new(bytes::Bytes::from(body)))
        .map_err(|e| format!("build request: {e}"))?;

    let resp = sender
        .send_request(req)
        .await
        .map_err(|e| format!("send request: {e}"))?;

    let status = resp.status().as_u16();
    let location = resp
        .headers()
        .get(hyper::header::LOCATION)
        .and_then(|v| v.to_str().ok())
        .map(|s| s.to_string());
    let content_type = resp
        .headers()
        .get(hyper::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_string();

    // Collect body with a running cap. Check BEFORE extending so the oversized
    // chunk is never copied in — mirrors ReqwestGet's hard-limit posture.
    let mut body_bytes = Vec::new();
    let mut frames = resp.into_body();
    while let Some(frame) = frames.frame().await {
        let frame = frame.map_err(|e| format!("body read: {e}"))?;
        if let Some(data) = frame.data_ref() {
            if body_bytes.len() + data.len() > max_body {
                return Err(format!("response body exceeds {max_body} bytes"));
            }
            body_bytes.extend_from_slice(data);
        }
    }

    Ok(RawResponse { status, location, content_type, body: body_bytes })
}

/// The `Host` header for `url`: the host (IPv6 literals keep their brackets),
/// plus `:port` unless the port is the scheme's default. `Url::port` is `None`
/// for a default port, so this matches what the direct transport sends.
fn host_header(url: &Url) -> String {
    let host = url.host_str().unwrap_or_default();
    match url.port() {
        Some(port) => format!("{host}:{port}"),
        None => host.to_string(),
    }
}

/// Build the CONNECT request head for `host:port`. Host is passed verbatim
/// (a name, never a resolved IP — the proxy resolves + range-checks). Pass the
/// host exactly as `url::Url::host_str()` yields it: IPv6 literals arrive
/// already bracketed (`[2606:4700::1111]`), which is the form both this request
/// line and the proxy's bracketed-IPv6 parser require — do not re-bracket.
fn build_connect_request(host: &str, port: u16) -> String {
    format!("CONNECT {host}:{port} HTTP/1.1\r\nHost: {host}:{port}\r\n\r\n")
}

/// Parse the proxy's status line, returning the numeric status code.
fn parse_status_line(line: &str) -> Result<u16, String> {
    let code = line
        .split_whitespace()
        .nth(1)
        .ok_or_else(|| format!("malformed status line: {line:?}"))?;
    code.parse::<u16>().map_err(|e| format!("bad status code: {e}"))
}

#[cfg(test)]
mod tests;
