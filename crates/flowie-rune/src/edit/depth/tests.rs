use super::*;
use crate::{
    overlays::{Action, Panel},
    tests::{click, command, commit, empty, frame, window},
};
use flowie_editor::page_model::PageDepthStep::{Less, More};
use rune::Ime;

fn outline(text: &str) -> State {
    let mut s = empty();
    s.doc.import_text(text, None).unwrap();
    s.refresh(true);
    s
}

fn visible(s: &State) -> Vec<&str> {
    s.rows.iter().map(|r| r.text.as_str()).collect()
}

#[test]
fn steps_follow_visible_depth_and_leave_each_undo_independent() {
    let mut s = outline("- A\n  - B\n    - C\n      - D\n        - E\n- F\n  - G");
    let mut tx = Tx::default();
    let a = s.rows[0].id.clone();
    s.collapse(&a, true, &mut tx);
    assert_eq!(visible(&s), ["A", "F", "G"]);
    s.step_depth(More, &mut tx);
    assert_eq!(visible(&s), ["A", "B", "F", "G"]);
    s.step_depth(More, &mut tx);
    assert_eq!(visible(&s), ["A", "B", "C", "F", "G"]);
    s.step_depth(Less, &mut tx);
    assert_eq!(visible(&s), ["A", "B", "F", "G"]);
    s.undo(&mut tx);
    assert_eq!(visible(&s), ["A", "B", "C", "F", "G"]);
    s.undo(&mut tx);
    assert_eq!(visible(&s), ["A", "B", "F", "G"]);
    s.undo(&mut tx);
    assert_eq!(visible(&s), ["A", "F", "G"]);
    s.undo(&mut tx);
    assert_eq!(visible(&s), ["A", "B", "C", "D", "E", "F", "G"]);
    let rev = s.doc.ws.tree.revision();
    s.step_depth(More, &mut tx);
    assert_eq!(s.doc.ws.tree.revision(), rev);
    assert!(s.doc.ws.history.can_redo());
}

#[test]
fn reverse_and_sparse_selection_stays_on_visible_parents() {
    let mut s = outline("- A\n  - B\n    - C\n    - D\n- E\n- F\n  - G\n    - H");
    let ids: Vec<_> = s.rows.iter().map(|r| r.id.clone()).collect();
    let mut tx = Tx::default();
    s.select(&ids[7], false, &mut tx);
    s.select(&ids[2], true, &mut tx);
    s.step_depth(Less, &mut tx);
    assert_eq!(s.selection_anchor.as_ref(), Some(&ids[6]));
    assert_eq!(s.selection_head.as_ref(), Some(&ids[1]));
    assert_eq!(s.selected.len(), 4);
    s.clear_selection();
    s.select(&ids[1], false, &mut tx);
    s.select(&ids[6], false, &mut tx);
    s.step_depth(Less, &mut tx);
    assert_eq!(s.selected.len(), 2);
    assert!(s.selected.contains(&ids[0]) && s.selected.contains(&ids[5]));
    assert!(!s.selected.contains(&ids[4]));
}

#[test]
fn command_palette_and_undo_return_to_the_right_mirror_occurrence() {
    let mut s = outline("- Source\n  - Child\n- Page");
    let source = s.rows[0].node;
    let page = s.rows[2].node;
    for _ in 0..2 {
        let mirror = s.doc.ws.tree.create_mirror(source, page, 0).unwrap();
        s.doc.ws.tree.set_collapsed(mirror, false);
    }
    s.doc.ws.commit_with_imports(None, None, None);
    s.refresh(true);
    s.go(Some(page.to_string()), &mut Tx::default());
    let owner = s.rows[2].id.clone();
    let child = s.rows[3].id.clone();
    let mut rt = window(s, (960., 740.));
    rt.update(|s, tx| s.focus(&child, false, Some((2, 2)), tx));
    frame(&mut rt);
    rt.update(|s, tx| s.open(Panel::Commands, tx));
    frame(&mut rt);
    commit(&mut rt, "收起一级");
    click(&mut rt, "palette-cmd-collapse-one-level");
    assert_eq!(rt.state.editing.as_ref(), Some(&owner));
    assert!(!rt.state.doc.ws.tree.node(source).collapsed);
    assert_eq!(visible(&rt.state), ["Source", "Source"]);
    command(&mut rt, 'z');
    assert_eq!(rt.state.editing.as_ref(), Some(&child));
    assert_eq!(rt.state.current_focus().unwrap().start, 2);
    assert_eq!(rt.state.root, Some(page.to_string()));
    rt.update(|s, tx| s.go(Some(owner.clone()), tx));
    assert!(!Action::StepDepth(More).available(&rt.state));
}

#[test]
fn composition_stale_pages_and_search_are_protected() {
    let s = outline("- parent\n  - child");
    let id = s.rows[1].id.clone();
    let mut rt = window(s, (800., 700.));
    rt.update(|s, tx| s.focus(&id, false, None, tx));
    frame(&mut rt);
    rt.ime(Ime::Preedit("zhong".into(), None, vec![]));
    frame(&mut rt);
    let rev = rt.state.doc.ws.tree.revision();
    assert!(!Action::StepDepth(Less).available(&rt.state));
    rt.update(|s, tx| s.step_depth(Less, tx));
    assert_eq!(rt.state.doc.ws.tree.revision(), rev);
    commit(&mut rt, "中");
    assert!(rt.state.rows[1].text.ends_with('中'));
    rt.update(|s, tx| {
        s.filter = "parent".into();
        s.step_depth(Less, tx);
        assert!(!s.doc.ws.tree.node(s.rows[0].node).collapsed);
        s.filter.clear();
        s.root = Some(NodeId(814).to_string());
        s.step_depth(Less, tx);
        assert!(!s.doc.ws.tree.node(s.rows[0].node).collapsed);
        s.root = Some("invalid".into());
        s.step_depth(Less, tx);
        assert!(!s.doc.ws.tree.node(s.rows[0].node).collapsed);
    });
}
