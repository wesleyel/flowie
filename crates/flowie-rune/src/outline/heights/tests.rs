use super::*;
use crate::outline::tests::{fixture, frame, rect};
use crate::tests::{commit, window};

fn update(s: &State, width: f32) -> (u64, u64) {
    let m = Metrics::new(width, 720., width < 760., width < 760., false);
    s.heights.prepare(s, m, m.outline_grid(s.prefs.font_size))
}

#[test]
fn paragraph_estimates_keep_wide_text_notes_and_explicit_breaks_distinct() {
    let font = scaled(15., 15., 24., 400.);
    assert_eq!(lines("一二三四五六七八九十", 150., font, false), 1.);
    assert_eq!(lines("一二三四五六七八九十甲", 150., font, false), 2.);
    assert_eq!(lines("abcdefghijklmnop", 150., font, false), 1.);
    assert_eq!(lines("abc\n\nxyz\n", 150., font, true), 4.);
    assert!(lines("前缀 mixed words 双语🌍", 90., font, false) > 1.);
    assert!(lines("行首\t长文本", 50., font, true) > 1.);
}

#[test]
fn cached_body_width_matches_full_layout_and_expires_on_content_changes() {
    let mut s = fixture("- English 中文😀\n- folder\n  - 宽度\n- {{query is:todo}}\n- ## section");
    let id = s.rows[0].id.clone();
    let compare = |s: &mut State| {
        for width in [360., 820., 1220.] {
            for size in [14., 15.5, 22.] {
                s.prefs.font_size = size;
                let m = Metrics::new(width, 720., width < 760., width < 760., false);
                let grid = m.outline_grid(size);
                s.heights.prepare(s, m, grid);
                for (i, row) in s.rows.iter().enumerate() {
                    assert_eq!(s.heights.seed(i), estimate(s, row, m, grid, i));
                }
            }
        }
    };
    assert!(s.rows[0].width.units().is_some());
    assert!(s.rows[1].width.units().is_some());
    compare(&mut s);
    for text in ["短句".repeat(40), "x".repeat(600), "a\tb".into(), "two\nlines".into(), "again".into()] {
        s.doc.set_text(&id, &text).unwrap();
        s.refresh(true);
        compare(&mut s);
    }
    s.doc.set_note(&id, "line 1\nline 2").unwrap();
    s.refresh(true);
    assert!(s.rows[0].width.units().is_none());
    compare(&mut s);
}

#[test]
fn cached_parent_width_respects_progress_and_child_count_during_filtering() {
    let mut s = fixture("- parent\n  - task one\n  - task two\n  - task three");
    let parent = s.rows[0].node;
    let tree = &mut s.doc.ws.tree;
    for task in &s.rows[1..] {
        tree.set_kind(task.node, flowie_core::BlockKind::Todo);
    }
    tree.set_completed(s.rows[1].node, true);
    tree.set_text(parent, &"中文测试 ABC ".repeat(8));
    s.refresh(true);
    assert_eq!((s.branches[0].tasks, s.branches[0].checked), (3, 1));
    for (filter, collapsed) in [("", false), ("task", false), ("task two", true), ("", true)] {
        s.doc.ws.tree.set_collapsed(parent, collapsed);
        s.filter = filter.into();
        s.refresh(true);
        assert_eq!(s.rows[0].collapsed, collapsed || !filter.is_empty());
        assert!(s.rows[0].width.units().is_some());
        for width in [340., 530., 710., 960., 1280.] {
            for touch in [false, true] {
                let m = Metrics::new(width, 720., width < 760., touch, false);
                let grid = m.outline_grid(s.prefs.font_size);
                s.heights.prepare(&s, m, grid);
                assert_eq!(s.heights.seed(0), estimate(&s, &s.rows[0], m, grid, 0));
            }
        }
    }
}

#[test]
fn appends_keep_the_virtual_prefix_version_but_reorders_invalidate_it() {
    let mut s = fixture("- First\n- Second");
    let versions = update(&s, 940.);
    s.doc.import_text("- Third", None).unwrap();
    s.refresh(true);
    assert_eq!(s.rows.len(), 3);
    assert_eq!(update(&s, 940.), versions);
    assert_eq!(s.heights.0.borrow().map.sums.len(), 3);
    let old = s.rows.clone();
    s.rows.swap(1, 2);
    s.heights.project(&old, &s.branches, &s.rows, &s.branches);
    assert_ne!(update(&s, 940.).0, versions.0);
}

#[test]
fn page_keys_use_measured_heights_and_clamp_at_both_ends() {
    let mut s = fixture(&"- A\n".repeat(10));
    assert_eq!(s.heights.page_target(0, true), None);
    update(&s, 940.);
    s.heights.viewport(55., 90.);
    assert_eq!(s.heights.page_target(0, true), Some(3));
    s.heights.measured(1, 85., 150.);
    assert_eq!(s.heights.page_target(0, true), Some(1));
    assert_eq!(s.heights.page_target(1, true), Some(2));
    assert_eq!(s.heights.page_target(3, false), Some(1));
    assert_eq!(s.heights.page_target(0, false), Some(0));
    assert_eq!(s.heights.page_target(9, true), Some(9));
    assert_eq!(s.heights.page_target(10, true), None);
}

#[test]
fn folding_splices_the_map_and_preserves_measurements_at_both_ends() {
    let mut s = fixture("- Start\n- Parent\n  - Child\n- ## Tail");
    let parent = s.rows[1].id.clone();
    let initial = update(&s, 940.);
    s.heights.measured(0, 0., 38.);
    s.heights.measured(3, 98., 71.);
    assert_eq!(initial, update(&s, 940.));
    s.doc.set_collapsed(&parent, true).unwrap();
    s.refresh(true);
    assert_ne!(initial, update(&s, 940.));
    {
        let index = s.heights.0.borrow();
        assert_eq!(index.map.sums.len(), 3);
        assert_eq!(index.map.sums.get(0), 38.);
        assert_eq!(index.map.sums.get(2), 71.);
        assert_eq!(index.map.sums.find(index.map.sums.prefix(2)), (2, 0.));
    }
    s.doc.set_collapsed(&parent, false).unwrap();
    s.refresh(true);
    update(&s, 940.);
    assert_eq!(s.heights.0.borrow().map.sums.get(3), 71.);
}

#[test]
fn typing_corrects_only_the_measured_row_and_reflow_refreshes_offscreen_seeds() {
    let mut s = fixture(&format!("- Text\n{}- {}", "- Plain\n".repeat(230), "宽度变化".repeat(32)));
    let last = s.rows.len() - 1;
    let first = s.rows[0].id.clone();
    s.doc.set_note(&first, "line one\nline two").unwrap();
    s.refresh(true);
    let mut rt = window(s, (1060., 560.));
    frame(&mut rt);
    let initial = rt.state.heights.0.borrow().version;
    let desktop = rt.state.heights.seed(last);
    let original = rt.state.heights.0.borrow().map.sums.get(0);
    assert!(original > 60.);
    assert!(rt.find(&rt.state.rows[last].id).is_none());
    rt.update(|s, tx| s.focus(&first, false, None, tx));
    frame(&mut rt);
    commit(&mut rt, &"中文编辑".repeat(55));
    frame(&mut rt);
    {
        let index = rt.state.heights.0.borrow();
        assert_eq!(index.version, initial);
        let measured = index.map.sums.get(0);
        assert!(measured > original + 24.);
        assert!((measured - f64::from(rect(&rt, &first)[3])).abs() < 0.5);
    }
    rt.set_viewport((370., 620.), 1.25);
    frame(&mut rt);
    let phone_text = rt.state.heights.seed(last);
    assert!(phone_text > desktop);
    rt.update(|s, _| s.prefs.font_size = 22.);
    frame(&mut rt);
    assert!(rt.state.heights.seed(last) > phone_text);
}

#[test]
fn long_page_history_returns_to_the_same_row_after_resizing() {
    let s = fixture(&format!("- Topic\n  - Child\n{}", format!("- {}\n- Short\n", "换行".repeat(34)).repeat(140)));
    let topic = s.rows[0].id.clone();
    let target = s.rows[219].id.clone();
    let mut rt = window(s, (960., 610.));
    rt.update(|s, tx| tx.scroll_key_to(s.row_key(&target), -7.));
    frame(&mut rt);
    let before = rt.state.heights.anchor(&rt.state).unwrap();
    assert_eq!(before.key, target);
    assert!((before.local_offset - 7.).abs() < 1.);
    rt.update(|s, tx| s.go(Some(topic.clone()), tx));
    frame(&mut rt);
    rt.set_viewport((420., 670.), 1.);
    rt.update(|s, tx| s.move_history(true, tx));
    frame(&mut rt);
    let y = rect(&rt, &target)[1] - rect(&rt, "page-scroll")[1];
    assert!((y + 7.).abs() < 1., "wrong row displacement after reflow: {y}");
    let last = rt.state.rows.last().unwrap().id.clone();
    rt.update(|s, tx| s.focus(&last, false, None, tx));
    for _ in 0..8 {
        frame(&mut rt);
    }
    let (_, y) = rt.find(&crate::edit::field(&last, false)).expect("last editor was not mounted");
    assert!((50.0..670.).contains(&y));
}
