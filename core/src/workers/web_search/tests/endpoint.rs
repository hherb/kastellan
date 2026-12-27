//! `web-search` registers only with an endpoint its worker would start with
//! (issue 1128). Before, it registered with none at all, was shown to the
//! planner, and every call lost the task a plan.

use super::*;

/// Resolve with this endpoint setting and these flags set to `1`. The worker
/// binary is there, so the endpoint alone decides.
fn resolve(endpoint: Option<&str>, flags: &[&str]) -> Resolution {
    let get_env = |k: &str| match k {
        BIN_ENV => Some("/opt/web-search".to_string()),
        ENDPOINT_ENV => endpoint.map(str::to_string),
        _ => flags.contains(&k).then(|| "1".to_string()),
    };
    let exists = |_p: &Path| true;
    let allowlist = |_t: &str| Vec::new();
    WebSearchManifest.resolve(&ctx(&get_env, &exists, &allowlist))
}

/// Every way the tool can run. The micro-VM flag is not read on macOS, where
/// those rows repeat the host ones.
const MODES: &[&[&str]] = &[
    &[],
    &["KASTELLAN_WEB_SEARCH_USE_BROKER"],
    &["KASTELLAN_WEB_SEARCH_USE_MICROVM"],
    &["KASTELLAN_WEB_SEARCH_USE_MICROVM", "KASTELLAN_WEB_SEARCH_USE_BROKER"],
];

/// No endpoint: nobody asked for the tool, so it is off and says which key
/// turns it on. A broker asked for with nothing to broker is a mistake.
#[test]
fn without_an_endpoint_the_tool_does_not_register() {
    for flags in MODES {
        for unset in [None, Some(""), Some("  ")] {
            match (flags.contains(&"KASTELLAN_WEB_SEARCH_USE_BROKER"), resolve(unset, flags)) {
                (false, Resolution::Disabled { detail })
                | (true, Resolution::Misconfigured { detail }) => {
                    assert!(detail.contains(ENDPOINT_ENV), "{flags:?} {unset:?}: {detail}")
                }
                (_, other) => panic!("{flags:?} {unset:?}: got {}", outcome_label(&other)),
            }
        }
    }
}

/// An endpoint the worker (or, in broker mode, the search-broker) refuses at
/// its own start is refused here first, whichever way the tool runs.
#[test]
fn an_endpoint_the_worker_would_refuse_is_misconfigured() {
    let cases = [
        ("http://searx.example.org/search", "https"),   // plain http to a routable host
        ("searx.example.org/search", "http://127.0.0.1"), // no scheme: not a URL
        ("localhost:8888/search", "http://127.0.0.1"),  // parses, but names no host
    ];
    for flags in MODES {
        for (endpoint, way_out) in cases {
            match resolve(Some(endpoint), flags) {
                Resolution::Misconfigured { detail } => {
                    assert!(detail.contains(ENDPOINT_ENV), "{flags:?} {endpoint}: {detail}");
                    assert!(detail.contains(way_out), "{flags:?} {endpoint}: {detail}");
                }
                other => panic!("{flags:?} {endpoint}: got {}", outcome_label(&other)),
            }
        }
    }
}

/// The endpoint can hold a password, and the detail goes to the log.
#[test]
fn the_refusal_does_not_repeat_a_password_in_the_endpoint() {
    match resolve(Some("http://user:s3cret@searx.example.org/search"), &[]) {
        Resolution::Misconfigured { detail } => assert!(!detail.contains("s3cret"), "{detail}"),
        other => panic!("got {}", outcome_label(&other)),
    }
}
