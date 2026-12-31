use super::*;

fn advertised() -> Vec<(String, String)> {
    [("mail", "mail.get_message"), ("mail", "mail.get_attachment_text"), ("mail", "mail.search"), ("sift", "sift.run")]
        .iter()
        .map(|(t, m)| (t.to_string(), m.to_string()))
        .collect()
}

#[test]
fn unset_knobs_give_the_defaults() {
    let cfg = sift_config(None, None, None, None, &advertised()).unwrap();
    assert_eq!(cfg, SiftConfig::default());
    assert_eq!((cfg.max_reads, cfg.batch, cfg.max_pages), (64, 8, 5));
    assert_eq!(cfg.read_methods, vec!["mail.get_message", "mail.get_attachment_text", "handoff.fetch"]);
}

#[test]
fn a_bad_max_reads_names_its_key() {
    for bad in ["0", "-1", "abc", ""] {
        let e = sift_config(Some(bad), None, None, None, &advertised()).unwrap_err();
        assert!(e.contains("KASTELLAN_SIFT_MAX_READS"), "{bad:?}: {e}");
    }
    assert_eq!(sift_config(Some(" 128 "), None, None, None, &advertised()).unwrap().max_reads, 128);
}

#[test]
fn an_unknown_read_method_names_its_key() {
    let e = sift_config(None, None, None, Some("mail.nope"), &advertised()).unwrap_err();
    assert!(e.contains("KASTELLAN_SIFT_READ_METHODS") && e.contains("mail.nope"), "{e}");
    // The method may be spelled right and its tool refused at boot: this error
    // is the last line the daemon logs, so it points at the one with the cause.
    assert!(e.contains("worker misconfigured; skipping"), "{e}");
}

#[test]
fn sift_and_skills_are_refused_even_when_advertised() {
    for bad in ["sift.run", "mail.get_message,sift.run", "x.invoke_skill"] {
        let e = sift_config(None, None, None, Some(bad), &advertised()).unwrap_err();
        assert!(e.contains("KASTELLAN_SIFT_READ_METHODS"), "{bad}: {e}");
    }
}

#[test]
fn the_list_is_trimmed_and_handoff_fetch_is_always_known() {
    let cfg = sift_config(None, None, None, Some(" mail.search , handoff.fetch "), &advertised()).unwrap();
    assert_eq!(cfg.read_methods, vec!["mail.search", "handoff.fetch"]);
    assert!(sift_config(None, None, None, Some(" , "), &advertised()).is_err(), "an empty list");
}

#[test]
fn unset_the_defaults_keep_only_what_is_advertised() {
    // No mail worker: a default `mail.*` read would fail at dispatch on every item (#956).
    assert_eq!(sift_config(None, None, None, None, &[]).unwrap().read_methods, vec!["handoff.fetch"]);
    let one = [("mail".to_string(), "mail.get_message".to_string())];
    assert_eq!(sift_config(None, None, None, None, &one).unwrap().read_methods, vec!["mail.get_message", "handoff.fetch"]);
}

#[test]
fn the_sift_entry_in_tools_lists_the_reads_it_runs_with() {
    let cfg = sift_config(None, None, None, Some("mail.search,handoff.fetch"), &advertised()).unwrap();
    let doc = crate::prompt_assembly::assemble::render_tool_doc(&advertised_tool(&cfg));
    assert!(doc.starts_with("- sift (method: sift.run): "), "{doc}");
    assert!(doc.ends_with("  allowed: a read may use only: `mail.search`, `handoff.fetch`\n"), "{doc}");
}

/// One item per call is allowed (the operator's way back to full isolation
/// between items); more than [`MAX_BATCH`] is not.
#[test]
fn a_bad_batch_names_its_key() {
    for bad in ["0", "-1", "abc", "", "17"] {
        let e = sift_config(None, Some(bad), None, None, &advertised()).unwrap_err();
        assert!(e.contains("KASTELLAN_SIFT_BATCH"), "{bad:?}: {e}");
    }
    for (good, n) in [("1", 1), (" 16 ", 16)] {
        assert_eq!(sift_config(None, Some(good), None, None, &advertised()).unwrap().batch, n);
    }
}

/// One page per sift is allowed (how a sift worked before it followed the
/// pages of its search); more than [`MAX_PAGES`] is not.
#[test]
fn a_bad_max_pages_names_its_key() {
    for bad in ["0", "-1", "abc", "", "21"] {
        let e = sift_config(None, None, Some(bad), None, &advertised()).unwrap_err();
        assert!(e.contains("KASTELLAN_SIFT_MAX_PAGES"), "{bad:?}: {e}");
    }
    for (good, n) in [("1", 1), (" 20 ", 20)] {
        assert_eq!(sift_config(None, None, Some(good), None, &advertised()).unwrap().max_pages, n);
    }
}
