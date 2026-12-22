use super::*;
use crate::tests::{Window, click, command, commit, empty, frame, key as press, stroke, window};
use flowie_doc::api::TextFormat;
use rune::{Ime, Mods};

fn help(size: (f32, f32)) -> Window {
    let mut rt = window(empty(), size);
    rt.update(|s, tx| s.open(Panel::Help, tx));
    frame(&mut rt);
    rt
}

#[test]
fn recording_has_priority_over_modal_shortcuts_and_conflicts_never_replace_them() {
    let mut rt = help((1000., 760.));
    click(&mut rt, "shortcut-jump");
    assert!(rt.find(RECORD).is_some());
    stroke(&mut rt, Key::Command('k'), Mods::CMD | Mods::SHIFT);
    assert_eq!(rt.state.overlay.recording.unwrap().issue, Some(Rejection::Occupied(Action::Commands)));
    assert_eq!(rt.state.overlay.panel, Some(Panel::Help));
    assert!(rt.state.prefs.shortcuts.is_empty());
    press(&mut rt, Key::Text("文".into()));
    assert_eq!(rt.state.overlay.recording.unwrap().issue, Some(Rejection::Typing));
    command(&mut rt, 'c');
    assert_eq!(rt.state.overlay.recording.unwrap().issue, Some(Rejection::Occupied(Action::Copy)));
    press(&mut rt, Key::Escape);
    assert!(rt.state.overlay.recording.is_none());
    assert_eq!(rt.state.overlay.panel, Some(Panel::Help));
    press(&mut rt, Key::Escape);
    assert!(!rt.state.overlay.visible());
}

#[test]
fn recording_uses_layout_shortcuts_and_never_intercepts_altgr() {
    let mut rt = help((1000., 760.));
    click(&mut rt, "shortcut-jump");
    rt.set_key_modifier_state(rune::KeyModifierState::default().with_alt_graph(true));
    stroke(&mut rt, Key::Text("@".into()), Mods::CTRL | Mods::ALT);
    assert_eq!(rt.state.overlay.recording.unwrap().issue, Some(Rejection::Typing));
    rt.set_key_modifier_state(Default::default());
    let mods = Mods::CMD | Mods::SHIFT;
    rt.key_with(KeyEvent { key: Key::Command('o'), mods }, rune::PhysicalKeyCode::KeyO, Some('щ'));
    frame(&mut rt);
    assert_eq!(Action::Search.shortcut(&rt.state), Chord::parse("mod+shift+o").unwrap().label());
    press(&mut rt, Key::Escape);
    stroke(&mut rt, Key::Command('o'), mods);
    assert_eq!(rt.state.overlay.panel, Some(Panel::Search));
}

#[test]
fn mac_history_alias_respects_both_word_navigation_and_unbinding() {
    let mut s = empty();
    let id = s.doc.create(None, 0, "first second").unwrap().focus.unwrap().id;
    s.refresh(true);
    let mut rt = window(s, (1000., 760.));
    rt.set_key_platform(KeyPlatform::Mac);
    rt.update(|s, tx| s.go(Some(id.clone()), tx));
    frame(&mut rt);
    stroke(&mut rt, Key::Left, Mods::ALT);
    assert!(rt.state.root.is_none());
    stroke(&mut rt, Key::Right, Mods::ALT);
    assert_eq!(rt.state.root.as_ref(), Some(&id));
    rt.update(|s, tx| s.focus(&id, false, Some((12, 12)), tx));
    frame(&mut rt);
    stroke(&mut rt, Key::Left, Mods::ALT);
    assert_eq!(rt.state.root.as_ref(), Some(&id));
    assert_eq!(rt.state.current_focus().unwrap().start, 6);
    rt.update(|s, tx| {
        s.settle();
        tx.blur();
        s.prefs.shortcuts.replace(Action::Back, KeyPlatform::Mac, vec![]).unwrap();
    });
    frame(&mut rt);
    stroke(&mut rt, Key::Left, Mods::ALT);
    assert_eq!(rt.state.root.as_ref(), Some(&id));
}

#[test]
fn assignments_replace_the_old_chord_and_keep_multiple_keys_clearable() {
    let mut rt = help((1000., 760.));
    click(&mut rt, "shortcut-jump");
    press(&mut rt, Key::Function(8));
    assert_eq!(Action::Search.shortcut(&rt.state), "F8");
    click(&mut rt, "shortcut-jump");
    click(&mut rt, "shortcut-add");
    press(&mut rt, Key::Function(9));
    assert_eq!(Action::Search.shortcut_labels(&rt.state).collect::<Vec<_>>(), ["F8", "F9"]);
    click(&mut rt, "shortcut-jump");
    click(&mut rt, "shortcut-remove-0");
    assert_eq!(Action::Search.shortcut(&rt.state), "F9");
    press(&mut rt, Key::Escape);
    command(&mut rt, 'k');
    assert!(!rt.state.overlay.visible());
    press(&mut rt, Key::Function(9));
    assert_eq!(rt.state.overlay.panel, Some(Panel::Search));
    rt.update(|s, tx| s.open(Panel::Help, tx));
    frame(&mut rt);
    click(&mut rt, "shortcut-jump");
    press(&mut rt, Key::Backspace);
    assert_eq!(Action::Search.shortcut(&rt.state), "");
    click(&mut rt, "shortcut-jump");
    click(&mut rt, "shortcut-reset");
    assert!(rt.state.prefs.shortcuts.is_empty());
    press(&mut rt, Key::Escape);
    command(&mut rt, 'k');
    assert_eq!(rt.state.overlay.panel, Some(Panel::Search));
}

#[test]
fn shortcut_search_accepts_both_languages_and_ime_without_typing_into_the_outline() {
    for (size, zh) in [((1000., 760.), true), ((342., 572.), true), ((304., 460.), false)] {
        let mut rt = help(size);
        rt.update(|s, _| s.prefs.zh = zh);
        frame(&mut rt);
        click(&mut rt, FILTER);
        rt.ime(Ime::Preedit("jiacu".into(), None, vec![]));
        frame(&mut rt);
        command(&mut rt, 'k');
        assert_eq!(rt.state.overlay.panel, Some(Panel::Help));
        assert!(rt.state.overlay.recording.is_none());
        commit(&mut rt, "加粗");
        assert!(rt.find("shortcut-bold").is_some());
        assert!(rt.find("shortcut-jump").is_none());
        click(&mut rt, "shortcut-bold");
        press(&mut rt, Key::Function(8));
        assert_eq!(crate::format_bar::tools(&rt.state)[0].shortcut, "F8");
        let clear = rt.find("shortcut-clear").unwrap();
        let reset = rt.find("shortcut-reset-all").unwrap();
        let close = rt.find("overlay-close").unwrap();
        assert!(clear.1 - reset.1 >= 44., "{size:?} {clear:?} {reset:?}");
        assert!(close.0 - reset.0 >= 63., "{size:?} {close:?} {reset:?}");
        assert!(clear.0 + 22. <= size.0 && close.0 + 22. <= size.0, "{size:?} {clear:?} {close:?}");
        click(&mut rt, "shortcut-clear");
        assert_eq!(crate::format_bar::tools(&rt.state)[0].shortcut, "F8");
        assert_eq!(rt.state.overlay.query.text, "", "{size:?} clear");
        assert_eq!(rt.presented_focus_key(), Some(FILTER), "{size:?} focus");
        commit(&mut rt, "bold f8");
        assert_eq!(rt.state.overlay.query.text, "bold f8", "{size:?} commit");
        assert!(rt.find("shortcut-bold").is_some());
        click(&mut rt, "shortcut-reset-all");
        assert_eq!(rt.state.overlay.query.text, "bold f8");
        assert_eq!(rt.state.overlay.panel, Some(Panel::Help));
        assert!(rt.find("shortcut-empty").is_some());
        assert!(rt.state.prefs.shortcuts.is_empty());
        assert!(rt.state.rows.is_empty());
    }
}

#[test]
fn rebinding_the_formula_command_frees_the_old_key_and_skips_preedit() {
    let mut s = empty();
    let id = s.doc.create(None, 0, "甲 乙").unwrap().focus.unwrap().id;
    s.refresh(true);
    s.prefs.shortcuts.replace(Action::Inline(TextFormat::Math), KeyPlatform::current(), vec![Chord::new(ChordKey::Function(8))]).unwrap();
    let mut rt = window(s, (1000., 760.));
    rt.update(|s, tx| s.focus(&id, false, Some((2, 2)), tx));
    frame(&mut rt);
    stroke(&mut rt, Key::Command('e'), Mods::CMD | Mods::SHIFT);
    assert!(rt.state.math.is_none());
    rt.ime(Ime::Preedit("wen".into(), None, vec![]));
    frame(&mut rt);
    press(&mut rt, Key::Function(8));
    assert!(rt.state.math.is_none());
    commit(&mut rt, "文");
    assert_eq!(rt.state.raw(&id, false), Some("甲 文乙"));
    press(&mut rt, Key::Function(8));
    assert!(rt.state.math.is_some());
    press(&mut rt, Key::Escape);
    assert!(rt.state.math.is_none());
    assert_eq!(rt.state.editing.as_deref(), Some(id.as_str()));
}

#[test]
fn find_dispatches_the_bound_action_instead_of_guessing_from_shift() {
    let mut s = empty();
    let a = s.doc.create(None, 0, "hit one").unwrap().focus.unwrap().id;
    let b = s.doc.create(None, 1, "hit two").unwrap().focus.unwrap().id;
    s.refresh(true);
    let platform = KeyPlatform::current();
    s.prefs.shortcuts.replace(Action::FindPrevious, platform, vec![Chord::new(ChordKey::Function(8))]).unwrap();
    s.prefs.shortcuts.replace(Action::Commands, platform, vec![Chord::new(ChordKey::Function(9))]).unwrap();
    let mut rt = window(s, (980., 730.));
    rt.update(|s, tx| s.focus(&a, false, Some((0, 0)), tx));
    frame(&mut rt);
    command(&mut rt, 'f');
    commit(&mut rt, "hit");
    press(&mut rt, Key::Function(8));
    assert_eq!(rt.state.editing.as_ref(), Some(&b));
    command(&mut rt, 'f');
    press(&mut rt, Key::Function(9));
    assert_eq!(rt.state.overlay.panel, Some(Panel::Commands));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn a_device_remembers_shortcuts_after_reopening_the_same_workspace() {
    use crate::storage::Storage;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.sqlite");
    {
        let (store, doc) = Storage::at(&path).unwrap();
        let mut rt = window(State::new(store, doc, false), (1000., 760.));
        rt.update(|s, tx| s.open(Panel::Help, tx));
        frame(&mut rt);
        click(&mut rt, "shortcut-jump");
        press(&mut rt, Key::Function(8));
    }
    let (store, doc) = Storage::at(&path).unwrap();
    let mut rt = window(State::new(store, doc, false), (1000., 760.));
    press(&mut rt, Key::Function(8));
    assert_eq!(rt.state.overlay.panel, Some(Panel::Search));
}
