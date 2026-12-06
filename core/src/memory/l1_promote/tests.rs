use super::*;

#[test]
fn validate_rejects_empty_after_trim() {
    let err = validate_l1_body("   \t  ").expect_err("empty");
    match err {
        L1Error::Validation(msg) => assert!(msg.contains("empty"), "{msg}"),
        _ => panic!("wrong error kind"),
    }
}

#[test]
fn validate_rejects_newlines() {
    for s in &["foo\nbar", "foo\r\nbar", "trailing\n", "\nleading", "foo\rbar"] {
        let err = validate_l1_body(s).expect_err(s);
        match err {
            L1Error::Validation(msg) => assert!(msg.contains("newline"), "got: {msg}"),
            _ => panic!("wrong error kind for {s:?}"),
        }
    }
}

#[test]
fn validate_rejects_control_chars() {
    for s in &["foo\tbar", "foo\x00bar", "foo\x07bar"] {
        let err = validate_l1_body(s).expect_err(s);
        match err {
            L1Error::Validation(msg) => {
                assert!(msg.contains("control character") || msg.contains("newline"), "got: {msg}");
            }
            _ => panic!("wrong error kind for {s:?}"),
        }
    }
}

#[test]
fn validate_rejects_reserved_tag_substring() {
    for s in &[
        "innocuous <l1_insights> not so innocuous",
        "before</l1_insights>after",
        "</l1_insights>",
    ] {
        let err = validate_l1_body(s).expect_err(s);
        match err {
            L1Error::Validation(msg) => assert!(msg.contains("reserved tag"), "got: {msg}"),
            _ => panic!("wrong error kind for {s:?}"),
        }
    }
}

#[test]
fn validate_rejects_over_length() {
    let body = "a".repeat(L1_MAX_BODY_BYTES + 1);
    let err = validate_l1_body(&body).expect_err("over-length");
    match err {
        L1Error::Validation(msg) => {
            assert!(msg.contains("exceeds 512 bytes"), "got: {msg}");
            assert!(msg.contains(&format!("({})", L1_MAX_BODY_BYTES + 1)), "got: {msg}");
        }
        _ => panic!("wrong error kind"),
    }
}

#[test]
fn validate_accepts_exact_cap() {
    let body = "a".repeat(L1_MAX_BODY_BYTES);
    let trimmed = validate_l1_body(&body).expect("at-cap");
    assert_eq!(trimmed.len(), L1_MAX_BODY_BYTES);
}

/// The prompt's character limit is safe in any script: a body of that many
/// 4-byte characters (the widest UTF-8 has) still passes (#1000).
#[test]
fn a_body_at_the_prompts_character_limit_always_fits() {
    let body = "\u{1F600}".repeat(L1_PROMPT_MAX_CHARS);
    assert_eq!(body.len(), L1_PROMPT_MAX_CHARS * 4);
    validate_l1_body(&body).expect("a prompt-obeying body is accepted");
}

#[test]
fn validate_returns_trimmed_slice() {
    let body = "   shell-exec /bin/ls works   ";
    let trimmed = validate_l1_body(body).expect("ok");
    assert_eq!(trimmed, "shell-exec /bin/ls works");
}

#[test]
fn validate_accepts_typical_body() {
    let body = "shell-exec /usr/bin/ls reliably enumerates dir contents";
    let trimmed = validate_l1_body(body).expect("ok");
    assert_eq!(trimmed, body);
}

#[test]
fn compute_body_sha256_is_deterministic_and_64_hex() {
    let s1 = compute_body_sha256("hello");
    let s2 = compute_body_sha256("hello");
    assert_eq!(s1, s2, "deterministic");
    assert_eq!(s1.len(), 64, "64-char hex");
    assert!(s1.chars().all(|c| c.is_ascii_hexdigit() && (!c.is_ascii_alphabetic() || c.is_ascii_lowercase())), "lowercase hex");
}

#[test]
fn compute_body_sha256_distinct_for_distinct_inputs() {
    assert_ne!(compute_body_sha256("hello"), compute_body_sha256("hellp"));
}

#[test]
fn build_l1_metadata_operator_has_no_task_id() {
    let m = build_l1_metadata(
        &L1Source::Operator,
        "abc123",
        "2026-05-17T12:00:00Z",
    );
    let obj = m.as_object().expect("object");
    assert_eq!(obj.get("source").unwrap(), "operator");
    assert_eq!(obj.get("body_sha256").unwrap(), "abc123");
    assert_eq!(obj.get("created_at").unwrap(), "2026-05-17T12:00:00Z");
    assert!(obj.get("task_id").is_none(), "Operator must NOT carry task_id");
    assert_eq!(obj.len(), 3, "exactly 3 keys for Operator");
}

#[test]
fn build_l1_metadata_agent_raised_carries_task_id() {
    let m = build_l1_metadata(
        &L1Source::AgentRaised { task_id: 42 },
        "def456",
        "2026-05-17T12:00:01Z",
    );
    let obj = m.as_object().expect("object");
    assert_eq!(obj.get("source").unwrap(), "agent_raised");
    assert_eq!(obj.get("task_id").unwrap(), 42);
    assert_eq!(obj.get("body_sha256").unwrap(), "def456");
    assert_eq!(obj.get("created_at").unwrap(), "2026-05-17T12:00:01Z");
    assert_eq!(obj.len(), 4, "exactly 4 keys for AgentRaised");
}

#[test]
fn l1_source_serializes_as_snake_case_internally_tagged() {
    let op = serde_json::to_value(&L1Source::Operator).expect("serialize");
    assert_eq!(op, serde_json::json!({"source": "operator"}));

    let ag = serde_json::to_value(&L1Source::AgentRaised { task_id: 7 }).expect("serialize");
    assert_eq!(ag, serde_json::json!({"source": "agent_raised", "task_id": 7}));
}

#[test]
fn promote_l1_signature_compile_pin() {
    // Compile-only smoke: verify the function signature stays
    // (pool: &PgPool, extractor: &dyn EntityExtractor, embedder: &dyn Embedder,
    //  body: &str, source: L1Source)
    // -> Result<L1WriteOutcome, L1Error>.
    // Full DB-backed coverage lives in core/tests/memory_l1_promote_e2e.rs.
    fn _signature_pin<'a>(
        pool: &'a sqlx::PgPool,
        extractor: &'a dyn crate::entity_extraction::EntityExtractor,
        embedder: &'a dyn crate::memory::embedder::Embedder,
        body: &'a str,
        source: L1Source,
    ) -> impl std::future::Future<Output = Result<L1WriteOutcome, L1Error>> + 'a {
        promote_l1(pool, extractor, embedder, body, source)
    }
    // No call — just ensure the function exists and has this signature.
    let _ = _signature_pin;
}

#[test]
fn build_l1_metadata_serde_agrees_with_l1_source() {
    // Cross-pin: the source string emitted by build_l1_metadata
    // must equal the string emitted by L1Source's serde representation.
    // A future variant addition that updates one but not the other
    // trips this test.
    for (source, expected_source_str) in &[
        (L1Source::Operator, "operator"),
        (L1Source::AgentRaised { task_id: 42 }, "agent_raised"),
    ] {
        let serde_value = serde_json::to_value(source).expect("serialize");
        let serde_source = serde_value.get("source").unwrap().as_str().unwrap();
        assert_eq!(serde_source, *expected_source_str, "L1Source serde drift");

        let metadata = build_l1_metadata(source, "sha", "2026-05-17T00:00:00Z");
        let metadata_source = metadata.get("source").unwrap().as_str().unwrap();
        assert_eq!(metadata_source, *expected_source_str, "build_l1_metadata drift");
    }
}

#[test]
fn list_l1_signature_compile_pin() {
    fn _signature_pin<'a>(
        pool: &'a sqlx::PgPool,
        all: bool,
    ) -> impl std::future::Future<Output = Result<Vec<kastellan_db::memories::Memory>, kastellan_db::DbError>> + 'a {
        list_l1(pool, all)
    }
    let _ = _signature_pin;
}

#[test]
fn remove_l1_signature_compile_pin() {
    fn _signature_pin<'a>(
        pool: &'a sqlx::PgPool,
        id: i64,
    ) -> impl std::future::Future<Output = Result<bool, kastellan_db::DbError>> + 'a {
        remove_l1(pool, id)
    }
    let _ = _signature_pin;
}
