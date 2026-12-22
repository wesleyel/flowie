use super::*;
use crate::tests::{commit, empty, frame, key, stroke, window};
use rune::{Key, Mods, TextEdit, Tx};

fn document(raw: &str) -> State {
    let mut s = empty();
    s.doc.import_text(raw, None).unwrap();
    s.refresh(true);
    s
}

fn rows(s: &State) -> Vec<(&str, u16)> {
    s.rows.iter().map(|r| (r.text.as_str(), r.depth)).collect()
}

fn filter(s: &mut State, tx: &mut Tx) {
    s.apply_filter("target".into(), tx);
    let parent = s.rows[0].id.clone();
    s.collapse(&parent, false, tx);
}

#[test]
fn split_keeps_both_halves_in_outline_order_but_navigation_only_visits_hits() {
    let mut s = document("- target one\n- target\n- target two");
    let mut tx = Tx::default();
    let id = s.rows[1].id.clone();
    s.apply_filter("target".into(), &mut tx);
    s.focus(&id, false, Some((3, 3)), &mut tx);
    s.enter(&id, &mut tx);
    let right = s.editing.clone().unwrap();
    assert_ne!(right, id);
    s.settle();
    s.refresh(false);
    assert_eq!(rows(&s), [("target one", 0), ("tar", 0), ("get", 0), ("target two", 0)]);
    let query = s.doc.parse_query("target");
    assert_eq!(s.row_by_id.matches(&s.doc, None, &query).unwrap(), [0, 3]);
    s.jump_match(true, &mut tx);
    assert_eq!(s.editing.as_ref(), Some(&s.rows[0].id));
    s.jump_match(true, &mut tx);
    assert_eq!(s.editing.as_ref(), Some(&s.rows[3].id));
    s.undo(&mut tx);
    assert_eq!(rows(&s), [("target one", 0), ("target", 0), ("target two", 0)]);
    s.redo(&mut tx);
    assert_eq!(s.editing.as_ref(), Some(&right));
    s.settle();
    s.refresh(false);
    assert_eq!(s.rows[1].text, "tar");
    assert_eq!(s.rows[2].text, "get");
}

#[test]
fn outdent_and_indent_survive_blur_and_key_changes_inside_a_mirror() {
    for mirrored in [false, true] {
        let mut s = document("- Page\n  - target\n    - 私人笔记\n- Outside");
        let mut tx = Tx::default();
        let child = s.rows[2].node;
        let page = s.rows[0].node;
        let root = if mirrored { s.doc.ws.tree.create_mirror(page, ROOT, 2).unwrap() } else { page };
        s.refresh(true);
        s.go(Some(root.to_string()), &mut tx);
        filter(&mut s, &mut tx);
        let original = s.rows[1].id.clone();
        let mut rt = window(s, (1000., 670.));
        rt.update(|s, tx| s.focus(&original, false, Some((0, 0)), tx));
        frame(&mut rt);
        stroke(&mut rt, Key::Tab, Mods::SHIFT);
        let moved = rt.state.rows[1].id.clone();
        assert_eq!(moved != original, mirrored);
        assert_eq!(rt.state.editing.as_ref(), Some(&moved));
        assert_eq!(rt.state.doc.ws.tree.resolve(rt.state.rows[1].node), child);
        assert!(rt.state.search_sticky.contains(&child));
        key(&mut rt, Key::Escape);
        rt.update(|s, _| s.refresh(false));
        assert_eq!(rows(&rt.state), [("target", 0), ("私人笔记", 0)]);
        rt.update(|s, tx| s.focus(&moved, false, Some((0, 0)), tx));
        frame(&mut rt);
        key(&mut rt, Key::Tab);
        assert_eq!(rt.state.editing.as_ref(), Some(&original));
        assert!(!rt.state.rows[0].collapsed);
        commit(&mut rt, "原");
        assert_eq!(rt.state.doc.ws.tree.content(child).text, "原私人笔记");
        rt.update(|s, tx| s.go(None, tx));
        assert!(rt.state.search_sticky.is_empty() && rt.state.search_expanded.is_empty());
    }
}

#[test]
fn only_reparented_selection_roots_are_retained_and_completion_releases_them() {
    let mut s = document("- target\n  - [ ] 一\n  - [ ] 二\n  - 其他");
    let mut tx = Tx::default();
    s.doc.set_hide_completed(true);
    filter(&mut s, &mut tx);
    let ids = [s.rows[1].id.clone(), s.rows[2].id.clone()];
    s.select(&ids[0], false, &mut tx);
    s.select(&ids[1], true, &mut tx);
    s.selected_action("outdent", &mut tx);
    assert_eq!(s.search_sticky.len(), 2);
    assert_eq!(s.selected.len(), 2);
    assert_eq!(rows(&s), [("target", 0), ("其他", 1), ("一", 0), ("二", 0)]);
    s.selected_action("complete", &mut tx);
    assert!(s.search_sticky.is_empty());
    assert!(s.selected.is_empty());
    assert_eq!(rows(&s), [("target", 0), ("其他", 1)]);
    s.apply_filter("is:done".into(), &mut tx);
    assert_eq!(rows(&s), [("一", 0), ("二", 0)]);
}

#[test]
fn cancelled_find_restores_context_but_a_new_query_or_navigation_starts_clean() {
    let mut s = document("- target\n  - 不命中\n- target narrow");
    let mut tx = Tx::default();
    filter(&mut s, &mut tx);
    let child = s.rows[1].id.clone();
    s.indent(&child, true, &mut tx);
    assert_eq!(s.search_sticky.len(), 1);
    s.find_here(&mut tx);
    s.find.as_mut().unwrap().input = TextEdit::new("target narrow");
    s.update_find(&mut tx);
    assert_eq!(rows(&s), [("target narrow", 0)]);
    assert!(s.search_sticky.is_empty() && s.search_expanded.is_empty());
    s.cancel_find(&mut tx);
    assert_eq!(rows(&s), [("target", 0), ("不命中", 0), ("target narrow", 0)]);
    s.go(Some(child.clone()), &mut tx);
    assert!(s.search_sticky.is_empty() && s.search_expanded.is_empty());
    s.move_history(true, &mut tx);
    assert_eq!(s.filter, "target");
    assert_eq!(rows(&s), [("target", 0), ("target narrow", 0)]);
    s.apply_filter("target narrow".into(), &mut tx);
    assert_eq!(rows(&s), [("target narrow", 0)]);
}

#[test]
fn completion_and_delete_cannot_pin_the_old_row_on_refresh() {
    let mut s = document("- target\n  - 第一条\n  - 第二条");
    let mut tx = Tx::default();
    filter(&mut s, &mut tx);
    let a = s.rows[1].id.clone();
    let b = s.rows[2].id.clone();
    s.indent(&a, true, &mut tx);
    s.indent(&b, true, &mut tx);
    assert_eq!(s.search_sticky.len(), 2);
    s.focus(&a, false, None, &mut tx);
    s.doc.set_completed(&a, true).unwrap();
    s.doc.set_hide_completed(true);
    s.refresh(true);
    assert!(!s.row_by_id.contains_key(&a) && s.editing.is_none());
    assert_eq!(s.search_sticky.len(), 1);
    s.doc.delete(&b).unwrap();
    s.refresh(true);
    assert!(s.search_sticky.is_empty());
    assert_eq!(rows(&s), [("target", 0)]);
}

#[test]
fn leaving_a_note_opens_the_new_child_without_touching_saved_folds() {
    let mut s = document("- target\n  - 已存在");
    let mut tx = Tx::default();
    let parent = s.rows[0].id.clone();
    s.doc.set_note(&parent, "备注\n").unwrap();
    s.apply_filter("target".into(), &mut tx);
    assert!(s.rows[0].collapsed);
    let mut rt = window(s, (960., 690.));
    rt.update(|s, tx| s.focus(&parent, true, None, tx));
    frame(&mut rt);
    key(&mut rt, Key::Enter);
    assert!(!rt.state.note_mode);
    assert_eq!(rt.state.editing.as_ref(), Some(&rt.state.rows[1].id));
    assert!(!rt.state.rows[0].collapsed);
    assert_eq!(rows(&rt.state), [("target", 0), ("", 1), ("已存在", 1)]);
    key(&mut rt, Key::Escape);
    rt.update(|s, _| s.refresh(false));
    assert_eq!(rt.state.rows.len(), 3);
    assert_eq!(rt.state.search_sticky.len(), 1);
    assert!(!rt.state.doc.ws.tree.node(rt.state.rows[0].node).collapsed);
}
