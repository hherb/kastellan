use super::*;
use serde_json::json;

fn template_meta(name: &str, desc: &str, params: serde_json::Value) -> serde_json::Value {
    json!({
        "trust": "user_approved",
        "template": {
            "name": name,
            "description": desc,
            "parameters": params,
            "steps": [
                { "tool": "shell-exec", "method": "shell.exec",
                  "parameters": { "argv": ["echo", "{{x}}"] } }
            ]
        }
    })
}

#[test]
fn parse_well_formed_projects_name_desc_params() {
    let meta = template_meta(
        "summarise_repo_readme",
        "Read a repo's README and return a short summary.",
        json!([{ "name": "repo_path", "description": "absolute path to the repo" }]),
    );
    let s = parse_surfaced_skill(&meta).expect("well-formed template parses");
    assert_eq!(s.name, "summarise_repo_readme");
    assert_eq!(s.description, "Read a repo's README and return a short summary.");
    assert_eq!(s.params.len(), 1);
    assert_eq!(s.params[0].name, "repo_path");
    assert_eq!(s.params[0].description, "absolute path to the repo");
}

#[test]
fn parse_zero_param_skill_yields_empty_params() {
    let meta = template_meta("run_tests", "Run the suite.", json!([]));
    let s = parse_surfaced_skill(&meta).expect("zero-param template parses");
    assert!(s.params.is_empty());
}

#[test]
fn parse_missing_template_key_is_none() {
    let meta = json!({ "trust": "user_approved", "source": "agent_raised" });
    assert!(parse_surfaced_skill(&meta).is_none());
}

#[test]
fn parse_template_null_is_none() {
    // `template` key present but null — a state direct SQL could produce.
    let meta = json!({ "trust": "user_approved", "template": null });
    assert!(parse_surfaced_skill(&meta).is_none());
}

#[test]
fn parse_undeserialisable_template_is_none() {
    // `parameters` is a string, not an array of L3Param → from_value fails.
    let meta = json!({
        "template": { "name": "x", "description": "y", "parameters": "nope", "steps": [] }
    });
    assert!(parse_surfaced_skill(&meta).is_none());
}

#[test]
fn is_surfaceable_only_approved_and_pinned() {
    assert!(is_surfaceable(SkillTrust::UserApproved));
    assert!(is_surfaceable(SkillTrust::Pinned));
    assert!(!is_surfaceable(SkillTrust::Untrusted));
}

#[test]
fn surfaceable_markers_match_is_surfaceable() {
    // The SQL push-down list and the Rust gate predicate MUST agree:
    // every marker the loader asks the DB for must be surfaceable, and
    // the untrusted marker must never appear in it. Pins the two in
    // sync so the perf-fix SQL filter can't drift from `is_surfaceable`.
    let markers = surfaceable_trust_markers();
    for m in markers {
        assert!(
            is_surfaceable(SkillTrust::from_metadata_str(m)),
            "marker {m:?} pushed to SQL but not surfaceable in Rust"
        );
    }
    assert!(
        !markers.contains(&SkillTrust::Untrusted.as_str()),
        "untrusted marker must never be in the surfaceable SQL filter"
    );
}

fn skill(name: &str, desc: &str, params: &[(&str, &str)]) -> SurfacedSkill {
    SurfacedSkill {
        name: name.into(),
        description: desc.into(),
        params: params
            .iter()
            .map(|(n, d)| L3Param { name: (*n).into(), description: (*d).into() })
            .collect(),
        invocable: false,
        python: false,
    }
}

#[test]
fn render_skill_entry_tags_invocable_pinned_skill() {
    let skill = SurfacedSkill {
        name: "do_thing".into(),
        description: "d".into(),
        params: vec![],
        invocable: true,
        python: false,
    };
    let out = render_skill_entry(&skill);
    assert!(out.contains("[invocable]"), "pinned skill is tagged: {out}");
}

#[test]
fn render_skill_entry_no_tag_for_reference_only() {
    let skill = SurfacedSkill {
        name: "ref_only".into(),
        description: "d".into(),
        params: vec![],
        invocable: false,
        python: false,
    };
    assert!(!render_skill_entry(&skill).contains("[invocable]"));
}

#[test]
fn parse_surfaced_skill_marks_invocable_from_pinned_trust() {
    let md = serde_json::json!({
        "trust": "pinned",
        "template": {"name":"s","description":"d","parameters":[],"steps":[]}
    });
    assert!(parse_surfaced_skill(&md).unwrap().invocable);
    let md2 = serde_json::json!({
        "trust": "user_approved",
        "template": {"name":"s","description":"d","parameters":[],"steps":[]}
    });
    assert!(!parse_surfaced_skill(&md2).unwrap().invocable);
}

#[test]
fn render_entry_with_params() {
    let s = skill("foo", "does foo.", &[("x", "the x"), ("y", "the y")]);
    assert_eq!(render_skill_entry(&s), "- foo: does foo.\n  params: x (the x), y (the y)\n");
}

#[test]
fn render_entry_zero_params_omits_params_line() {
    let s = skill("bar", "does bar.", &[]);
    assert_eq!(render_skill_entry(&s), "- bar: does bar.\n");
}

#[test]
fn cap_surfaced_honours_row_cap() {
    let skills = vec![skill("a", "a.", &[]), skill("b", "b.", &[]), skill("c", "c.", &[])];
    let capped = cap_surfaced(skills, 2, 4096);
    assert_eq!(capped.len(), 2);
    assert_eq!(capped[0].name, "a");
    assert_eq!(capped[1].name, "b");
}

#[test]
fn cap_surfaced_honours_byte_cap() {
    // cap_bytes set to exactly one entry's rendered length admits one.
    let one = render_skill_entry(&skill("a", "a.", &[])).len();
    let skills = vec![skill("a", "a.", &[]), skill("b", "b.", &[])];
    let capped = cap_surfaced(skills, 16, one);
    assert_eq!(capped.len(), 1);
}

#[test]
fn cap_surfaced_single_oversized_entry_returns_empty() {
    // The first (and only) entry already exceeds the byte budget alone:
    // bytes_used(0) + entry_bytes > cap_bytes ⇒ break before any push.
    let s = skill("a", "a.", &[]);
    let entry_len = render_skill_entry(&s).len();
    let capped = cap_surfaced(vec![s], 16, entry_len - 1);
    assert!(capped.is_empty(), "over-budget single entry must not sneak in");
}

#[test]
fn cap_surfaced_zero_caps_return_empty() {
    let skills = vec![skill("a", "a.", &[])];
    assert!(cap_surfaced(skills.clone(), 0, 4096).is_empty());
    assert!(cap_surfaced(skills, 16, 0).is_empty());
}

#[test]
fn caps_pinned_to_documented_defaults() {
    assert_eq!(L3_SKILLS_CAP_ROWS, 16);
    assert_eq!(L3_SKILLS_CAP_BYTES, 4096);
}

/// #1065: a Python skill surfaces its declared params, tagged `[python]` so
/// the planner sends them in `params`; one stored before #1065 has none.
#[test]
fn surfaces_python_skill_with_its_declared_params() {
    let mut meta = serde_json::json!({
        "kind": "python",
        "trust": "user_approved",
        "python": {"name": "say_hi", "description": "prints hi", "code": "print('hi')\n"}
    });
    let s = parse_surfaced_skill(&meta).expect("python skill surfaces");
    assert_eq!(s.name, "say_hi");
    assert_eq!(s.description, "prints hi");
    assert!(s.python && s.params.is_empty(), "{s:?}");
    assert!(!s.invocable, "user_approved is not autonomously invocable");

    meta["python"]["parameters"] = serde_json::json!([{"name": "who", "description": "whom to greet"}]);
    let s = parse_surfaced_skill(&meta).expect("surfaces");
    assert_eq!(s.params, [L3Param { name: "who".into(), description: "whom to greet".into() }]);
    assert_eq!(render_skill_entry(&s), "- say_hi [python]: prints hi\n  params: who (whom to greet)\n");
}

/// A templated skill is not tagged.
#[test]
fn a_templated_skill_is_not_tagged_python() {
    let s = SurfacedSkill { name: "t".into(), description: "d".into(), params: vec![], invocable: true, python: false };
    assert_eq!(render_skill_entry(&s), "- t [invocable]: d\n");
}

#[test]
fn pinned_python_skill_is_invocable() {
    let meta = serde_json::json!({
        "kind": "python", "trust": "pinned",
        "python": {"name": "p", "description": "d", "code": "pass\n"}
    });
    let s = parse_surfaced_skill(&meta).expect("surfaces");
    assert!(s.invocable);
}

#[test]
fn python_skill_render_never_exposes_code() {
    let meta = serde_json::json!({
        "kind": "python", "trust": "pinned",
        "python": {"name": "p", "description": "d", "code": "SECRET_SOURCE_MARKER\n"}
    });
    let s = parse_surfaced_skill(&meta).expect("surfaces");
    let rendered = render_skill_entry(&s);
    assert!(!rendered.contains("SECRET_SOURCE_MARKER"), "code must never surface");
}

#[test]
fn malformed_python_payload_is_skipped() {
    // missing description/code → from_value fails → None (fail-safe)
    let meta = serde_json::json!({"kind": "python", "python": {"name": "x"}});
    assert!(parse_surfaced_skill(&meta).is_none());
}
