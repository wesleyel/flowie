use super::*;
use crate::tests::{Window, click, empty, frame, key, window};
use rune::Key;

fn outline(end: usize) -> (State, Vec<String>) {
    let mut s = empty();
    s.doc.import_text("- 甲\n  - 子项🌲\n- 乙\n- 丙", None).unwrap();
    s.refresh(true);
    let ids: Vec<_> = s.rows.iter().map(|r| r.id.clone()).collect();
    let mut tx = Tx::default();
    s.select(&ids[0], false, &mut tx);
    s.select(&ids[end], true, &mut tx);
    (s, ids)
}

fn menu(rt: &mut Window, id: &str) {
    let (x, y) = rt.find(&format!("row-more-{id}")).unwrap();
    rt.pointer_move(x, y);
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    frame(rt);
    assert!(rt.find("row-menu").is_some());
}

#[test]
fn right_click_on_a_selected_child_copies_and_formats_only_the_subtree_roots() {
    let (s, ids) = outline(2);
    let mut rt = window(s, (1000., 890.));
    menu(&mut rt, &ids[1]);
    assert!(rt.find("row-open").is_none());
    assert!(rt.find("row-toggle-template").is_none());
    assert!(rt.find("row-note").is_none());
    assert_eq!(link_target(&rt.state), Some(ids[0].as_str()));
    click(&mut rt, "row-copy-plain");
    assert_eq!(rt.take_copy_request().unwrap().content().text(), "甲\n\t子项🌲\n乙\n");
    assert_eq!(rt.state.selected.len(), 3);
    menu(&mut rt, &ids[1]);
    click(&mut rt, "row-format");
    click(&mut rt, "row-todo");
    assert_eq!(rt.state.rows.iter().map(|r| r.kind.as_str()).collect::<Vec<_>>(), ["todo", "bullet", "todo", "bullet"]);
    menu(&mut rt, &ids[2]);
    click(&mut rt, "row-complete");
    assert!(rt.state.rows[0].completed && rt.state.rows[2].completed);
    assert!(!rt.state.rows[1].completed && !rt.state.rows[3].completed);
    menu(&mut rt, &ids[1]);
    assert_eq!(Action::Complete.item(&rt.state).zh, "标为未完成");
    key(&mut rt, Key::Escape);
    assert_eq!(rt.state.selection_head.as_ref(), Some(&ids[2]));
}

#[test]
fn a_selected_parent_and_child_form_one_template_and_move_together() {
    let (mut s, ids) = outline(1);
    let mut tx = Tx::default();
    s.open(Panel::Row(ids[1].clone()), &mut tx);
    Action::ToggleTemplate.run(&mut s, &mut tx);
    assert!(s.doc.is_template(&ids[0]));
    assert!(!s.doc.is_template(&ids[1]));
    s.select(&ids[2], true, &mut tx);
    for action in [Action::MoveTo, Action::MirrorTo] {
        for (clicked, count) in [(1, 2), (3, 1)] {
            s.open(Panel::Row(ids[clicked].clone()), &mut tx);
            action.run(&mut s, &mut tx);
            let op = s.overlay.placement().unwrap();
            assert_eq!(op.count(), count);
            assert_eq!(op.row(), ids[if count == 2 { 0 } else { 3 }]);
            s.close_panel(&mut tx);
            assert_eq!(s.selected.len(), 3);
        }
    }
    s.open(Panel::Row(ids[1].clone()), &mut tx);
    Action::Duplicate.run(&mut s, &mut tx);
    assert_eq!(s.rows.len(), 7);
    assert_eq!(s.selected.len(), 2);
    assert!(s.selected.iter().all(|id| !ids.contains(id)));
    s.undo(&mut tx);
    assert_eq!(s.rows.len(), 4);
}

#[test]
fn outside_cut_deletes_only_the_acknowledged_target_and_keeps_the_original_selection() {
    let (s, ids) = outline(2);
    let mut rt = window(s, (1080., 925.));
    menu(&mut rt, &ids[3]);
    click(&mut rt, "row-cut");
    let pending = rt.take_copy_request().unwrap();
    assert_eq!(pending.content().text(), rt.state.copy_branches(&ids[3..4]).unwrap());
    assert_eq!(rt.state.rows.len(), 4);
    assert!(rt.complete_copy(pending.id().unwrap(), Ok(())));
    frame(&mut rt);
    assert_eq!(rt.state.rows.len(), 3);
    assert_eq!(rt.state.selected.len(), 3);
    assert!(rt.state.rows.iter().all(|r| rt.state.selected.contains(&r.id)));
    menu(&mut rt, &ids[1]);
    click(&mut rt, "row-cut");
    let pending = rt.take_copy_request().unwrap();
    assert_eq!(pending.content().text().matches("子项🌲").count(), 1);
    rt.update(|s, tx| s.select(&ids[1], false, tx));
    assert!(rt.complete_copy(pending.id().unwrap(), Ok(())));
    frame(&mut rt);
    assert_eq!(rt.state.rows.len(), 3);
}

#[test]
fn outside_duplicate_and_cut_preserve_the_active_body_range() {
    let (mut s, ids) = outline(2);
    s.clear_selection();
    let mut rt = window(s, (1080., 925.));
    rt.update(|s, tx| s.focus(&ids[1], false, Some((1, 4)), tx));
    frame(&mut rt);
    let before = rt.state.current_focus().unwrap();
    menu(&mut rt, &ids[2]);
    click(&mut rt, "row-duplicate");
    assert_eq!(rt.state.rows.len(), 5);
    assert_eq!(rt.state.current_focus().as_ref(), Some(&before));
    menu(&mut rt, &ids[2]);
    click(&mut rt, "row-cut");
    let pending = rt.take_copy_request().unwrap();
    assert!(rt.complete_copy(pending.id().unwrap(), Ok(())));
    frame(&mut rt);
    assert_eq!(rt.state.rows.len(), 4);
    assert!(!rt.state.row_by_id.contains_key(&ids[2]));
    assert_eq!(rt.state.current_focus().as_ref(), Some(&before));
}

#[test]
fn stale_menu_cannot_delete_a_changed_branch() {
    let (mut s, ids) = outline(2);
    let mut tx = Tx::default();
    s.open(Panel::Row(ids[0].clone()), &mut tx);
    assert_eq!(row_targets(&s).unwrap().roots.len(), 2);
    s.doc.create(Some(&ids[0]), 0, "新内容").unwrap();
    s.refresh(true);
    Action::Delete.run(&mut s, &mut tx);
    assert_eq!(s.rows.len(), 5);
    assert!(!s.overlay.visible());
    s.open(Panel::Row(ids[0].clone()), &mut tx);
    Action::Delete.run(&mut s, &mut tx);
    assert_eq!(s.rows.len(), 1);
    assert_eq!(s.rows[0].id, ids[3]);
    s.undo(&mut tx);
    assert_eq!(s.rows.len(), 5);
}
