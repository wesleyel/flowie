use super::*;
use crate::{
    Prefs,
    overlays::{Action, Panel},
    tests::{Window, click, command, commit, empty, frame, key, stroke, window},
};
use rune::{Ime, Key, KeyPlatform, Mods};

fn document(size: (f32, f32), count: usize, note: bool) -> Window {
    let mut s = empty();
    s.prefs.sidebar = false;
    s.prefs.typewriter_mode = true;
    s.doc.import_text(&"- line\n".repeat(count), None).unwrap();
    s.refresh(true);
    let id = s.rows.last().unwrap().id.clone();
    if note {
        s.doc.set_note(&id, "一条备注").unwrap();
        s.refresh(true);
    }
    let mut rt = window(s, size);
    rt.update(|s, tx| s.focus(&id, note, None, tx));
    settle(&mut rt);
    rt
}

fn settle(rt: &mut Window) {
    frame(rt);
    rt.settle_all();
    frame(rt);
}

fn assert_centered(rt: &Window) {
    let field = rt.state.field_key.as_deref().unwrap();
    let [_, y, _, h] = rt.input_caret(field).unwrap();
    let [_, top, _, height] = rt.elements().into_iter().find(|e| e.key.as_deref() == Some("page-scroll")).unwrap().rect;
    let center = (y + h * 0.5) - top;
    assert!(!rt.state.follow.pending);
    assert!((center - height * TARGET).abs() < 4., "line {center}, expected {}, scroll {}", height * TARGET, rt.state.page_scroll);
}

#[test]
fn typewriter_uses_the_viewport_and_clamps_both_ends() {
    assert_eq!(destination(450., 40., 600., 200., 900.), Some(340.));
    assert_eq!(destination(10., 40., 600., 10., 900.), Some(0.));
    assert_eq!(destination(600., 40., 600., 800., 900.), Some(900.));
    assert_eq!(destination(311., 40., 600., 200., 900.), None);
    assert_eq!(destination(100., 40., 0., 200., 900.), None);
    assert!((footer(800.) - 440.).abs() < 0.1);
    assert_eq!(footer(360.), 240.);
    assert!(!serde_json::from_str::<Prefs>("{}").unwrap().typewriter_mode);
}

#[test]
fn platform_shortcuts_settings_and_menus_share_a_non_document_preference() {
    for platform in [KeyPlatform::Mac, KeyPlatform::Windows, KeyPlatform::Linux] {
        let mut rt = window(empty(), (1150., 930.));
        rt.set_key_platform(platform);
        let (trigger, mods) = if platform == KeyPlatform::Mac {
            (Key::Command('t'), Mods::CMD | Mods::ALT)
        } else {
            (Key::Text("T".into()), Mods::ALT | Mods::SHIFT)
        };
        stroke(&mut rt, trigger.clone(), mods);
        assert!(rt.state.prefs.typewriter_mode, "{platform:?}");
        let saved = serde_json::to_value(&rt.state.prefs).unwrap();
        assert!(serde_json::from_value::<Prefs>(saved).unwrap().typewriter_mode);
        click(&mut rt, "page-more");
        click(&mut rt, "more-typewriter-mode");
        assert!(!rt.state.prefs.typewriter_mode);
        rt.update(|s, tx| s.open(Panel::Appearance, tx));
        frame(&mut rt);
        click(&mut rt, "typewriter-mode");
        assert!(rt.state.prefs.typewriter_mode);
        key(&mut rt, Key::Escape);
        rt.state.prefs.shortcuts.replace(Action::TypewriterMode, platform, vec![]).unwrap();
        stroke(&mut rt, trigger, mods);
        assert!(rt.state.prefs.typewriter_mode);
        assert!(!rt.state.doc.can_undo());
    }
}

#[test]
fn last_virtual_row_follows_the_actual_line_even_after_soft_wraps() {
    let mut rt = document((960., 600.), 160, false);
    assert!(rt.state.virtualized());
    assert_centered(&rt);
    commit(&mut rt, &"中文🌲 and more text ".repeat(18));
    settle(&mut rt);
    assert_centered(&rt);
    key(&mut rt, Key::Up);
    settle(&mut rt);
    assert_centered(&rt);
    command(&mut rt, 'z');
    settle(&mut rt);
    assert_eq!(rt.state.rows.last().unwrap().text, "line");
    assert_centered(&rt);
}

#[test]
fn wheel_scrolling_is_free_until_the_next_edit_or_explicit_toggle() {
    let mut rt = document((960., 600.), 45, false);
    commit(&mut rt, "一");
    settle(&mut rt);
    assert_centered(&rt);
    let original = rt.state.page_scroll;
    rt.wheel(520., 352., 118.);
    settle(&mut rt);
    let away = rt.state.page_scroll;
    assert!(original - away > 40., "{original} -> {away}");
    for _ in 0..5 {
        frame(&mut rt);
    }
    assert!((rt.state.page_scroll - away).abs() < 1.);
    commit(&mut rt, "二");
    settle(&mut rt);
    assert_centered(&rt);
    let revision = rt.state.doc.ws.tree.revision();
    rt.update(State::toggle_typewriter);
    settle(&mut rt);
    assert!(!rt.state.prefs.typewriter_mode);
    assert_eq!(rt.state.doc.ws.tree.revision(), revision);
    rt.update(State::toggle_typewriter);
    settle(&mut rt);
    assert_centered(&rt);
}

#[test]
fn keyboard_insets_and_composition_do_not_leave_a_pending_scroll_loop() {
    let mut rt = document((376., 780.), 44, true);
    rt.set_keyboard_inset(309.);
    settle(&mut rt);
    rt.ime(Ime::Preedit("zhong".into(), None, vec![]));
    frame(&mut rt);
    assert!(!rt.state.follow.pending);
    commit(&mut rt, "中");
    settle(&mut rt);
    assert_centered(&rt);
    rt.set_keyboard_inset(0.);
    settle(&mut rt);
    let y = rt.state.page_scroll;
    for _ in 0..6 {
        frame(&mut rt);
    }
    assert!(!rt.state.follow.pending);
    assert!((y - rt.state.page_scroll).abs() < 1.);
    assert_eq!(rt.state.rows.last().unwrap().note, "一条备注中");
}
