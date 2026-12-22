//! No network or system clipboard. The recovery list belongs to the local
//! workspace and must remain usable with the transport completely absent.
use super::*;
use crate::{
    sync::open,
    tests::{click, commit, empty, frame, key, window},
};
use flowie_doc::api::Outline;
use flowie_sync::RecordStore;
use rune::{Ime, TextEdit};

fn add(s: &mut State, parent: Option<&str>, value: &str) -> String {
    s.doc.create(parent, u32::MAX, value).unwrap().focus.unwrap().id
}

fn keep(s: &mut State, id: &str, field: &str, value: &str) {
    s.doc.ws.keep_lost(id.parse().unwrap(), field, value.to_string());
}

#[test]
fn offline_review_pages_by_keyboard_and_recovers_a_note_as_one_undoable_sibling() {
    let mut s = empty();
    let parent = add(&mut s, None, "页面");
    let id = add(&mut s, Some(&parent), "现有条目");
    s.doc.set_note(&id, "保留当前备注").unwrap();
    let other = add(&mut s, None, "另一页");
    keep(&mut s, &id, "note", "旧备注\n第二行 🌳");
    keep(&mut s, &id, "text", "较新的正文");
    s.go(Some(other), &mut Tx::default());
    let mut rt = window(s, (360., 640.));
    rt.update(open);
    frame(&mut rt);
    click(&mut rt, "sync-copies");
    assert_eq!(rt.state.sync.review.as_ref().unwrap().copy.value, "较新的正文");
    key(&mut rt, Key::Right);
    assert_eq!(rt.state.sync.review.as_ref().unwrap().copy.field, "note");
    rt.update(|_, tx| tx.focus("sync-copy-restore", true));
    frame(&mut rt);
    key(&mut rt, Key::Enter);
    assert!(!rt.state.sync.visible && rt.state.sync.session.is_none());
    assert_eq!(rt.state.root.as_ref(), Some(&parent));
    let restored = rt.state.editing.clone().unwrap();
    assert!(rt.state.note_mode);
    assert_eq!(rt.state.rows[0].id, id);
    assert_eq!(rt.state.rows[0].note, "保留当前备注");
    assert_eq!(rt.state.rows[1].id, restored);
    assert!(rt.state.rows[1].text.is_empty());
    assert_eq!(rt.state.rows[1].note, "旧备注\n第二行 🌳");
    assert_eq!(rt.state.doc.ws.sync.lost().len(), 1);
    rt.update(|s, tx| s.undo(tx));
    assert_eq!(rt.state.rows.len(), 1);
    assert_eq!(rt.state.rows[0].text, "现有条目");
    rt.update(|s, tx| s.redo(tx));
    assert_eq!(rt.state.rows[1].note, "旧备注\n第二行 🌳");
}

#[test]
fn reviewing_and_leaving_with_a_live_transport_does_not_stop_or_restart_it() {
    use crate::sync::{attach, stop};
    use flowie_doc::SyncDriver;
    use flowie_sync::MemoryServer;
    use std::sync::atomic::{AtomicBool, Ordering};

    let mut s = empty();
    let id = add(&mut s, None, "Current");
    keep(&mut s, &id, "text", "Another version");
    s.refresh(true);
    let live = Arc::new(AtomicBool::new(true));
    let driver = SyncDriver::start(&s.doc.ws, || Box::new(MemoryServer::new()), || {});
    attach(&mut s, driver, live.clone());
    let mut rt = window(s, (375., 640.));
    rt.update(open);
    frame(&mut rt);
    assert!(rt.find("sync-stop").is_some());
    click(&mut rt, "sync-copies");
    rt.update(stop);
    click(&mut rt, "sync-copy-back");
    assert!(rt.find("sync-stop").is_some());
    assert!(live.load(Ordering::Acquire));
    click(&mut rt, "sync-stop");
    assert!(!live.load(Ordering::Acquire));
    assert!(rt.find("sync-copies").is_some());
}

#[test]
fn escape_backs_out_of_discard_then_returns_to_the_form_and_the_original_caret() {
    let mut s = empty();
    let id = add(&mut s, None, "草稿");
    s.refresh(true);
    keep(&mut s, &id, "text", "另一份");
    let mut rt = window(s, (920., 660.));
    rt.update(|s, tx| s.focus(&id, false, Some((1, 1)), tx));
    frame(&mut rt);
    rt.update(|s, tx| {
        open(s, tx);
        s.sync.token = TextEdit::new("temporary").secure();
    });
    frame(&mut rt);
    click(&mut rt, "sync-copies");
    click(&mut rt, "sync-copy-ignore");
    assert!(rt.find("sync-copy-confirm").is_some());
    key(&mut rt, Key::Escape);
    assert!(rt.find("sync-copy-restore").is_some());
    key(&mut rt, Key::Escape);
    assert!(rt.find("sync-server").is_some());
    assert_eq!(rt.state.sync.token.text, "temporary");
    key(&mut rt, Key::Escape);
    assert!(!rt.state.sync.visible && rt.state.sync.token.text.is_empty());
    assert_eq!(rt.state.doc.ws.sync.lost().len(), 1);
    assert_eq!(rt.state.current_focus().unwrap().start, 1);
    commit(&mut rt, "好");
    assert_eq!(rt.state.rows[0].text, "草好稿");
}

#[test]
fn stale_confirmation_cannot_discard_a_replacement_or_target_another_workspace() {
    let mut s = empty();
    let mut tx = Tx::default();
    let id = add(&mut s, None, "Original");
    keep(&mut s, &id, "text", "earlier");
    keep(&mut s, &id, "text", "requested");
    open(&mut s, &mut tx);
    select(&mut s, 1, &mut tx);
    let page = s.sync.review.clone().unwrap();
    apply(&mut s, &page, Action::Dismiss, &mut tx);
    assert_eq!(s.doc.ws.sync.lost().len(), 2);
    apply(&mut s, &page, Action::Ask, &mut tx);
    let first = s.sync.review.clone().unwrap();
    back(&mut s, &mut tx);
    apply(&mut s, &first, Action::Dismiss, &mut tx);
    assert_eq!(s.doc.ws.sync.lost().len(), 2);
    let active = s.sync.review.clone().unwrap();
    apply(&mut s, &active, Action::Ask, &mut tx);
    let pending = s.sync.review.clone().unwrap();
    assert!(s.doc.dismiss_lost(0));
    keep(&mut s, &id, "text", "new arrival");
    apply(&mut s, &pending, Action::Dismiss, &mut tx);
    assert_eq!(s.doc.ws.sync.lost().len(), 1);
    assert_eq!(s.doc.ws.sync.lost()[0].value, "new arrival");
    apply(&mut s, &pending, Action::Dismiss, &mut tx);
    let newest = s.sync.review.clone().unwrap();
    assert!(s.doc.dismiss_lost(0));
    keep(&mut s, &id, "text", "different copy, same slot");
    apply(&mut s, &newest, Action::Restore, &mut tx);
    assert_eq!(s.doc.ws.sync.lost()[0].value, "different copy, same slot");
    select(&mut s, 0, &mut tx);
    let stale = s.sync.review.clone().unwrap();
    s.doc = Outline::in_memory();
    keep(&mut s, &id, "text", "different copy, same slot");
    apply(&mut s, &stale, Action::Restore, &mut tx);
    assert_eq!(s.doc.ws.sync.lost().len(), 1);
    assert!(s.doc.ws.tree.children(ROOT).is_empty());
}

#[test]
fn restore_never_releases_a_composing_or_unsaved_field() {
    let mut s = empty();
    let mut tx = Tx::default();
    let id = add(&mut s, None, "编辑中");
    s.refresh(true);
    s.focus(&id, false, None, &mut tx);
    let field = s.field_key.clone().unwrap();
    keep(&mut s, &id, "text", "副本");
    open(&mut s, &mut tx);
    select(&mut s, 0, &mut tx);
    let page = s.sync.review.clone().unwrap();
    s.fields.get_mut(&field).unwrap().ime(&Ime::Preedit("ni".into(), None, vec![]));
    apply(&mut s, &page, Action::Restore, &mut tx);
    assert!(s.fields[&field].is_composing());
    s.fields.insert(field.clone(), TextEdit::new("尚未提交"));
    apply(&mut s, &page, Action::Restore, &mut tx);
    assert_eq!(s.fields[&field].text, "尚未提交");
    assert_eq!(s.doc.ws.sync.lost().len(), 1);
    assert_eq!(s.rows.len(), 1);
}

#[test]
fn a_deleted_original_restores_in_full_at_home_and_discard_persists_across_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("conflict.sqlite");
    let long = "旧文 😀\n".repeat(410);
    {
        let mut s = State::new(Default::default(), Outline::open(&path).unwrap(), false);
        let keep_id = add(&mut s, None, "original");
        let gone = add(&mut s, None, "deleted");
        keep(&mut s, &keep_id, "note", "permanently dismiss");
        keep(&mut s, &gone, "text", &long);
        s.doc.delete(&gone).unwrap();
        s.doc.flush().unwrap();
    }
    let mut s = State::new(Default::default(), Outline::open(&path).unwrap(), false);
    s.prefs.zh = false;
    let mut rt = window(s, (280., 400.));
    rt.update(open);
    frame(&mut rt);
    click(&mut rt, "sync-copies");
    rt.set_keyboard_inset(200.);
    frame(&mut rt);
    rt.settle_all();
    frame(&mut rt);
    for key in ["sync-copy-ignore", "sync-copy-restore"] {
        let [x, y, w, h] = rt.elements().into_iter().find(|e| !e.exiting && e.key.as_deref() == Some(key)).unwrap().rect;
        assert!(x >= 0. && y >= 0. && w >= 44. && h >= 43. && x + w <= 281. && y + h <= 201., "{key} {x} {y} {w} {h}");
    }
    click(&mut rt, "sync-copy-restore");
    assert_eq!(rt.state.rows[0].text, "original");
    assert_eq!(rt.state.rows[1].text, long);
    rt.set_keyboard_inset(0.);
    rt.update(open);
    frame(&mut rt);
    click(&mut rt, "sync-copies");
    click(&mut rt, "sync-copy-ignore");
    click(&mut rt, "sync-copy-confirm");
    assert!(rt.state.sync.visible && rt.state.sync.review.is_none());
    assert!(rt.state.doc.ws.sync.lost().is_empty());
    rt.state.doc.flush().unwrap();
    drop(rt);
    let doc = Outline::open(&path).unwrap();
    assert!(doc.ws.sync.lost().is_empty());
    assert_eq!(doc.ws.tree.children(ROOT).len(), 2);
    assert_eq!(doc.ws.tree.node(doc.ws.tree.children(ROOT)[1]).text, long);
}
