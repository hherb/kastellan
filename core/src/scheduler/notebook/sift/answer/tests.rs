use super::*;

/// Task 9, whose conversation is task 5, with `plans` as this run's.
pub(super) fn ctx(plans: Vec<PlanRecord>) -> TaskContext {
    TaskContext {
        task_id: 9,
        lane: kastellan_db::tasks::Lane::Fast,
        instruction: String::new(),
        classification_floor: DataClass::Public,
        classification_floor_source: crate::scheduler::inner_loop::ClassificationFloorSource::Default,
        classification_floor_signals: vec![],
        plans,
        advisories: vec![],
        blocks: vec![],
        plan_count: 0,
        max_plans: 5,
        deadline: None,
        resolved_asks: Vec::new(),
        origin: None,
        conversation: Vec::new(),
        conversation_task_ids: Some(vec![5]),
    }
}

/// #1015: looked-at and not-yet-looked-at items are counted once per
/// list. A chain's links add up; a chain cut short (the cap, an unreadable
/// link) leaves its tail unread; separate sifts over one list overlap; a sift
/// over another list, or an earlier turn's ref, counts on its own.
#[test]
fn coverage_counts_each_list_once() {
    let list = |step| Some(format!("9:step {step}:"));
    let link = |step, from, looked_at, remaining| Link { name: String::new(), continues: None, list: list(step), from, looked_at, remaining, more_pages: false };
    let chain = [link(1, 0, 30, 50), link(1, 30, 30, 20), link(1, 60, 20, 0)];
    assert_eq!(coverage(&chain), (80, 0));
    assert_eq!(coverage(&chain[..2]), (60, 20), "the last link left out: its span is unread");
    assert_eq!(coverage(&[link(1, 0, 30, 50), link(1, 0, 30, 50)]), (30, 50), "two sifts over one list's first 30");
    assert_eq!(coverage(&[link(1, 0, 30, 50), link(1, 50, 10, 20)]), (40, 40), "a gap stays unread");
    assert_eq!(coverage(&[link(1, 0, 30, 50), link(2, 0, 5, 75)]), (35, 125), "two lists");
    let earlier = Link { name: String::new(), continues: None, list: None, from: 0, looked_at: 4, remaining: 0, more_pages: false };
    assert_eq!(coverage(&[link(1, 0, 30, 50), earlier]), (34, 50), "an earlier turn's ref: its own");
    assert_eq!(coverage(&[]), (0, 0));
}

/// Issue 1026 (d): sifts A, B and C each looked at all 50 items of step 1;
/// D, another question over the same list, stopped on the ceiling having
/// looked at none. Coverage says nothing is unread, so a line names D. A
/// chain's earlier link stopped too — its next link went on — and a table
/// of one question has the note's count alone.
#[test]
fn a_question_that_stopped_part_way_gets_its_own_line() {
    let link = |n: u32, continues: Option<u32>, from, looked_at, remaining| Link {
        name: format!("sb:9:{n}"),
        continues: continues.map(|c| format!("sb:9:{c}")),
        list: Some("9:step 1:".into()),
        from,
        looked_at,
        remaining,
        more_pages: false,
    };
    let links = [link(1, None, 0, 50, 0), link(2, None, 0, 50, 0), link(3, None, 0, 50, 0), link(4, None, 0, 0, 50)];
    assert_eq!(coverage(&links), (50, 0));
    assert_eq!(stop_lines(&links), ["(sift sb:9:4 stopped after 0 of its 50 items)"]);

    let chain = [link(5, None, 0, 30, 20), link(6, Some(5), 30, 10, 10), link(7, None, 0, 50, 0)];
    assert_eq!(stop_lines(&chain), ["(sift sb:9:6 stopped after 40 of its 50 items)"], "the chain's last link, not its first");
    assert!(stop_lines(&chain[..2]).is_empty(), "one question: the note says it");
    assert!(stop_lines(&[]).is_empty());
}

/// Review finding: the cap is on the refs named, so the last of a chain
/// of nine shows all nine; a ref past it is the one refused, and a ref
/// written `sb:9:04` finds its chain.
#[test]
fn the_cap_is_on_refs_named_and_a_chain_brings_every_link() {
    use super::super::chain::tests::{params, sift_record};
    let plans: Vec<PlanRecord> = (1..=9)
        .map(|n| {
            let continues = (n > 1).then(|| format!("sb:9:{}", n - 1));
            sift_record(params(30 * (n - 1), "x"), serde_json::json!({"scrapbook": format!("sb:9:{n}"), "continues": continues}))
        })
        .collect();
    let all: Vec<String> = (1..=9).map(|n| format!("sb:9:{n}")).collect();
    assert_eq!(table_refs(&plans, &[], &["sb:9:9".into()]), (all.clone(), vec![]));
    assert_eq!(table_refs(&plans, &[], &["sb:9:09".into(), "sb:9:9".into()]).0, all, "canonical, and once");
    let named: Vec<String> = (1..=9).map(|n| format!("sb:7:{n}")).collect();
    let (refs, refused) = table_refs(&plans, &[], &named);
    assert_eq!(refs, named[..TABLE_REFS_MAX]);
    assert_eq!(refused, ["(table sb:7:9 could not be included: a table names at most 8)"]);
    assert_eq!(table_refs(&plans, &[], &["bad".into()]).0, ["bad"], "kept as written for its refusal");
}

#[test]
fn a_body_s_own_markdown_table_is_taken_out() {
    let body = "Six of them:\n\n| date | amount |\n|---|---:|\n| 1 May | 20 |\n\nSee below.";
    assert_eq!(without_own_tables(body), Some("Six of them:\n\nSee below.".into()), "one blank line where the table was (#970)");
    let indented = "a\n  | x |\n  | :-- |\n  | 1 |";
    assert_eq!(without_own_tables(indented), Some("a".into()), "indented, and at the end");
    assert_eq!(without_own_tables("| a |\n|---|\n| 1 |\nAfter."), Some("After.".into()), "prose right after the table stays");
    assert_eq!(without_own_tables("| a |\n|---|\n\nmid\n\n| b |\n|---|\nend"), Some("mid\n\nend".into()), "every table, not only the first");
    // #970: a table inside a fenced code block is the model's example, not a copy of the rows.
    let fenced = "Like this:\n\n```\n| a |\n|---|\n```\n\n| b |\n|---|\n| 1 |";
    assert_eq!(without_own_tables(fenced), Some("Like this:\n\n```\n| a |\n|---|\n```".into()), "only the table outside the fence");
    assert_eq!(without_own_tables("~~~md\n| a |\n|---|\n~~~"), None, "a tilde fence too");
    assert_eq!(without_own_tables("a | b\n| not | a table |\nc"), None, "no delimiter row");
    assert_eq!(without_own_tables("| x |\n| y |"), None, "a second row is not a delimiter");
    assert_eq!(without_own_tables("|---|"), None, "a delimiter alone");
    assert_eq!(without_own_tables("plain prose"), None);
    // The blank lines after a cut table close up only when one is before it.
    assert_eq!(without_own_tables("a\n| x |\n|---|\n\nb"), Some("a\n\nb".into()), "no blank before: the one after stays");
    assert_eq!(without_own_tables("x\n\n| t |\n|---|\n\n\ny"), Some("x\n\ny".into()), "every blank after, not only one");
    // A line opening with an inline code span is no fence.
    assert_eq!(without_own_tables("```sb:9:3``` is the list\n\n| a |\n|---|"), Some("```sb:9:3``` is the list".into()), "inline span");
    assert_eq!(without_own_tables("````\n| a |\n|---|\n````"), None, "a longer fence");
}

#[test]
fn a_row_class_that_does_not_parse_counts_as_secret() {
    let row = |class: &str| Row {
        task_id: 1,
        sift: 1,
        row: 1,
        kind: RowKind::Kept,
        source: serde_json::json!({}),
        fields: serde_json::json!({}),
        classification: class.into(),
    };
    assert_eq!(row_class(&row("Personal")), DataClass::Personal);
    assert_eq!(row_class(&row("personal-ish")), DataClass::Secret);
    assert_eq!(row_class(&row("")), DataClass::Secret);
}

/// #956: an earlier turn's table took its columns from the first row's
/// keys, which come back alphabetical. The turn record keeps the sift's
/// own order; a withheld or unlisted one is `None`. The conversation is
/// rendered by the real view from a real record, so a renamed key on the
/// writing side fails here rather than silently reverting to alphabetical.
#[test]
fn an_earlier_turn_s_fields_come_from_its_record_in_order() {
    use crate::scheduler::conversation::record::{TurnRecord, TurnScrapbook};
    use crate::scheduler::conversation::{view, Turn};
    let scrapbook = |n: u32, fields: &[&str], withheld: bool| TurnScrapbook {
        scrapbook: format!("sb:5:{n}"),
        criterion: if withheld { String::new() } else { "an invoice".into() },
        fields: fields.iter().map(|f| f.to_string()).collect(),
        rows: 2,
        sample_withheld: withheld,
        continues: None,
        from: 0,
        looked_at: None,
        remaining: 0,
        more_pages: false,
        list: None,
    };
    let turn = Turn {
        task_id: 5,
        finished_at: time::OffsetDateTime::from_unix_timestamp(1_757_000_000).unwrap(),
        user: "my invoices".into(),
        answer: "here they are".into(),
        data_class: Some(DataClass::Personal),
        record: Some(TurnRecord {
            calls: vec![],
            omitted_calls: 0,
            data_class: DataClass::Personal,
            scrapbooks: vec![scrapbook(1, &[], true), scrapbook(2, &["vendor", "gross_amount", "id"], false)],
            omitted_scrapbooks: 0,
        }),
    };
    let conversation = view::render(&[turn], view::CONVERSATION_BUDGET).turns;
    assert_eq!(recorded_fields(&conversation, "sb:5:2").unwrap(), ["vendor", "gross_amount", "id"]);
    assert_eq!(recorded_fields(&conversation, "sb:5:1"), None, "withheld: no fields recorded");
    assert_eq!(recorded_fields(&conversation, "sb:5:3"), None, "not listed");
    assert_eq!(recorded_fields(&[], "sb:5:2"), None);
    let blank = [serde_json::json!({"scrapbooks": [{"scrapbook": "sb:5:4", "fields": [], "rows": 0}]})];
    assert_eq!(recorded_fields(&blank, "sb:5:4"), None, "an empty list is no order to keep");
}

/// #956: an earlier turn's ref takes its counts from the conversation's
/// record of it, not its row count; a chain's link that a later included
/// link went on from leaves its rest to that link. A record without
/// counts (stored before them) still counts its rows, a lower bound.
#[test]
fn an_earlier_turns_link_counts_from_its_record() {
    let entry = serde_json::json!({"scrapbook": "sb:5:3", "rows": 1, "continues": "sb:5:2", "from": 30, "looked_at": 30, "remaining": 20});
    let link = Link::of("sb:5:3".into(), Some(&entry), None, None, 1);
    assert_eq!((link.continues.as_deref(), link.from, link.looked_at, link.remaining), (Some("sb:5:2"), 30, 30, 20));
    let old = Link::of("sb:5:4".into(), Some(&serde_json::json!({"scrapbook": "sb:5:4", "rows": 2})), None, None, 2);
    assert_eq!((old.from, old.looked_at, old.remaining), (0, 2, 0));

    let earlier = |n: u32, continues: Option<u32>, from, looked_at, remaining| Link {
        name: format!("sb:5:{n}"),
        continues: continues.map(|c| format!("sb:5:{c}")),
        list: None,
        from,
        looked_at,
        remaining,
        more_pages: false,
    };
    let chain = [earlier(2, None, 0, 30, 50), earlier(3, Some(2), 30, 30, 20)];
    assert_eq!(coverage(&chain), (60, 20), "the rest is the last link's");
    assert_eq!(coverage(&chain[..1]), (30, 50), "the last link left out: the first's rest stands");
    let both = [earlier(2, None, 0, 30, 50), earlier(3, Some(2), 30, 30, 20), earlier(4, None, 0, 10, 5)];
    assert_eq!(stop_lines(&both), ["(sift sb:5:3 stopped after 60 of its 80 items)", "(sift sb:5:4 stopped after 10 of its 15 items)"]);
}

/// Issue 1058: two separate earlier sifts over one list, each 0..30 of 80,
/// looked at 30 and left 50, not 60 and 100: their records' `list` key
/// groups them like this run's sifts. A record without the key keeps
/// today's count, its own list.
#[test]
fn two_earlier_sifts_over_one_list_count_it_once() {
    let entry = |n: u32, list: Option<&str>| {
        let mut e = serde_json::json!({"scrapbook": format!("sb:5:{n}"), "rows": 1, "looked_at": 30, "remaining": 50});
        if let Some(l) = list {
            e["list"] = serde_json::json!(l);
        }
        Link::of(format!("sb:5:{n}"), Some(&e), None, None, 1)
    };
    assert_eq!(entry(2, Some("5:step 1:hits")).list.as_deref(), Some("5:step 1:hits"));
    assert_eq!(coverage(&[entry(2, Some("5:step 1:hits")), entry(3, Some("5:step 1:hits"))]), (30, 50));
    assert_eq!(coverage(&[entry(2, Some("5:step 1:hits")), entry(3, Some("5:step 2:hits"))]), (60, 100), "two lists");
    assert_eq!(coverage(&[entry(2, None), entry(3, None)]), (60, 100), "records stored without the key");
}

/// Issue 1058: this run's link takes its list's key from this run's plans, so
/// it groups with an earlier turn's record of the same list.
#[test]
fn this_runs_link_keys_its_list_from_its_plans() {
    use super::super::chain::{span_of, tests::sift_record};
    let params = serde_json::json!({"over": {"step": 1}, "items": "hits", "keep_if": "x", "fields": ["a"], "from": 30});
    let plans = [sift_record(params, serde_json::json!({"scrapbook": "sb:5:6"}))];
    let link = Link::of("sb:5:6".into(), None, span_of(&plans, "sb:5:6"), None, 0);
    assert_eq!((link.from, link.list.as_deref()), (30, Some("5:step 1:hits")));
}

/// Issue 1157: the note must say when a search goes on past what was looked
/// at. A sift that stopped inside its page left the pages after it, until a
/// later one of the same list went through them; each list speaks for itself.
#[test]
fn pages_left_are_those_after_each_lists_furthest_sift() {
    let link = |list: Option<u32>, from, looked_at, remaining, more_pages| Link {
        name: format!("sb:9:{from}"),
        continues: None,
        list: list.map(|n| format!("9:step {n}:")),
        from,
        looked_at,
        remaining,
        more_pages,
    };
    let stopped = || link(Some(1), 0, 60, 40, true);
    assert!(pages_left(&[stopped()]));
    assert!(!pages_left(&[stopped(), link(Some(1), 60, 70, 0, false)]), "the next sift went to the end");
    assert!(pages_left(&[stopped(), link(Some(1), 60, 40, 0, true)]), "or only to the end of that page");
    assert!(pages_left(&[link(Some(1), 60, 70, 0, false), link(Some(2), 0, 50, 0, true)]), "another list");
    assert!(!pages_left(&[]));

    // An earlier turn's refs without a list key: a chain's last link speaks.
    let mut next = link(None, 60, 70, 0, false);
    next.continues = Some("sb:9:0".into());
    assert!(!pages_left(&[link(None, 0, 60, 40, true), next]));
    assert!(pages_left(&[link(None, 0, 60, 40, true)]));
    let recorded = serde_json::json!({"rows": 1, "looked_at": 50, "more_pages": true});
    assert!(Link::of("sb:5:2".into(), Some(&recorded), None, None, 1).more_pages, "from its record");
    assert!(!Link::of("sb:9:2".into(), Some(&recorded), None, Some(false), 1).more_pages, "this run's own word wins");
}

/// Review of the paging sift: two questions over one search. The one that
/// went through every page made the note silent about the pages the other
/// never saw, so that one gets its line.
#[test]
fn a_question_that_saw_fewer_pages_gets_its_line() {
    let link = |name: &str, list: u32, looked_at, more_pages| Link {
        name: name.into(),
        continues: None,
        list: Some(format!("9:step {list}:")),
        from: 0,
        looked_at,
        remaining: 0,
        more_pages,
    };
    let both = [link("sb:9:2", 1, 50, true), link("sb:9:3", 1, 250, false)];
    assert!(!pages_left(&both), "the list itself was gone through");
    assert_eq!(stop_lines(&both), ["(sift sb:9:2 stopped after 50 items and did not go through the further pages of its search)"]);
    // The furthest sift of a list is the note's to speak for.
    assert!(stop_lines(&[link("sb:9:2", 1, 50, true), link("sb:9:3", 2, 250, false)]).is_empty(), "another list");
    assert!(stop_lines(&[link("sb:9:2", 1, 50, true), link("sb:9:3", 1, 50, true)]).is_empty(), "both as far");
    assert!(stop_lines(&both[..1]).is_empty(), "one question");
}
