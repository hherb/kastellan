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

/// Where a search's hits came from: the kind of endpoint that answered it.
///
/// A search engine reports whatever URLs the pages it indexed chose to carry.
/// A public one can therefore be made to return a hit that names a declared
/// local endpoint, at any path and query. So hits are judged by where the
/// search itself ran ([`check_hit`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchOrigin {
    /// Anything that is not [`SearchOrigin::Local`]: an `https` search service,
    /// a loopback SearXNG the operator did not declare (it searches the public
    /// web), or the search-broker, whose endpoint the worker cannot see.
    Public,
    /// The search endpoint is itself a declared local endpoint, reached over
    /// plain `http`: the operator named that service as one the agent may read.
    Local,
}

/// The origin of a direct search endpoint: [`SearchOrigin::Local`] exactly when
/// [`check_hop`] accepts its URL as a declared local endpoint. An `https` URL to
/// the same address, another port of it, or an address that is only on the host
/// allowlist are all [`SearchOrigin::Public`].
pub fn search_origin(policy: &FetchPolicy, endpoint: &Url) -> SearchOrigin {
    match check_hop(policy, endpoint) {
        Ok(HopKind::Local) => SearchOrigin::Local,
        Ok(HopKind::Public) | Err(_) => SearchOrigin::Public,
    }
}

/// Why a search hit is not fetched.
#[derive(Debug)]
pub enum HitDenied {
    /// [`check_hop`] refuses the URL on its own shape.
    Hop(HopDenied),
    /// The hit names a declared local endpoint (given here as `host:port`), but
    /// the search that returned it was not local. The endpoint is not requested.
    LocalFromPublicSearch(String),
}

/// Decide whether a search hit may be fetched. It is [`check_hop`] plus one rule:
/// a hit that names a declared local endpoint is accepted only from a
/// [`SearchOrigin::Local`] search.
///
/// This is the search-side twin of the redirect rule in [`drive`]
/// ([`FetchError::LocalFromPublic`]). Both keep a public source from choosing
/// the path and query sent to a local service; a local endpoint is reached from
/// the first URL of a fetch, or on the word of another local endpoint.
///
/// The hit is matched on the address its URL parsed to, so writing `::1` in
/// full or the scheme in capitals changes nothing.
pub fn check_hit(
    policy: &FetchPolicy,
    origin: SearchOrigin,
    url: &Url,
) -> Result<HopKind, HitDenied> {
    let kind = check_hop(policy, url).map_err(HitDenied::Hop)?;
    if kind == HopKind::Local && origin == SearchOrigin::Public {
        // An accepted local hop always has a host and a port.
        let host = url.host_str().unwrap_or_default();
        let port = url.port_or_known_default().unwrap_or_default();
        return Err(HitDenied::LocalFromPublicSearch(format!("{host}:{port}")));
    }
    Ok(kind)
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
mod tests;
