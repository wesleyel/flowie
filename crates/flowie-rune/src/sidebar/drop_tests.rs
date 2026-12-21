//! Exercise the actual Rune threshold, hover routing, drop and Escape paths.
//! All documents are independent and in memory.
use std::rc::Rc;

use flowie_core::{NodeId, ROOT};
use flowie_doc::api::Outline;
use rune::{Env, Key, KeyEvent, Mods, Runtime, runtime::api::RuntimeConfig};

use crate::{State, reorder::Guide, storage::Storage};

fn document(text: &str) -> State {
    let mut state = State::new(Storage::default(), Outline::in_memory(), false);
    state.doc.import_text(text, None).unwrap();
    state.refresh(true);
    state
}

fn window(state: State) -> Runtime<State> {
    let mut rt = Runtime::new(state, crate::view, (1100., 780.), Env::new(true, 1.));
    rt.configure(RuntimeConfig { on_key_capture: Some(State::keys), ..Default::default() });
    rt.set_strict_keys(true);
    rt.window_focus(true);
    frame(&mut rt);
    rt
}

fn frame(rt: &mut Runtime<State>) {
    rt.frame(1. / 60.);
    rt.frame(1. / 60.);
}

fn drag(rt: &mut Runtime<State>, from: &str, to: &str) -> (f32, f32) {
    let (x, y) = rt.find(from).unwrap_or_else(|| panic!("missing source {from}"));
    let (xx, yy) = rt.find(to).unwrap_or_else(|| panic!("missing destination {to}"));
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    frame(rt);
    for step in 1..=8 {
        let t = step as f32 / 8.;
        rt.pointer_move(x + (xx - x) * t, y + (yy - y) * t);
        frame(rt);
    }
    assert!(rt.state.lifting.is_some(), "no drag from {from}");
    (xx, yy)
}

fn release(rt: &mut Runtime<State>, (x, y): (f32, f32)) {
    rt.pointer_up(x, y);
    frame(rt);
    assert!(rt.state.guide.is_none() && rt.state.lifting.is_none());
    assert!(rt.state.error.is_none());
}

fn node(id: &str) -> NodeId {
    id.parse().unwrap()
}

#[test]
fn a_folded_branch_appends_to_a_closed_page_without_navigation_and_undo_restores_it() {
    let mut s = document("- Inbox\n  - Branch\n    - Leaf\n- Destination\n  - Existing");
    let inbox = s.tree[0].id.clone();
    let branch = s.tree[1].id.clone();
    let leaf = node(&s.tree[2].id);
    let target = s.tree[3].id.clone();
    let existing = node(&s.tree[4].id);
    s.doc.set_collapsed(&branch, true).unwrap();
    s.doc.set_collapsed(&target, true).unwrap();
    s.root = Some(inbox.clone());
    s.refresh(true);
    let mut rt = window(s);
    let pos = drag(&mut rt, &format!("marker-{branch}"), &format!("nav-page-{target}"));
    assert_eq!(rt.state.guide, Some(Guide::Into(node(&target))));
    assert!(rt.find("drop-page-marker").is_some());
    assert!(!rt.state.sidebar.expanded.contains(&target));
    assert_eq!(rt.state.doc.ws.tree.parent(node(&branch)), node(&inbox));
    release(&mut rt, pos);
    assert!(rt.state.sidebar.expanded.contains(&target));
    assert_eq!(rt.state.root.as_deref(), Some(inbox.as_str()));
    assert!(rt.state.back.is_empty());
    let tree = &rt.state.doc.ws.tree;
    assert_eq!(tree.children(node(&target)), &[existing, node(&branch)]);
    assert_eq!(tree.children(node(&branch)), &[leaf]);
    rt.key(KeyEvent { key: Key::Command('z'), mods: Mods { cmd: true, ctrl: true, ..Mods::default() } });
    frame(&mut rt);
    assert_eq!(rt.state.doc.ws.tree.parent(node(&branch)), node(&inbox));
    assert_eq!(rt.state.rows.len(), 1);
    assert!(rt.state.rows[0].collapsed);
}

#[test]
fn escape_cancels_a_home_drop_before_release() {
    let mut s = document("- Inbox\n  - Branch\n    - Leaf\n- Last");
    let branch = s.tree[1].id.clone();
    let source = format!("marker-{branch}");
    s.root = Some(s.tree[0].id.clone());
    s.refresh(true);
    let mut rt = window(s);
    let revision = rt.state.doc.ws.tree.revision();
    let pos = drag(&mut rt, &source, "nav-home");
    assert_eq!(rt.state.guide, Some(Guide::Into(ROOT)));
    rt.key(KeyEvent { key: Key::Escape, mods: Mods::default() });
    frame(&mut rt);
    assert!(rt.state.guide.is_none() && rt.state.lifting.is_none());
    release(&mut rt, pos);
    assert_eq!(rt.state.doc.ws.tree.revision(), revision);
    let pos = drag(&mut rt, &source, "nav-home");
    release(&mut rt, pos);
    assert_eq!(rt.state.doc.ws.tree.children(ROOT).last(), Some(&node(&branch)));
    assert!(rt.state.rows.is_empty());
}

#[test]
fn sidebar_drag_rejects_self_and_descendants_then_moves_the_complete_page() {
    let mut s = document("- First\n  - Child\n- Second");
    let first = s.tree[0].id.clone();
    let child = s.tree[1].id.clone();
    let second = s.tree[2].id.clone();
    let from = format!("nav-page-{first}");
    s.sidebar.expand(&first);
    let mut rt = window(s);
    let revision = rt.state.doc.ws.tree.revision();
    for id in [&first, &child] {
        // Start the drag by leaving the source and return to test self-drop.
        let pos = drag(&mut rt, &from, &format!("nav-page-{child}"));
        let pos = if id == &first {
            let p = rt.find(&from).unwrap();
            rt.pointer_move(p.0, p.1);
            frame(&mut rt);
            p
        } else {
            pos
        };
        assert!(rt.state.guide.is_none());
        release(&mut rt, pos);
        assert_eq!(rt.state.doc.ws.tree.revision(), revision);
    }
    let pos = drag(&mut rt, &from, &format!("nav-page-{second}"));
    assert_eq!(rt.state.guide, Some(Guide::Into(node(&second))));
    release(&mut rt, pos);
    assert!(rt.state.root.is_none());
    assert_eq!(rt.state.doc.ws.tree.parent(node(&first)), node(&second));
    assert_eq!(rt.state.doc.ws.tree.parent(node(&child)), node(&first));
}

#[test]
fn mirror_cycles_are_refused_and_valid_drops_follow_the_mirror() {
    let mut s = document("- First\n- Shared\n- Spare");
    let first = s.tree[0].id.clone();
    let shared = s.tree[1].id.clone();
    let spare = s.tree[2].id.clone();
    let mirror = s.doc.mirror_to(std::slice::from_ref(&shared), Some(&first)).unwrap().focus.unwrap().id;
    s.refresh(true);
    s.sidebar.expand(&first);
    let mut rt = window(s);
    let revision = rt.state.doc.ws.tree.revision();
    for page in [&shared, &mirror] {
        let pos = drag(&mut rt, &format!("marker-{first}"), &format!("nav-page-{page}"));
        assert!(rt.state.guide.is_none());
        release(&mut rt, pos);
        assert_eq!(rt.state.doc.ws.tree.revision(), revision);
    }
    let pos = drag(&mut rt, &format!("marker-{spare}"), &format!("nav-page-{mirror}"));
    assert_eq!(rt.state.guide, Some(Guide::Into(node(&mirror))));
    release(&mut rt, pos);
    assert_eq!(rt.state.doc.ws.tree.parent(node(&spare)), node(&shared));
}

#[test]
fn long_list_reuses_index_and_stale_drop_is_ignored() {
    let content = (0..1000).map(|i| format!("- Item {i}")).collect::<Vec<_>>().join("\n");
    let mut rt = window(document(&content));
    let source = rt.state.tree[0].id.clone();
    let dest = rt.state.tree[1].id.clone();
    let cache = rt.state.sidebar.visible_rows.get().unwrap().clone();
    let epoch = rt.state.sidebar.tree_epoch;
    let pos = drag(&mut rt, &format!("marker-{source}"), &format!("nav-page-{dest}"));
    assert_eq!(rt.state.guide, Some(Guide::Into(node(&dest))));
    assert_eq!(rt.state.sidebar.tree_epoch, epoch);
    assert!(Rc::ptr_eq(&cache, rt.state.sidebar.visible_rows.get().unwrap()));
    // Simulate a sync refresh while the pointer is still held.
    rt.state.doc.set_text(&dest, "Changed remotely").unwrap();
    rt.state.refresh(true);
    rt.invalidate();
    frame(&mut rt);
    release(&mut rt, pos);
    assert_eq!(rt.state.doc.ws.tree.parent(node(&source)), ROOT);
    assert_eq!(rt.state.rows.len(), 1000);
}
