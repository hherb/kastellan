//! JSON-RPC handler for `web.fetch`.
//!
//! Flow: parse params → validate URL (the per-hop rule, `check_hop`: https on
//! 443 to an allowlisted host, or http to a declared local endpoint) → drive
//! redirects (re-checking each hop) → extract readable text → build the result
//! object.
//! Errors map onto the protocol code vocabulary (POLICY_DENIED / INVALID_PARAMS
//! / OPERATION_FAILED / METHOD_NOT_FOUND). No silent fallbacks: any failure is
//! an error, never an empty-but-success result.

use kastellan_protocol::{codes, server::Handler, RpcError};
use serde::Deserialize;
use url::Url;

use kastellan_net_classify::local_endpoint::LOCAL_ENDPOINTS_ENV;
use kastellan_worker_web_common::http::{make_get, HttpGet};

use kastellan_worker_web_common::extract::{extract, main_type};
use kastellan_worker_web_common::fetch::{check_hop, drive, FetchError, FetchPolicy, HopDenied};

#[derive(Deserialize)]
struct FetchParams {
    url: String,
}

/// Message for a URL carrying a username or password, on any hop.
const USERINFO_REFUSED: &str = "url carries credentials";

/// How a scheme refusal ends. The planner is told about declared local endpoints,
/// so once one is declared "https only" would contradict that.
fn scheme_rule(local_declared: bool) -> &'static str {
    if local_declared {
        "use https, or plain http to a declared local endpoint (exact address and port)"
    } else {
        "https only"
    }
}

/// Validate the initial URL: parse, then apply [`check_hop`].
fn check_url(raw: &str, policy: &FetchPolicy) -> Result<Url, RpcError> {
    let url = Url::parse(raw)
        .map_err(|e| RpcError::new(codes::INVALID_PARAMS, format!("bad url: {e}")))?;
    check_hop(policy, &url).map_err(|denied| hop_denied_to_rpc(denied, !policy.local.is_empty()))?;
    Ok(url)
}

fn hop_denied_to_rpc(denied: HopDenied, local_declared: bool) -> RpcError {
    match denied {
        HopDenied::HostMissing => {
            RpcError::new(codes::INVALID_PARAMS, "url has no host".to_string())
        }
        HopDenied::NonHttps(s) => RpcError::new(
            codes::POLICY_DENIED,
            format!("scheme {s:?} not allowed; {}", scheme_rule(local_declared)),
        ),
        HopDenied::HostDenied(h) => {
            RpcError::new(codes::POLICY_DENIED, format!("host {h:?} not on allowlist"))
        }
        HopDenied::PortDenied(p) => RpcError::new(
            codes::POLICY_DENIED,
            format!("port {p} not allowed; https on 443, or a declared local endpoint"),
        ),
        HopDenied::Userinfo => {
            RpcError::new(codes::POLICY_DENIED, USERINFO_REFUSED.to_string())
        }
    }
}

fn fetch_err_to_rpc(e: FetchError, local_declared: bool) -> RpcError {
    match e {
        FetchError::PortDenied(p) => RpcError::new(
            codes::POLICY_DENIED,
            format!("redirect to port {p} refused; https on 443, or a declared local endpoint"),
        ),
        FetchError::HostDenied(h) => RpcError::new(
            codes::POLICY_DENIED,
            format!("redirect host {h:?} not on allowlist"),
        ),
        FetchError::NonHttps(s) => RpcError::new(
            codes::POLICY_DENIED,
            format!("redirect scheme {s:?} not allowed; {}", scheme_rule(local_declared)),
        ),
        FetchError::TooManyRedirects => {
            RpcError::new(codes::OPERATION_FAILED, "too many redirects".to_string())
        }
        FetchError::MissingLocation => RpcError::new(
            codes::OPERATION_FAILED,
            "redirect without Location header".to_string(),
        ),
        FetchError::BadUrl(m) => {
            RpcError::new(codes::OPERATION_FAILED, format!("bad redirect url: {m}"))
        }
        FetchError::Userinfo => {
            RpcError::new(codes::POLICY_DENIED, USERINFO_REFUSED.to_string())
        }
        FetchError::LocalFromPublic(_) => RpcError::new(
            codes::POLICY_DENIED,
            "redirect from a public host to a local endpoint refused".to_string(),
        ),
        // reqwest redacts passwords in its Display impl but may echo the request
        // URL; a URL carrying credentials is refused before any request, so
        // plaintext-credential leaks are unlikely. Full-URL exposure to the core is
        // acceptable at this trust level — truncating it would make operator-facing errors opaque.
        FetchError::Transport(m) => {
            RpcError::new(codes::OPERATION_FAILED, format!("fetch failed: {m}"))
        }
    }
}

/// The worker handler, generic over the transport so tests inject a fake.
pub struct WebFetchHandler<T: HttpGet> {
    policy: FetchPolicy,
    transport: T,
}

impl WebFetchHandler<Box<dyn HttpGet>> {
    /// Build from env: allowlist JSON + declared local endpoints + env-selected
    /// transport. A malformed local-endpoint entry fails the start.
    /// When `KASTELLAN_EGRESS_PROXY_UDS` is set, uses `ProxyConnectGet`;
    /// otherwise uses `ReqwestGet`.
    pub fn from_env() -> anyhow::Result<Self> {
        let raw = std::env::var("KASTELLAN_WEB_FETCH_ALLOWLIST").unwrap_or_else(|_| "[]".to_string());
        let policy =
            FetchPolicy::from_raw(&raw, std::env::var(LOCAL_ENDPOINTS_ENV).ok().as_deref())?;
        let transport = make_get("kastellan-web-fetch/0")?;
        Ok(Self { policy, transport })
    }
}

impl<T: HttpGet> WebFetchHandler<T> {
    #[cfg(test)]
    fn with_parts(policy: FetchPolicy, transport: T) -> Self {
        Self { policy, transport }
    }
}

impl<T: HttpGet> Handler for WebFetchHandler<T> {
    fn call(
        &mut self,
        method: &str,
        params: serde_json::Value,
    ) -> Result<serde_json::Value, RpcError> {
        if method != "web.fetch" {
            return Err(RpcError::new(
                codes::METHOD_NOT_FOUND,
                format!("unknown method {method}"),
            ));
        }
        let p: FetchParams = serde_json::from_value(params)
            .map_err(|e| RpcError::new(codes::INVALID_PARAMS, format!("bad params: {e}")))?;

        // `check_url` validates the *initial* URL up front so we can return the
        // precise INVALID_PARAMS vs POLICY_DENIED distinction (bad-url vs
        // denied-host). `drive` then re-applies `check_hop` on every hop,
        // including this first one — the overlap is intentional defense in
        // depth: `drive` is safe to call with any URL, never trusting that its
        // caller pre-checked.
        let url = check_url(&p.url, &self.policy)?;
        let outcome = drive(&self.transport, &self.policy, url)
            .map_err(|e| fetch_err_to_rpc(e, !self.policy.local.is_empty()))?;
        let extracted = extract(&outcome.content_type, &outcome.body).map_err(|e| {
            RpcError::new(codes::OPERATION_FAILED, format!("extraction failed: {e}"))
        })?;

        Ok(serde_json::json!({
            "final_url": outcome.final_url,
            "status": outcome.status,
            "content_type": main_type(&outcome.content_type),
            "title": extracted.title,
            "text": extracted.text,
            "truncated": extracted.truncated,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use kastellan_worker_web_common::http::RawResponse;
    use kastellan_worker_web_common::testing::{html_resp, policy, redirect_to, FakeGet};
    use serde_json::json;

    fn handler(entries: &[&str], responses: Vec<RawResponse>) -> WebFetchHandler<FakeGet> {
        WebFetchHandler::with_parts(policy(entries, &[]), FakeGet::new(responses))
    }

    #[test]
    fn unknown_method_is_method_not_found() {
        let mut h = handler(&["example.com"], vec![]);
        let err = h.call("nope", serde_json::json!({})).unwrap_err();
        assert_eq!(err.code, codes::METHOD_NOT_FOUND);
    }

    #[test]
    fn missing_url_is_invalid_params() {
        let mut h = handler(&["example.com"], vec![]);
        let err = h.call("web.fetch", serde_json::json!({})).unwrap_err();
        assert_eq!(err.code, codes::INVALID_PARAMS);
    }

    #[test]
    fn non_https_is_policy_denied() {
        let mut h = handler(&["example.com"], vec![]);
        let err = h
            .call("web.fetch", serde_json::json!({"url": "http://example.com/"}))
            .unwrap_err();
        assert_eq!(err.code, codes::POLICY_DENIED);
    }

    #[test]
    fn a_declared_local_endpoint_is_fetched_over_http() {
        let t = FakeGet::new(vec![html_resp("<html><title>KB</title><body><p>fact 42</p></body></html>")]);
        let mut h = WebFetchHandler::with_parts(policy(&[], &["127.0.0.1:18711"]), t);
        let v = h.call("web.fetch", json!({"url": "http://127.0.0.1:18711/a"})).unwrap();
        assert_eq!(v["final_url"], "http://127.0.0.1:18711/a");
        assert!(v["text"].as_str().unwrap().contains("fact 42"));
    }

    #[test]
    fn an_undeclared_local_address_is_policy_denied_before_any_request() {
        let t = FakeGet::new(vec![]);
        let mut h = WebFetchHandler::with_parts(policy(&[], &["127.0.0.1:18711"]), t);
        for url in ["http://127.0.0.1:5432/", "http://localhost:18711/", "http://10.0.0.3:8443/"] {
            let e = h.call("web.fetch", json!({"url": url})).unwrap_err();
            assert_eq!(e.code, codes::POLICY_DENIED, "{url}");
        }
        assert_eq!(h.transport.calls(), 0);
    }

    #[test]
    fn a_scheme_refusal_mentions_local_endpoints_only_when_one_is_declared() {
        // (declared endpoints, how both messages end)
        let cases: [(&[&str], &str); 2] = [
            (&[], "https only"),
            (
                &["127.0.0.1:18711"],
                "use https, or plain http to a declared local endpoint (exact address and port)",
            ),
        ];
        for (locals, ending) in cases {
            let t = FakeGet::new(vec![redirect_to("http://example.com/x")]);
            let mut h = WebFetchHandler::with_parts(policy(&["example.com"], locals), t);
            for (url, message) in [
                ("http://localhost:18711/", format!(r#"scheme "http" not allowed; {ending}"#)),
                ("http://127.0.0.1:18712/", format!(r#"scheme "http" not allowed; {ending}"#)),
                ("https://example.com/", format!(r#"redirect scheme "http" not allowed; {ending}"#)),
            ] {
                let e = h.call("web.fetch", json!({"url": url})).unwrap_err();
                assert_eq!(e.code, codes::POLICY_DENIED, "{url} {locals:?}");
                assert_eq!(e.message, message, "{url} {locals:?}");
            }
        }
    }

    #[test]
    fn a_public_redirect_to_a_local_endpoint_is_policy_denied() {
        let t = FakeGet::new(vec![redirect_to("http://127.0.0.1:18711/admin")]);
        let mut h = WebFetchHandler::with_parts(policy(&["example.com"], &["127.0.0.1:18711"]), t);
        let e = h.call("web.fetch", json!({"url": "https://example.com/"})).unwrap_err();
        assert_eq!(e.code, codes::POLICY_DENIED);
        assert_eq!(e.message, "redirect from a public host to a local endpoint refused");
        assert_eq!(h.transport.calls(), 1);
    }

    #[test]
    fn a_url_carrying_credentials_is_policy_denied_on_any_hop() {
        let redirect = RawResponse {
            status: 302,
            location: Some("https://user:pw@example.com/x".to_string()),
            content_type: String::new(),
            body: Vec::new(),
        };
        let mut h = handler(&["example.com"], vec![redirect]);
        for (url, sent) in [("https://user:pw@example.com/", 0), ("https://example.com/", 1)] {
            let e = h.call("web.fetch", json!({"url": url})).unwrap_err();
            assert_eq!(e.code, codes::POLICY_DENIED, "{url}");
            assert_eq!(e.message, "url carries credentials", "{url}");
            assert_eq!(h.transport.calls(), sent, "{url}");
        }
    }

    #[test]
    fn non_allowlisted_host_is_policy_denied() {
        let mut h = handler(&["example.com"], vec![]);
        let err = h
            .call("web.fetch", serde_json::json!({"url": "https://evil.test/"}))
            .unwrap_err();
        assert_eq!(err.code, codes::POLICY_DENIED);
    }

    #[test]
    fn happy_path_returns_extracted_text() {
        let body = "just some plain text body";
        let resp = RawResponse {
            status: 200,
            location: None,
            content_type: "text/plain; charset=utf-8".to_string(),
            body: body.as_bytes().to_vec(),
        };
        let mut h = handler(&["example.com"], vec![resp]);
        let out = h
            .call("web.fetch", serde_json::json!({"url": "https://example.com/page"}))
            .unwrap();
        assert_eq!(out["status"], 200);
        assert_eq!(out["content_type"], "text/plain");
        assert_eq!(out["text"], body);
        assert_eq!(out["final_url"], "https://example.com/page");
        assert_eq!(out["truncated"], false);
    }

    #[test]
    fn redirect_to_denied_host_is_policy_denied_end_to_end() {
        let resp = RawResponse {
            status: 302,
            location: Some("https://evil.test/".to_string()),
            content_type: String::new(),
            body: Vec::new(),
        };
        let mut h = handler(&["example.com"], vec![resp]);
        let err = h
            .call("web.fetch", serde_json::json!({"url": "https://example.com/"}))
            .unwrap_err();
        assert_eq!(err.code, codes::POLICY_DENIED);
    }
}
