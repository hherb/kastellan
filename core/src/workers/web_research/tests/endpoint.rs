//! `web-research` registers only with endpoints its worker would start with
//! (issue 1128): a search endpoint that is set and accepted, and an embedding
//! endpoint that is accepted if there is one. Its worker checks both against
//! the tool's own allowlist rows, once, and does not serve if either fails.

use super::*;

const LOCAL_SEARCH: &str = "http://127.0.0.1:18711/search";
const DECLARED: &str = r#"["127.0.0.1:18711"]"#;
const EMBED_BROKER: &str = "KASTELLAN_WEB_RESEARCH_USE_EMBED_BROKER";
const SEARCH_BROKER: &str = "KASTELLAN_WEB_RESEARCH_USE_SEARCH_BROKER";

/// Resolve with these settings and these allowlist rows. The worker binary is
/// there, so the settings alone decide.
fn resolve(env: &[(&str, &str)], rows: &[&str]) -> Resolution {
    let get_env = |k: &str| match k {
        BIN_ENV => Some("/opt/web-research".to_string()),
        _ => env.iter().find(|(key, _)| *key == k).map(|(_, v)| v.to_string()),
    };
    let exists = |_p: &Path| true;
    let allowlist = |_t: &str| domain_rows(rows);
    WebResearchManifest.resolve(&ctx(&get_env, &exists, &allowlist))
}

/// The detail of a `Misconfigured` answer; any other answer fails the test.
fn refused(env: &[(&str, &str)], rows: &[&str]) -> String {
    match resolve(env, rows) {
        Resolution::Misconfigured { detail } => detail,
        other => panic!("{env:?} {rows:?}: got {}", outcome_label(&other)),
    }
}

fn registers(env: &[(&str, &str)], rows: &[&str]) {
    let got = resolve(env, rows);
    assert!(matches!(got, Resolution::Register(_)), "{env:?} {rows:?}: got {}", outcome_label(&got));
}

#[test]
fn without_a_search_endpoint_the_tool_is_disabled_and_names_the_key() {
    for (flags, ..) in VARIANT_FLAGS {
        if flags.contains(&SEARCH_BROKER) {
            continue; // Misconfigured: `search_broker_without_endpoint_is_misconfigured`
        }
        for unset in [None, Some("  ")] {
            let mut env: Vec<(&str, &str)> = flags.iter().map(|f| (*f, "1")).collect();
            env.extend(unset.map(|v| (ENDPOINT_ENV, v)));
            match resolve(&env, &["docs.example.org"]) {
                Resolution::Disabled { detail } => {
                    assert!(detail.contains(ENDPOINT_ENV), "{flags:?}: {detail}")
                }
                other => panic!("{flags:?} {unset:?}: got {}", outcome_label(&other)),
            }
        }
    }
}

/// The host of a direct search endpoint must be on the tool's own rows. The
/// refusal names the host and the command that adds it.
#[test]
fn a_search_endpoint_off_the_rows_is_refused_and_registers_with_the_row() {
    let env = [(ENDPOINT_ENV, SEARX)];
    let detail = refused(&env, &["docs.example.org"]);
    for needle in [ENDPOINT_ENV, "searx.example.org", "tools allowlist add web-research", SEARCH_BROKER] {
        assert!(detail.contains(needle), "{needle:?} missing from: {detail}");
    }
    registers(&env, &["searx.example.org"]);
    registers(&env, &[".example.org"]); // a wildcard row covers it, as in the worker
}

/// A declared local endpoint needs no row; the declaration is the grant.
#[test]
fn a_declared_local_search_endpoint_registers_without_a_row() {
    registers(&[(ENDPOINT_ENV, LOCAL_SEARCH), (LOCAL_ENDPOINTS_ENV, DECLARED)], &[]);

    let detail = refused(&[(ENDPOINT_ENV, LOCAL_SEARCH)], &[]);
    assert!(detail.contains(LOCAL_ENDPOINTS_ENV), "the other way out: {detail}");
}

/// Through the search-broker the rows do not matter (the worker never dials the
/// endpoint), but the broker checks the scheme itself and does not start.
#[test]
fn a_brokered_search_endpoint_needs_no_row_but_an_accepted_scheme() {
    registers(&[(ENDPOINT_ENV, "http://localhost:8888/search"), (SEARCH_BROKER, "1")], &[]);

    let detail = refused(&[(ENDPOINT_ENV, "http://searx.example.org/search"), (SEARCH_BROKER, "1")], &[]);
    assert!(detail.contains(ENDPOINT_ENV) && detail.contains("https"), "{detail}");
}

/// A refused embedding endpoint stops the whole worker, not only the hybrid
/// ranking. A declaration does not help it: the worker checks rows alone.
#[test]
fn a_refused_embed_endpoint_refuses_the_tool() {
    let with_embed = |embed| [(ENDPOINT_ENV, SEARX), (EMBED_ENDPOINT_ENV, embed)];
    let rows = &["searx.example.org", "embed.example.org"];

    let detail = refused(&with_embed("http://embed.example.org:11434/v1/embeddings"), rows);
    assert!(detail.contains(EMBED_ENDPOINT_ENV) && detail.contains("https"), "{detail}");
    let detail = refused(&with_embed("https://other.example.org/v1/embeddings"), rows);
    assert!(detail.contains("other.example.org") && detail.contains(EMBED_BROKER), "{detail}");
    let local = "http://127.0.0.1:18711/v1/embeddings";
    let detail =
        refused(&[(ENDPOINT_ENV, SEARX), (EMBED_ENDPOINT_ENV, local), (LOCAL_ENDPOINTS_ENV, DECLARED)], rows);
    assert!(!detail.contains(LOCAL_ENDPOINTS_ENV), "a way out that does not exist: {detail}");

    registers(&with_embed("https://embed.example.org/v1/embeddings"), rows);
}

/// The embed-broker holds the route and only wants a URL it can parse.
#[test]
fn a_brokered_embed_endpoint_needs_no_row_but_must_be_a_url() {
    let with_embed = |embed| [(ENDPOINT_ENV, SEARX), (EMBED_ENDPOINT_ENV, embed), (EMBED_BROKER, "1")];
    registers(&with_embed("http://embed.example.org:11434/v1/embeddings"), &["searx.example.org"]);

    let detail = refused(&with_embed("embed.example.org/v1"), &["searx.example.org"]);
    assert!(detail.contains(EMBED_ENDPOINT_ENV), "{detail}");
}

/// A worker has one broker at most, so a refusal must not send the operator to
/// the second one: `resolve` would only refuse the pair.
#[test]
fn a_broker_is_not_offered_while_the_other_one_is_in_use() {
    let embed = (EMBED_ENDPOINT_ENV, "https://embed.example.org/v1/embeddings");
    let detail = refused(&[(ENDPOINT_ENV, SEARX), embed, (EMBED_BROKER, "1")], &[]);
    assert!(detail.contains(ENDPOINT_ENV) && !detail.contains(SEARCH_BROKER), "{detail}");

    let detail = refused(&[(ENDPOINT_ENV, SEARX), embed, (SEARCH_BROKER, "1")], &[]);
    assert!(detail.contains(EMBED_ENDPOINT_ENV) && !detail.contains(EMBED_BROKER), "{detail}");
}
