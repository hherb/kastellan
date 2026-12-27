//! Would the worker start with this search or embedding endpoint? (Issue 1128.)
//!
//! A web worker checks its endpoint once, when it starts, and does not serve if
//! the check fails. The settings it checks do not change while the daemon runs,
//! so a tool with a refused endpoint fails at every call. The manifests ask the
//! question when the registry is built instead, and the operator reads the
//! answer at boot.
//!
//! The rule itself is not here. It is in `kastellan_net_classify::web_endpoint`,
//! and the workers call the same functions. This module only builds the lists
//! the rule is asked with and puts its refusals into the operator's words.

use kastellan_net_classify::allowlist::HostAllowlist;
use kastellan_net_classify::web_endpoint::{validate_endpoint, EndpointDenied};
use url::Url;

use crate::worker_manifest::Resolution;

/// The answer for a search tool whose endpoint setting `key` is not set. The
/// worker would exit at every start, but nothing is broken: nobody configured a
/// search, so the tool is off, and the log names the key that turns it on.
pub(crate) fn not_set(key: &str, tool: &str) -> Resolution {
    Resolution::Disabled {
        detail: format!(
            "{key} is not set, so there is no search service to ask; set it to a \
             SearxNG /search URL to turn {tool} on"
        ),
    }
}

/// The rule for an endpoint whose allowlist is its own host: `web-search`, and
/// everything the search-broker forwards to. Only the shape and the scheme can
/// be wrong then, never the host.
pub(crate) fn against_its_own_host(endpoint: &str) -> Result<Url, EndpointDenied> {
    let host = Url::parse(endpoint).ok().and_then(|u| u.host_str().map(str::to_string));
    // No host gives an empty list, and the rule itself then says what is wrong.
    let own: Vec<String> = host.into_iter().collect();
    validate_endpoint(endpoint, &HostAllowlist::from_hosts(&own))
}

/// The rule for an endpoint the embed-broker forwards to: that sidecar wants a
/// URL it can parse and checks nothing else.
pub(crate) fn as_a_url(endpoint: &str) -> Result<Url, EndpointDenied> {
    Url::parse(endpoint).map_err(|e| EndpointDenied::Bad(e.to_string()))
}

/// The operator's words for a refused endpoint; `None` when it was accepted.
///
/// * `key` is the setting that holds the endpoint.
/// * `off_the_rows` is the way out when the host is not on the tool's allowlist,
///   which differs from tool to tool; the other two ways out do not.
///
/// The endpoint is not repeated, because it can hold a password.
pub(crate) fn refusal(
    key: &str,
    verdict: Result<Url, EndpointDenied>,
    off_the_rows: &str,
) -> Option<String> {
    let (what, way_out) = match verdict.err()? {
        EndpointDenied::Bad(why) => (
            format!("is not a usable URL ({why})"),
            "Write it in full, with its scheme and host, for example \
             http://127.0.0.1:8888/search."
                .to_string(),
        ),
        EndpointDenied::Scheme(scheme) => (
            format!("uses `{scheme}`, which is not accepted for its host"),
            "Use https; plain http is accepted only for localhost and loopback \
             addresses such as 127.0.0.1."
                .to_string(),
        ),
        EndpointDenied::Host(host) => (
            format!("names the host {host:?}, which is not on this tool's allowlist"),
            off_the_rows.to_string(),
        ),
    };
    Some(format!(
        "{key} {what}. The worker refuses to start with it, so the tool would \
         register and every call would fail. {way_out}"
    ))
}
