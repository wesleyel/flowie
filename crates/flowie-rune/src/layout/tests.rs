use super::ContentWidth::*;
use crate::{
    Prefs,
    overlays::{Action, Panel},
    tests::{Window, click, command, commit, empty, frame, key, window},
};
use rune::{Chord, Key, KeyPlatform};

fn rect(rt: &Window, key: &str) -> [f32; 4] {
    rt.elements().into_iter().find(|e| !e.exiting && e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("missing {key}")).rect
}

#[test]
fn width_uses_gpui_values_and_older_preferences_keep_their_other_settings() {
    for data in [r#"{"dark":true}"#, r#"{"dark":true,"content_width":"unknown"}"#] {
        let prefs: Prefs = serde_json::from_str(data).unwrap();
        assert!(prefs.dark);
        assert_eq!(prefs.content_width, Medium);
    }
    for (width, name, next) in [(Narrow, "narrow", Medium), (Medium, "medium", Full), (Full, "full", Narrow)] {
        assert_eq!(width.next(), next);
        let value = serde_json::to_value(Prefs { content_width: width, ..Prefs::default() }).unwrap();
        assert_eq!(value["content_width"], name);
        assert_eq!(serde_json::from_value::<Prefs>(value).unwrap().content_width, width);
    }
}

#[test]
fn real_title_and_virtual_outline_stay_centered_inside_the_pane() {
    for (width, rail) in [(1600., true), (1280., false), (650., false), (330., false)] {
        let mut s = empty();
        s.prefs.sidebar = rail;
        s.doc.import_text(&"- 一行中文\n".repeat(150), None).unwrap();
        s.refresh(true);
        let mut rt = window(s, (width, 740.));
        let [x, _, pane, _] = rect(&rt, "document");
        let inner = pane
            - if pane < 520. {
                24.
            } else if pane < 780. {
                40.
            } else {
                72.
            };
        for (mode, cap) in [(Narrow, 680.), (Medium, 960.), (Full, inner)] {
            rt.update(|s, _| s.set_content_width(mode));
            // The transition starts at the previous width. Check the final
            // positions with the same settling pass as other geometry tests.
            frame(&mut rt);
            rt.settle_all();
            frame(&mut rt);
            for id in ["lines", "page-title"] {
                let [left, _, w, _] = rect(&rt, id);
                assert!((w - inner.min(cap)).abs() < 1.1, "{id} {mode:?} {w}/{inner}");
                assert!((left + w * 0.5 - (x + pane * 0.5)).abs() < 1.1);
            }
        }
    }
}

#[test]
fn settings_palette_and_page_menu_share_the_active_width() {
    for (size, zh) in [((1180., 900.), true), ((320., 760.), false)] {
        let mut s = empty();
        s.prefs.zh = zh;
        let mut rt = window(s, size);
        rt.update(|s, tx| s.open(Panel::Appearance, tx));
        frame(&mut rt);
        for (id, expected) in [("width-full", Full), ("width-medium", Medium), ("width-narrow", Narrow)] {
            click(&mut rt, id);
            assert_eq!(rt.state.prefs.content_width, expected);
            assert!(rt.state.overlay.appearance_open());
        }
        rt.update(|s, tx| s.open(Panel::Commands, tx));
        frame(&mut rt);
        commit(&mut rt, if zh { "content width" } else { "内容宽度" });
        click(&mut rt, "palette-cmd-content-width");
        assert_eq!(rt.state.prefs.content_width, Medium);
        assert!(!rt.state.overlay.visible());
        if zh {
            click(&mut rt, "page-more");
            click(&mut rt, "more-content-width");
            assert_eq!(rt.state.prefs.content_width, Full);
        }
        assert!(!rt.state.doc.can_undo());
    }
}

#[test]
fn optional_width_binding_keeps_the_selection_and_does_not_consume_undo() {
    let mut s = empty();
    let id = s.doc.create(None, 0, "before").unwrap().focus.unwrap().id;
    s.refresh(true);
    assert!(Action::ContentWidth.shortcut(&s).is_empty());
    s.prefs.shortcuts.replace(Action::ContentWidth, KeyPlatform::current(), vec![Chord::parse("f8").unwrap()]).unwrap();
    let mut rt = window(s, (1400., 760.));
    rt.update(|s, tx| s.focus(&id, false, Some((6, 6)), tx));
    frame(&mut rt);
    commit(&mut rt, "中文");
    command(&mut rt, 'a');
    let before = rt.state.current_focus().unwrap();
    let revision = rt.state.doc.ws.tree.revision();
    key(&mut rt, Key::Function(8));
    assert_eq!(rt.state.prefs.content_width, Full);
    assert_eq!(rt.state.current_focus().as_ref(), Some(&before));
    assert_eq!(rt.state.doc.ws.tree.revision(), revision);
    command(&mut rt, 'z');
    assert_eq!(rt.state.raw(&id, false), Some("before"));
    assert_eq!(rt.state.prefs.content_width, Full);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn width_survives_a_restart() {
    use crate::{State, storage::Storage};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("width.sqlite");
    {
        let (store, doc) = Storage::at(&path).unwrap();
        let mut s = State::new(store, doc, false);
        s.set_content_width(Narrow);
    }
    let (store, doc) = Storage::at(&path).unwrap();
    assert_eq!(State::new(store, doc, false).prefs.content_width, Narrow);
}
