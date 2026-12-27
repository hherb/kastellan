//! Which search or embedding endpoint a web worker accepts.
//!
//! The question is asked twice, and this module is why both askers get the same
//! answer:
//!
//! * **the worker** asks it when it starts, and does not serve if the answer is
//!   no (`web-search`, `web-research`, the search-broker);
//! * **the daemon** asks it when it builds its tool registry, so that a tool
//!   whose worker would refuse to start is not registered and never shown to
//!   the planner.
//!
//! Pure: a URL and two lists in, an answer out. Nothing is resolved.

use std::net::IpAddr;

use url::Url;

use crate::allowlist::HostAllowlist;
use crate::local_endpoint::LocalEndpoints;

/// Why an endpoint is refused. No variant carries the whole URL: it can hold a
/// password, and these end up in logs.
#[derive(Debug, PartialEq, Eq)]
pub enum EndpointDenied {
    /// Not a URL, or a URL without a host. Holds the parser's words.
    Bad(String),
    /// The scheme (held here) is not permitted: `https` everywhere, `http` for
    /// a loopback host only.
    Scheme(String),
    /// The host (held here) is not on the allowlist.
    Host(String),
}

/// True if `host` is loopback: a loopback IP (covers `127.0.0.0/8` and `::1`)
/// or the literal `localhost`.
fn is_loopback(host: &str) -> bool {
    // `url::Url::host_str` returns IPv6 literals wrapped in brackets (`"[::1]"`),
    // which `IpAddr::from_str` rejects — strip them before parsing so a
    // bracketed loopback like `[::1]` is recognised (the spec advertises `::1`).
    let bare = host
        .strip_prefix('[')
        .and_then(|h| h.strip_suffix(']'))
        .unwrap_or(host);
    match bare.parse::<IpAddr>() {
        Ok(ip) => ip.is_loopback(),
        Err(_) => host.eq_ignore_ascii_case("localhost"),
    }
}

/// Accept `raw` iff it is `https`, or `http` to a loopback host, and its host is
/// on `allowlist`. This is the whole rule for `web-search`, for an embedding
/// endpoint and for the search-broker.
pub fn validate_endpoint(raw: &str, allowlist: &HostAllowlist) -> Result<Url, EndpointDenied> {
    let url = Url::parse(raw).map_err(|e| EndpointDenied::Bad(e.to_string()))?;
    let host = url
        .host_str()
        .ok_or_else(|| EndpointDenied::Bad("endpoint has no host".to_string()))?
        .to_string();
    match url.scheme() {
        "https" => {}
        "http" if is_loopback(&host) => {}
        other => return Err(EndpointDenied::Scheme(other.to_string())),
    }
    if !allowlist.is_allowed(&host) {
        return Err(EndpointDenied::Host(host));
    }
    Ok(url)
}

/// The rule for `web-research`'s search endpoint: a declared local endpoint
/// (`KASTELLAN_WEB_LOCAL_ENDPOINTS`) needs no allowlist row, because the
/// declaration is the grant; anything else goes through [`validate_endpoint`].
pub fn accept_search_endpoint(
    raw: &str,
    allowlist: &HostAllowlist,
    local: &LocalEndpoints,
) -> Result<Url, EndpointDenied> {
    match Url::parse(raw) {
        Ok(url) if local.grants(&url) => Ok(url),
        _ => validate_endpoint(raw, allowlist),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(hosts: &[&str]) -> HostAllowlist {
        HostAllowlist::from_env_json(&serde_json::json!(hosts).to_string()).expect("a JSON array")
    }

    fn declared(json: &str) -> LocalEndpoints {
        LocalEndpoints::parse(Some(json)).expect("a valid declaration")
    }

    #[test]
    fn loopback_recognises_localhost_and_loopback_ips() {
        assert!(is_loopback("localhost"));
        assert!(is_loopback("LocalHost"));
        assert!(is_loopback("127.0.0.1"));
        assert!(is_loopback("127.0.0.5"));
        assert!(is_loopback("::1"));
        assert!(is_loopback("[::1]")); // url::Url::host_str brackets IPv6 literals
        assert!(!is_loopback("example.org"));
        assert!(!is_loopback("10.0.0.1"));
        assert!(!is_loopback("8.8.8.8"));
    }

    #[test]
    fn a_declared_local_endpoint_needs_no_row() {
        let local = declared(r#"["127.0.0.1:18711","[::1]:18712"]"#);
        for raw in ["http://127.0.0.1:18711/search", "http://[::1]:18712/search"] {
            let url = accept_search_endpoint(raw, &list(&[]), &local).expect(raw);
            assert_eq!(url.as_str(), raw);
        }
    }

    /// The declaration is of one address and port over plain `http`. Everything
    /// beside it needs a row, as if nothing were declared.
    #[test]
    fn what_is_not_exactly_the_declared_endpoint_needs_a_row() {
        let local = declared(r#"["127.0.0.1:18711"]"#);
        for raw in [
            "http://127.0.0.1:18712/search",       // another port
            "http://127.0.0.2:18711/search",       // another address
            "https://127.0.0.1:18711/search",      // not plain http
            "http://user:pw@127.0.0.1:18711/search", // carries a login
            "http://localhost:18711/search",       // a name
        ] {
            let denied = accept_search_endpoint(raw, &list(&[]), &local).expect_err(raw);
            assert!(matches!(denied, EndpointDenied::Host(_)), "{raw}: {denied:?}");
            // With the row the same endpoint is accepted, so it is the row
            // that was missing and nothing else.
            accept_search_endpoint(raw, &list(&["127.0.0.1", "127.0.0.2", "localhost"]), &local)
                .expect(raw);
        }
    }

    #[test]
    fn the_general_rule_still_judges_every_other_endpoint() {
        let none = LocalEndpoints::default();
        let rows = list(&["searx.example.org"]);
        let accept = |raw: &str| accept_search_endpoint(raw, &rows, &none);

        assert!(accept("https://searx.example.org/search").is_ok());
        assert_eq!(accept("http://searx.example.org/search"), Err(EndpointDenied::Scheme("http".into())));
        assert_eq!(accept("https://other.example.org/"), Err(EndpointDenied::Host("other.example.org".into())));
        assert!(matches!(accept("searx.example.org/search"), Err(EndpointDenied::Bad(_))));
        // `localhost` is read as the scheme here: the URL has no host.
        assert!(matches!(accept("localhost:8888/search"), Err(EndpointDenied::Bad(_))));
    }
}
