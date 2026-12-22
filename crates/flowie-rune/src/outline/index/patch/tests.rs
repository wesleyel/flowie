use crate::{
    State,
    chrome::Metrics,
    outline::{Heights, tests::fixture},
    tests::{commit, window},
};
use flowie_core::BlockKind;

fn compare(s: &mut State) {
    let expected = s.doc.page(None).unwrap();
    assert_eq!(s.rows, expected);
    for (i, row) in s.rows.iter().enumerate() {
        assert_eq!(s.row_by_id.get(&row.id), Some(&i));
        assert_eq!(row.child_count as usize, s.doc.ws.tree.children(row.node).len());
    }
    let m = Metrics::new(365., 720., true, true, false);
    let grid = m.outline_grid(s.prefs.font_size);
    let full = Heights::default();
    full.prepare(s, m, grid);
    s.heights.prepare(s, m, grid);
    for i in 0..s.rows.len() {
        assert_eq!(s.heights.seed(i), full.seed(i), "stale estimate at {i}");
    }
}

#[test]
fn blank_rows_at_either_end_keep_unaffected_notes_and_first_heading_spacing() {
    let mut s = fixture("- # First\n- body\n- Tail");
    let id = s.rows[1].id.clone();
    s.doc.set_note(&id, "保留换行\nreused").unwrap();
    s.refresh(true);
    compare(&mut s);
    let note = s.rows[1].note.as_str().as_ptr();
    for at in [0, 1, 2, 3] {
        s.doc.create(None, at, "").unwrap();
        assert!(s.row_by_id.revision(&s.doc, &s.tree, &s.rows).is_some());
        s.refresh(true);
        compare(&mut s);
        assert_eq!(s.rows[*s.row_by_id.get(&id).unwrap()].note.as_str().as_ptr(), note);
        s.doc.undo();
        s.refresh(true);
        compare(&mut s);
        assert_eq!(s.rows[1].note.as_str().as_ptr(), note);
    }
}

#[test]
fn numbered_rows_and_images_disable_local_updates_until_the_next_plain_projection() {
    for kind in [BlockKind::Numbered, BlockKind::Image] {
        let mut s = fixture("- first\n- middle\n- last");
        let id = s.rows[2].node;
        let original = s.doc.ws.tree.node(id).clone();
        let mut special = original.clone();
        special.kind = kind;
        if kind == BlockKind::Image {
            special.image = format!("{}.png", "ab".repeat(32));
        }
        s.doc.ws.tree.put(special);
        s.doc.ws.commit_with_imports(None, None, None);
        s.refresh(true);
        compare(&mut s);
        s.doc.create(None, 0, "prefix").unwrap();
        assert!(s.row_by_id.revision(&s.doc, &s.tree, &s.rows).is_none());
        s.refresh(true);
        compare(&mut s);
        s.doc.ws.tree.put(original);
        s.doc.ws.commit_with_imports(None, None, None);
        s.refresh(true);
        s.doc.create(None, 0, "next").unwrap();
        assert!(s.row_by_id.revision(&s.doc, &s.tree, &s.rows).is_some());
        s.refresh(true);
        compare(&mut s);
    }
}

#[test]
fn moving_tasks_refreshes_both_ancestor_paths_including_unpainted_edits() {
    let mut s = fixture(&format!(
        "- {}\n  - {}\n    - task\n      - 子任务\n- {}\n- {}\n  - other",
        "第一处".repeat(9),
        "上层".repeat(9),
        "中文".repeat(10),
        "新位置".repeat(7)
    ));
    let ids: Vec<_> = s.rows.iter().map(|r| r.id.clone()).collect();
    for i in [2, 3] {
        s.doc.ws.tree.set_kind(s.rows[i].node, BlockKind::Todo);
    }
    s.doc.ws.tree.set_completed(s.rows[3].node, true);
    s.refresh(true);
    compare(&mut s);
    for i in [5, 4, 1, 6, 0] {
        s.doc.move_to(&ids[2], Some(&ids[i])).unwrap();
        s.refresh(true);
        let slot = *s.row_by_id.get(&ids[i]).unwrap();
        assert_eq!((s.branches[slot].tasks, s.branches[slot].checked), (2, 1));
        compare(&mut s);
        s.doc.undo();
        s.refresh(true);
        s.doc.redo();
        s.refresh(true);
        compare(&mut s);
    }
}

#[test]
fn partial_views_and_out_of_band_changes_use_the_complete_projection() {
    let mut s = fixture("- group\n  - child\n- tail");
    let root = s.rows[0].node;
    let child = s.rows[1].node;
    let tail = s.rows[2].id.clone();
    s.doc.ws.tree.set_collapsed(root, true);
    s.doc.create_after(&tail, "more").unwrap();
    assert!(s.row_by_id.revision(&s.doc, &s.tree, &s.rows).is_none());
    s.refresh(true);
    compare(&mut s);
    assert_eq!(s.rows.len(), 3);
    s.doc.create(Some(&root.to_string()), 0, "hidden").unwrap();
    assert!(s.row_by_id.revision(&s.doc, &s.tree, &s.rows).is_none());
    s.refresh(true);
    compare(&mut s);
    s.doc.ws.tree.set_collapsed(root, false);
    s.doc.ws.tree.set_kind(child, BlockKind::Numbered);
    s.doc.ws.tree.set_kind(root, BlockKind::Numbered);
    s.refresh(true);
    s.doc.create(None, 0, "first").unwrap();
    s.refresh(true);
    compare(&mut s);
    s.doc.ws.tree.set_kind(child, BlockKind::Todo);
    s.doc.ws.tree.set_completed(child, true);
    s.doc.set_hide_completed(true);
    s.refresh(true);
    s.doc.create_after(&tail, "last").unwrap();
    assert!(s.row_by_id.revision(&s.doc, &s.tree, &s.rows).is_none());
    s.refresh(true);
    compare(&mut s);
}

#[test]
fn committed_input_can_precede_a_split_but_an_external_record_cannot() {
    let mut rt = window(fixture("- 文\n- neighbor"), (960., 700.));
    let id = rt.state.rows[0].id.clone();
    rt.update(|s, tx| s.focus(&id, false, None, tx));
    crate::outline::tests::frame(&mut rt);
    commit(&mut rt, "本🙂");
    rt.update(|s, _| {
        assert!(s.rows[0].text.contains("本🙂"));
        s.doc.create_after(&id, "").unwrap();
        assert!(s.row_by_id.revision(&s.doc, &s.tree, &s.rows).is_some());
        s.refresh(true);
        compare(s);
        s.doc.set_note(&id, "incoming").unwrap();
        s.doc.create_after(&id, "another").unwrap();
        assert!(s.row_by_id.revision(&s.doc, &s.tree, &s.rows).is_none());
        s.refresh(true);
        compare(s);
        assert_eq!(s.rows[0].note, "incoming");
    });
}
