//! The redirect-following drive loop for web-fetch.
//!
//! `drive()` is pure over the [`HttpGet`] seam so the redirect cap and the
//! per-hop [`check_hop`] rule (the security-critical bit: a 3xx to a target the
//! [`FetchPolicy`] does not grant is refused) are unit-tested with a fake
//! transport. The transport itself lives in `kastellan_worker_web_common::http`.

use std::net::IpAddr;

use kastellan_net_classify::local_endpoint::LocalEndpoints;
use url::{Host, Url};

use crate::allowlist::HostAllowlist;
use crate::http::HttpGet;

/// Max redirect hops followed before giving up.
pub const MAX_REDIRECTS: usize = 5;

/// Terminal outcome of a successful drive.
pub struct FetchOutcome {
    pub final_url: String,
    pub status: u16,
    pub content_type: String,
    pub body: Vec<u8>,
}

/// Errors from the drive loop. The handler maps these to JSON-RPC codes.
pub enum FetchError {
    /// The URL (initial or a redirect hop) names a port other than 443. The
    /// worker-side allowlist is host-only, and the egress proxy admits these
    /// hosts on `:443` alone — so in legacy (`--share-net`) mode a redirect to
    /// `https://allowed.host:8443/` reached a port no policy ever granted
    /// (security audit 2026-09-02, workers 4).
    PortDenied(u16),
    /// A redirect targeted a host not on the allowlist.
    HostDenied(String),
    /// A redirect targeted a non-https scheme.
    NonHttps(String),
    TooManyRedirects,
    MissingLocation,
    BadUrl(String),
    Transport(String),
    /// The URL (initial or a redirect hop) carries a username or password.
    Userinfo,
    /// A public hop redirected to a declared local endpoint, named here as
    /// `host:port`. The endpoint is not requested: otherwise an allowlisted
    /// website (or an open redirector on one) could choose the path and query
    /// sent to a local service.
    LocalFromPublic(String),
}

/// The only `https` port the worker-side layer admits; mirrors the `:443` scope
/// the core gives every web allowlist entry at the egress proxy.
pub const HTTPS_PORT: u16 = 443;

/// What a fetch may reach: allowlisted hosts over https:443, plus declared local
/// endpoints over http.
pub struct FetchPolicy {
    pub allowlist: HostAllowlist,
    pub local: LocalEndpoints,
}

impl FetchPolicy {
    /// Build the policy from a web worker's raw environment values: its host
    /// allowlist JSON and the `KASTELLAN_WEB_LOCAL_ENDPOINTS` value (`None` when
    /// unset). A malformed value of either is an error, so the worker refuses to
    /// start.
    pub fn from_raw(allowlist: &str, local: Option<&str>) -> anyhow::Result<Self> {
        Ok(Self {
            allowlist: HostAllowlist::from_env_json(allowlist)?,
            local: LocalEndpoints::parse(local)?,
        })
    }
}

/// Which rule accepted a hop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HopKind {
    /// `https` to an allowlisted host.
    Public,
    /// `http` to a declared local endpoint.
    Local,
}

/// Why one URL is refused. [`check_hop`] is the single rule; [`drive`] applies it
/// to every hop.
#[derive(Debug)]
pub enum HopDenied {
    NonHttps(String),
    HostMissing,
    HostDenied(String),
    PortDenied(u16),
    Userinfo,
}

impl From<HopDenied> for FetchError {
    fn from(denied: HopDenied) -> Self {
        match denied {
            HopDenied::NonHttps(s) => Self::NonHttps(s),
            HopDenied::HostMissing => Self::BadUrl("url has no host".to_string()),
            HopDenied::HostDenied(h) => Self::HostDenied(h),
            HopDenied::PortDenied(p) => Self::PortDenied(p),
            HopDenied::Userinfo => Self::Userinfo,
        }
    }
}

/// Decide whether `url` may be requested under `policy`. The order of the checks
/// is the rule:
///
/// 1. a username or password is [`HopDenied::Userinfo`];
/// 2. `http` to a declared local endpoint is allowed, as [`HopKind::Local`];
/// 3. any other non-`https` scheme is [`HopDenied::NonHttps`];
/// 4. no host is [`HopDenied::HostMissing`];
/// 5. a host off the allowlist is [`HopDenied::HostDenied`];
/// 6. a port other than 443 is [`HopDenied::PortDenied`].
///
/// Anything left is allowed, as [`HopKind::Public`]. This judges one URL on its
/// own shape; [`drive`] adds the one rule that depends on where a redirect came
/// from.
///
/// The scheme is judged before the host is required so that a hostless
/// non-`https` target (`data:`, `mailto:`) stays a policy refusal: handlers
/// report `NonHttps` as policy-denied but `HostMissing` (a bad URL) as an
/// operational failure.
///
/// A declared local endpoint is matched on the literal address the URL parsed to
/// (never a name, so nothing is resolved) and grants plain `http` only: `https`
/// to the same address still needs the host on the allowlist and port 443.
pub fn check_hop(policy: &FetchPolicy, url: &Url) -> Result<HopKind, HopDenied> {
    if !url.username().is_empty() || url.password().is_some() {
        return Err(HopDenied::Userinfo);
    }
    if url.scheme() == "http" {
        // A URL with no host, or a named one, simply does not match here.
        let ip = match url.host() {
            Some(Host::Ipv4(ip)) => Some(IpAddr::V4(ip)),
            Some(Host::Ipv6(ip)) => Some(IpAddr::V6(ip)),
            Some(Host::Domain(_)) | None => None,
        };
        // `port_or_known_default` is 80 for an `http` URL that names no port.
        if let (Some(ip), Some(port)) = (ip, url.port_or_known_default()) {
            if policy.local.contains(ip, port) {
                return Ok(HopKind::Local);
            }
        }
    }
    if url.scheme() != "https" {
        return Err(HopDenied::NonHttps(url.scheme().to_string()));
    }
    let host_str = url.host_str().ok_or(HopDenied::HostMissing)?;
    if !policy.allowlist.is_allowed(host_str) {
        return Err(HopDenied::HostDenied(host_str.to_string()));
    }
    if let Some(port) = url.port_or_known_default().filter(|p| *p != HTTPS_PORT) {
        return Err(HopDenied::PortDenied(port));
    }
    Ok(HopKind::Public)
}

/// Follow redirects from `start`, applying [`check_hop`] to every hop before it
/// is requested, up to [`MAX_REDIRECTS`]. Returns the terminal (non-3xx)
/// response.
///
/// Each hop is judged on its own shape, and in addition a [`HopKind::Local`] hop
/// is accepted only as the first hop or after a `Local` hop: a public page cannot
/// redirect to a local endpoint ([`FetchError::LocalFromPublic`]).
pub fn drive<T: HttpGet>(
    transport: &T,
    policy: &FetchPolicy,
    start: Url,
) -> Result<FetchOutcome, FetchError> {
    let mut url = start;
    // The kind of the hop that issued the redirect to `url`; `None` on the first.
    let mut redirected_from = None;
    for _hop in 0..=MAX_REDIRECTS {
        let kind = check_hop(policy, &url)?;
        if kind == HopKind::Local && redirected_from == Some(HopKind::Public) {
            // An accepted local hop always has a host and a port.
            let host = url.host_str().unwrap_or_default();
            let port = url.port_or_known_default().unwrap_or_default();
            return Err(FetchError::LocalFromPublic(format!("{host}:{port}")));
        }

        let resp = transport.get(&url).map_err(FetchError::Transport)?;

        // Any 3xx is treated as a redirect requiring a `Location`. A bodyless
        // 3xx without `Location` fails closed as MissingLocation.
        if (300..400).contains(&resp.status) {
            let loc = resp.location.ok_or(FetchError::MissingLocation)?;
            url = url
                .join(&loc)
                .map_err(|e| FetchError::BadUrl(e.to_string()))?;
            redirected_from = Some(kind);
            continue;
        }

        return Ok(FetchOutcome {
            final_url: url.to_string(),
            status: resp.status,
            content_type: resp.content_type,
            body: resp.body,
        });
    }
    Err(FetchError::TooManyRedirects)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::RawResponse;
    use crate::testing::{ok_resp, policy, redirect_to, FakeGet};

    #[test]
    fn terminal_response_is_returned() {
        let t = FakeGet::new(vec![ok_resp("hello")]);
        let out = drive(&t, &policy(&["example.com"], &[]), Url::parse("https://example.com/").unwrap())
            .unwrap_or_else(|_| panic!("expected ok"));
        assert_eq!(out.status, 200);
        assert_eq!(out.body, b"hello");
        assert_eq!(out.final_url, "https://example.com/");
    }

    #[test]
    fn redirect_to_allowlisted_host_is_followed() {
        let t = FakeGet::new(vec![
            redirect_to("https://a.example.com/page"),
            ok_resp("landed"),
        ]);
        let out = drive(&t, &policy(&[".example.com"], &[]), Url::parse("https://example.com/").unwrap())
            .unwrap_or_else(|_| panic!("expected ok"));
        assert_eq!(out.body, b"landed");
        assert_eq!(out.final_url, "https://a.example.com/page");
    }

    #[test]
    fn redirect_to_non_allowlisted_host_is_refused() {
        let t = FakeGet::new(vec![redirect_to("https://evil.test/")]);
        let err = drive(&t, &policy(&["example.com"], &[]), Url::parse("https://example.com/").unwrap())
            .err()
            .expect("must refuse");
        assert!(matches!(err, FetchError::HostDenied(h) if h == "evil.test"));
    }

    #[test]
    fn redirect_to_allowlisted_host_on_another_port_is_refused() {
        // Workers 4 (audit 2026-09-02): the host matches, the port does not —
        // no policy ever granted `allowed.host:8443`.
        let t = FakeGet::new(vec![redirect_to("https://a.example.com:8443/admin")]);
        let err = drive(&t, &policy(&[".example.com"], &[]), Url::parse("https://example.com/").unwrap())
            .err()
            .expect("must refuse");
        assert!(matches!(err, FetchError::PortDenied(8443)));
        // An explicit :443 is the default port and stays allowed.
        let t = FakeGet::new(vec![redirect_to("https://a.example.com:443/ok"), ok_resp("fine")]);
        let out = drive(&t, &policy(&[".example.com"], &[]), Url::parse("https://example.com/").unwrap())
            .unwrap_or_else(|_| panic!("expected ok"));
        assert_eq!(out.body, b"fine");
    }

    #[test]
    fn redirect_to_non_https_is_refused() {
        let t = FakeGet::new(vec![redirect_to("http://example.com/")]);
        let err = drive(&t, &policy(&["example.com"], &[]), Url::parse("https://example.com/").unwrap())
            .err()
            .expect("must refuse");
        assert!(matches!(err, FetchError::NonHttps(s) if s == "http"));
    }

    #[test]
    fn redirect_loop_hits_the_cap() {
        let resps: Vec<RawResponse> =
            (0..MAX_REDIRECTS + 2).map(|_| redirect_to("https://example.com/next")).collect();
        let t = FakeGet::new(resps);
        let err = drive(&t, &policy(&["example.com"], &[]), Url::parse("https://example.com/").unwrap())
            .err()
            .expect("must error");
        assert!(matches!(err, FetchError::TooManyRedirects));
    }

    #[test]
    fn redirect_without_location_errors() {
        let t = FakeGet::new(vec![RawResponse {
            status: 302,
            location: None,
            content_type: String::new(),
            body: Vec::new(),
        }]);
        let err = drive(&t, &policy(&["example.com"], &[]), Url::parse("https://example.com/").unwrap())
            .err()
            .expect("must error");
        assert!(matches!(err, FetchError::MissingLocation));
    }

    fn hop(p: &FetchPolicy, u: &str) -> Result<HopKind, HopDenied> {
        check_hop(p, &Url::parse(u).unwrap())
    }

    #[test]
    fn a_declared_local_endpoint_is_reachable_over_http_only_on_its_port() {
        let p = policy(&["example.com"], &["127.0.0.1:18711"]);
        assert!(hop(&p, "http://127.0.0.1:18711/wiki/A").is_ok());
        assert!(matches!(hop(&p, "http://127.0.0.1:18712/"), Err(HopDenied::NonHttps(_))));
        assert!(matches!(hop(&p, "http://127.0.0.1/"), Err(HopDenied::NonHttps(_))));
        assert!(matches!(hop(&p, "https://127.0.0.1:18711/"), Err(HopDenied::HostDenied(_))));
        assert!(matches!(hop(&p, "http://localhost:18711/"), Err(HopDenied::NonHttps(_))));
        assert!(matches!(hop(&p, "http://[::ffff:127.0.0.1]:18711/"), Err(HopDenied::NonHttps(_))));
        assert!(matches!(hop(&p, "http://user:pw@127.0.0.1:18711/"), Err(HopDenied::Userinfo)));
    }

    #[test]
    fn a_declared_ipv6_loopback_and_port_80_are_matched_as_addresses() {
        // The URL brackets IPv6 and drops a default `:80`; neither may lose the grant.
        let p = policy(&[], &["[::1]:18712", "127.0.0.1:80"]);
        assert!(hop(&p, "http://[::1]:18712/").is_ok());
        assert!(hop(&p, "http://127.0.0.1/").is_ok());
        assert!(matches!(hop(&p, "http://[::1]:18713/"), Err(HopDenied::NonHttps(_))));
    }

    #[test]
    fn with_no_local_endpoints_the_rule_is_todays() {
        let p = policy(&["example.com"], &[]);
        assert!(hop(&p, "https://example.com/").is_ok());
        assert!(matches!(hop(&p, "http://example.com/"), Err(HopDenied::NonHttps(_))));
        assert!(matches!(hop(&p, "http://127.0.0.1:18711/"), Err(HopDenied::NonHttps(_))));
        assert!(matches!(hop(&p, "https://example.com:8443/"), Err(HopDenied::PortDenied(8443))));
        assert!(matches!(hop(&p, "https://other.org/"), Err(HopDenied::HostDenied(_))));
    }

    #[test]
    fn userinfo_is_refused_first() {
        let p = policy(&["example.com"], &[]);
        // Before the scheme and the allowlist are looked at.
        assert!(matches!(hop(&p, "ftp://user@other.org/"), Err(HopDenied::Userinfo)));
        assert!(matches!(hop(&p, "https://:pw@example.com/"), Err(HopDenied::Userinfo)));
    }

    #[test]
    fn a_hostless_non_https_url_is_a_scheme_refusal_as_before() {
        // A policy refusal must not turn into a "bad url" operational failure.
        for locals in [&[][..], &["127.0.0.1:18711"][..]] {
            let p = policy(&["example.com"], locals);
            for u in ["data:text/plain,hi", "mailto:a@example.com"] {
                assert!(matches!(hop(&p, u), Err(HopDenied::NonHttps(_))), "{u} {locals:?}");
            }
            let t = FakeGet::new(vec![redirect_to("data:text/plain,hi")]);
            let res = drive(&t, &p, Url::parse("https://example.com/").unwrap());
            assert!(matches!(res, Err(FetchError::NonHttps(s)) if s == "data"), "{locals:?}");
            assert_eq!(t.calls(), 1);
        }
    }

    #[test]
    fn redirect_carrying_userinfo_is_refused_unsent() {
        let t = FakeGet::new(vec![redirect_to("https://user:pw@example.com/x")]);
        let p = policy(&["example.com"], &[]);
        let res = drive(&t, &p, Url::parse("https://example.com/").unwrap());
        assert!(matches!(res, Err(FetchError::Userinfo)));
        assert_eq!(t.calls(), 1);
    }

    #[test]
    fn a_redirect_is_judged_hop_by_hop_across_the_local_boundary() {
        let p = policy(&["example.com"], &["127.0.0.1:18711"]);
        // local -> allowlisted public https: followed
        let t = FakeGet::new(vec![redirect_to("https://example.com/x"), ok_resp("pub")]);
        assert_eq!(drive(&t, &p, Url::parse("http://127.0.0.1:18711/a").unwrap()).ok().unwrap().body, b"pub");
        // public -> declared local: refused, and the endpoint is never requested
        let t = FakeGet::new(vec![redirect_to("http://127.0.0.1:18711/b"), ok_resp("loc")]);
        assert!(matches!(drive(&t, &p, Url::parse("https://example.com/").unwrap()), Err(FetchError::LocalFromPublic(_))));
        assert_eq!(t.calls(), 1);
        // local -> undeclared local port: refused, and the transport is not called for it
        let t = FakeGet::new(vec![redirect_to("http://127.0.0.1:5432/")]);
        assert!(matches!(drive(&t, &p, Url::parse("http://127.0.0.1:18711/a").unwrap()), Err(FetchError::NonHttps(_))));
        assert_eq!(t.calls(), 1);
        // local -> public http: refused, unsent
        let t = FakeGet::new(vec![redirect_to("http://example.com/")]);
        assert!(matches!(drive(&t, &p, Url::parse("http://127.0.0.1:18711/a").unwrap()), Err(FetchError::NonHttps(_))));
        assert_eq!(t.calls(), 1);
    }

    #[test]
    fn a_public_page_cannot_redirect_to_an_undeclared_local_port_when_another_is_declared() {
        let p = policy(&["example.org"], &["127.0.0.1:18711"]);
        let t = FakeGet::new(vec![redirect_to("http://127.0.0.1:5432/"), ok_resp("loc")]);
        let res = drive(&t, &p, Url::parse("https://example.org/a").unwrap());
        // A scheme refusal: the address is not declared, so it is no local hop.
        assert!(matches!(res, Err(FetchError::NonHttps(s)) if s == "http"));
        assert_eq!(t.calls(), 1, "the undeclared port is never requested");
    }

    #[test]
    fn a_policy_from_raw_values_fails_on_a_bad_local_endpoint_and_names_the_key() {
        let e = FetchPolicy::from_raw(r#"["example.com"]"#, Some(r#"["localhost:1"]"#))
            .err()
            .expect("a bad entry must fail the start");
        let msg = e.to_string();
        assert!(msg.contains("KASTELLAN_WEB_LOCAL_ENDPOINTS"), "{msg}");
        assert!(msg.contains("localhost:1"), "{msg}");
        // A malformed allowlist still fails too.
        assert!(FetchPolicy::from_raw("example.com", None).is_err());
    }

    #[test]
    fn a_policy_from_raw_values_holds_both_grants_and_no_local_one_when_unset() {
        let p = FetchPolicy::from_raw(r#"["example.com"]"#, Some(r#"["127.0.0.1:18711"]"#)).unwrap();
        assert!(p.allowlist.is_allowed("example.com"));
        assert!(p.local.contains("127.0.0.1".parse().unwrap(), 18711));
        let p = FetchPolicy::from_raw(r#"["example.com"]"#, None).unwrap();
        assert!(p.allowlist.is_allowed("example.com"));
        assert!(p.local.is_empty());
    }

    #[test]
    fn check_hop_says_which_kind_of_hop_it_accepted() {
        let p = policy(&["example.org"], &["127.0.0.1:18711"]);
        assert_eq!(check_hop(&p, &Url::parse("https://example.org/a").unwrap()).ok(), Some(HopKind::Public));
        assert_eq!(check_hop(&p, &Url::parse("http://127.0.0.1:18711/a").unwrap()).ok(), Some(HopKind::Local));
    }

    #[test]
    fn a_public_page_cannot_redirect_to_a_local_endpoint() {
        let p = policy(&["example.org"], &["127.0.0.1:18711"]);
        let t = FakeGet::new(vec![redirect_to("http://127.0.0.1:18711/admin?x=1")]);
        let e = drive(&t, &p, Url::parse("https://example.org/a").unwrap()).err().expect("must refuse");
        assert!(matches!(e, FetchError::LocalFromPublic(ref target) if target == "127.0.0.1:18711"));
        assert_eq!(t.calls(), 1, "the local endpoint is never requested");
    }

    #[test]
    fn a_local_endpoint_may_redirect_to_itself_and_to_a_public_host() {
        let p = policy(&["example.org"], &["127.0.0.1:18711"]);
        let t = FakeGet::new(vec![
            redirect_to("http://127.0.0.1:18711/b"),
            redirect_to("https://example.org/c"),
            ok_resp("final"),
        ]);
        let page = drive(&t, &p, Url::parse("http://127.0.0.1:18711/a").unwrap())
            .unwrap_or_else(|_| panic!("expected ok"));
        assert_eq!(t.calls(), 3);
        assert_eq!(page.final_url, "https://example.org/c");
        assert_eq!(page.body, b"final");
    }

    #[test]
    fn a_public_chain_that_reaches_local_only_at_the_third_hop_is_still_refused() {
        let p = policy(&["example.org"], &["127.0.0.1:18711"]);
        let t = FakeGet::new(vec![redirect_to("https://example.org/b"), redirect_to("http://127.0.0.1:18711/x")]);
        let e = drive(&t, &p, Url::parse("https://example.org/a").unwrap()).err().expect("must refuse");
        assert!(matches!(e, FetchError::LocalFromPublic(_)));
        assert_eq!(t.calls(), 2);
    }

    #[test]
    fn a_local_start_does_not_license_a_later_public_to_local_redirect() {
        // The rule is about the hop that issued the redirect, not the first URL.
        let p = policy(&["example.org"], &["127.0.0.1:18711"]);
        let t = FakeGet::new(vec![redirect_to("https://example.org/b"), redirect_to("http://127.0.0.1:18711/x")]);
        let e = drive(&t, &p, Url::parse("http://127.0.0.1:18711/a").unwrap()).err().expect("must refuse");
        assert!(matches!(e, FetchError::LocalFromPublic(ref target) if target == "127.0.0.1:18711"));
        assert_eq!(t.calls(), 2);
    }
}
