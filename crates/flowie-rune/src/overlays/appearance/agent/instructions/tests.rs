use super::*;
use crate::{
    agent::Access,
    overlays::Panel,
    storage::Storage,
    tests::{Window, click, commit, frame, key, stroke},
};
use rune::{Cx, Env, Ime, Mods, Runtime};
use tempfile::TempDir;

fn settings() -> (TempDir, Window) {
    fn view(s: &State, _: &mut Cx<State>) -> El {
        col().w_full().h_full().px(14.).child(control(s, Palette::new(&s.prefs), true))
    }
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("指令.sqlite");
    let (store, doc) = Storage::at(&db).unwrap();
    let mut s = State::new(store, doc, false);
    s.prefs.zh = true;
    assert_eq!(s.prefs.agent.access, Access::Off);
    s.overlay.open(Panel::Appearance, &mut Tx::default());
    let mut rt = Runtime::new(s, view, (310., 490.), Env::new(true, 1.25));
    rt.set_strict_keys(true);
    rt.window_focus(true);
    frame(&mut rt);
    (dir, rt)
}

#[test]
fn instructions_are_local_and_never_grant_access() {
    let (_dir, mut rt) = settings();
    click(&mut rt, EDIT);
    commit(&mut rt, "  请保留标题");
    key(&mut rt, Key::Enter);
    commit(&mut rt, "Keep notes.  ");
    assert!(rt.state.prefs.agent.instructions.is_empty());
    click(&mut rt, "mcp-save-instructions");
    assert!(rt.state.overlay.mcp_draft.is_none());
    let expected = "请保留标题\nKeep notes.";
    assert_eq!(rt.state.prefs.agent.instructions, expected);
    assert_eq!(rt.state.store.prefs().agent.instructions, expected);
    assert_eq!(rt.state.prefs.agent.access, Access::Off);
    click(&mut rt, EDIT);
    commit(&mut rt, "Discard");
    click(&mut rt, "mcp-cancel-instructions");
    assert_eq!(rt.state.prefs.agent.instructions, expected);
    click(&mut rt, EDIT);
    rt.update(|s, tx| {
        let draft = s.overlay.mcp_draft.as_mut().unwrap();
        draft.set_selection(0, draft.text.len());
        assert_eq!(tx.focused(), Some(FIELD));
    });
    commit(&mut rt, "  \n ");
    stroke(&mut rt, Key::Enter, Mods::CMD | Mods::CTRL);
    assert!(rt.state.overlay.mcp_draft.is_none());
    assert!(rt.state.store.prefs().agent.instructions.is_empty());
}

#[test]
fn composition_and_overflow_cannot_publish_a_partial_draft() {
    let (_dir, mut rt) = settings();
    click(&mut rt, EDIT);
    rt.ime(Ime::Preedit("zhong".into(), None, vec![]));
    frame(&mut rt);
    assert!(rt.state.overlay.mcp_draft.as_ref().unwrap().is_composing());
    rt.update(save);
    assert!(rt.state.prefs.agent.instructions.is_empty());
    assert!(rt.state.overlay.mcp_draft.as_ref().unwrap().is_composing());
    commit(&mut rt, "中");
    commit(&mut rt, &"🌿".repeat(LIMIT));
    rt.update(save);
    assert_eq!(rt.state.overlay.mcp_draft.as_ref().unwrap().text.chars().count(), LIMIT + 1);
    assert!(rt.state.store.prefs().agent.instructions.is_empty());
    key(&mut rt, Key::Backspace);
    click(&mut rt, "mcp-save-instructions");
    assert_eq!(rt.state.store.prefs().agent.instructions.chars().count(), LIMIT);
    assert!(rt.state.overlay.mcp_draft.is_none());
}
