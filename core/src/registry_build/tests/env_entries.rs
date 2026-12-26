//! Assembly tests for what the daemon's environment adds to a tool beside its
//! `tool_allowlists` rows (issue 1124): a network entry no row produced, an
//! extra trust anchor that no spawn could use, a value that is not text, and
//! what the `registry.loaded` row says of all that.
//!
//! A file of its own because `tests.rs` is long past the line cap; the fakes
//! are its parent's.

use super::*;

/// A web-research-shaped tool: its search endpoint comes from the daemon's
/// environment (a live literal address), its one row is a `localhost` name,
/// which is dead when the tool is force-routed. No local endpoint is declared.
///
/// The planner must not be told that `localhost` is reachable. Before issue
/// 1124's item 5 it was: "another live entry" was passed in by the caller, who
/// counted declared local endpoints only.
#[test]
fn a_dead_only_row_beside_an_endpoint_from_the_environment_is_not_advertised() {
    let allowlist = |_t: &str| domain_rows(&["localhost"]);
    let ctx = forced_ctx(&allowlist);
    let m = FakeManifest {
        name: "researchy",
        outcome: FakeOutcome::RegisterWithNet(vec![
            "10.0.0.5:8888".to_string(), // the search endpoint, from the environment
            "localhost:443".to_string(), // the row
        ]),
        allowlist: Some(AllowlistDecl { tool: "researchy", kind: EntryKind::Domain }),
        advertise_doc: true,
    };
    let (reg, loaded, docs) = assemble_registry(&[&m], &ctx);

    assert!(reg.lookup("researchy").is_some(), "the endpoint keeps the tool alive");
    let line = docs[0].allowed().expect("declared => advertised");
    assert!(!line.contains("localhost"), "a dead row must not be advertised: {line}");
    assert_eq!(loaded[0].allowlist_len, 1, "withholding is advertisement-only");
}
