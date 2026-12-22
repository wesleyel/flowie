use super::*;
use crate::{
    edit::field,
    overlays::{Action, Panel},
    tests::{Window, click, commit, empty, frame, key, stroke, window},
};
use rune::{Chord, Ime, Key, KeyPlatform, Mods};

fn mirrored() -> (State, String, String) {
    let mut s = empty();
    s.prefs.sidebar = false;
    let tree = &mut s.doc.ws.tree;
    let source = tree.create_at(ROOT, 0, "原文🌲");
    tree.create_at(source, 0, "普通子项");
    tree.create_at(ROOT, 1, "普通条目");
    let mirror = tree.create_mirror(source, ROOT, 2).unwrap();
    tree.set_collapsed(mirror, false);
    s.doc.ws.commit_with_imports(None, None, None);
    s.refresh(true);
    (s, source.to_string(), mirror.to_string())
}

fn palette(rt: &mut Window, query: &str, command: &str) {
    rt.update(|s, tx| s.open(Panel::Commands, tx));
    frame(rt);
    commit(rt, query);
    click(rt, &format!("palette-cmd-{command}"));
    assert!(!rt.state.overlay.visible());
}

#[test]
fn source_follows_the_selection_head_but_context_targets_the_clicked_occurrence() {
    let (mut s, source, mirror) = mirrored();
    let mut tx = Tx::default();
    s.select(&source, false, &mut tx);
    s.select(&mirror, true, &mut tx);
    assert!(Action::MirrorSource.available(&s));
    let mut rt = window(s, (1000., 880.));
    let context = |rt: &mut Window, id: &str| {
        let (x, y) = rt.find(&format!("row-more-{id}")).unwrap();
        rt.pointer_move(x, y);
        rt.secondary_down(x, y);
        rt.secondary_up(x, y);
        frame(rt);
    };
    context(&mut rt, &source);
    assert!(rt.find("row-mirror-source").is_none());
    key(&mut rt, Key::Escape);
    context(&mut rt, &mirror);
    // Reopen immediately, without waiting for a previous menu to fade.
    let (_, locate) = rt.find("row-mirror-source").unwrap();
    let (_, complete) = rt.find("row-complete").unwrap();
    assert!(complete - locate >= 35.);
    click(&mut rt, "row-mirror-source");
    assert_eq!(rt.state.editing.as_ref(), Some(&source));
    assert_eq!(rt.state.fields[&field(&source, false)].focus, "原文🌲".len());
    assert!(rt.state.selected.is_empty() && rt.state.root.is_none() && rt.state.back.is_empty());
    assert!(!Action::MirrorSource.available(&rt.state));
}

#[test]
fn source_excludes_virtual_children_preedit_hidden_completed_and_deleted_records() {
    let (mut s, source, mirror) = mirrored();
    let source = source.parse().unwrap();
    let virtual_child = s.rows.iter().find(|r| r.node.is_virtual()).unwrap().id.clone();
    let mut tx = Tx::default();
    s.focus(&virtual_child, false, None, &mut tx);
    assert!(!Action::MirrorSource.available(&s));
    s.focus(&mirror, false, None, &mut tx);
    assert!(Action::MirrorSource.available(&s));
    let input = field(&mirror, false);
    s.fields.get_mut(&input).unwrap().ime(&Ime::Preedit("zhong".into(), None, vec![]));
    for action in [Action::MirrorSource, Action::Calendar, Action::ScrollBottom] {
        assert!(!action.available(&s));
        action.run(&mut s, &mut tx);
    }
    assert!(s.fields[&input].is_composing());
    assert_eq!(s.editing.as_ref(), Some(&mirror));
    assert_eq!(s.doc.ws.tree.node(source).text, "原文🌲");
    s.fields.get_mut(&input).unwrap().cancel_composition();
    s.doc.ws.tree.set_completed(source, true);
    s.doc.set_hide_completed(true);
    assert!(!Action::MirrorSource.available(&s));
    s.doc.set_hide_completed(false);
    assert!(Action::MirrorSource.available(&s));
    s.doc.ws.tree.trash(source);
    assert!(!Action::MirrorSource.available(&s));
    Action::MirrorSource.run(&mut s, &mut tx);
    assert!(s.back.is_empty());
    assert_eq!(s.editing.as_ref(), Some(&mirror));
}

#[test]
fn mirror_page_title_palette_and_reading_mode_use_the_canonical_parent_and_back_history() {
    let mut s = empty();
    let tree = &mut s.doc.ws.tree;
    let folder = tree.create_at(ROOT, 0, "原文页面");
    for i in 0..130 {
        tree.create_at(folder, i, "其它内容");
    }
    let leaf = tree.create_at(folder, 130, "原文");
    let mirror = tree.create_mirror(leaf, ROOT, 1).unwrap().to_string();
    let (folder, leaf) = (folder.to_string(), leaf.to_string());
    s.doc.ws.commit_with_imports(None, None, None);
    s.refresh(true);
    let mut rt = window(s, (1000., 880.));
    rt.update(|s, tx| {
        s.go(Some(mirror.clone()), tx);
        s.focus(&mirror, false, None, tx);
    });
    frame(&mut rt);
    assert!(Action::MirrorSource.available(&rt.state));
    palette(&mut rt, "镜像源", "mirror-source");
    settle(&mut rt);
    assert_eq!(rt.state.root.as_ref(), Some(&folder));
    assert_eq!(rt.state.editing.as_ref(), Some(&leaf));
    assert!(rt.state.page_scroll > 1000.);
    rt.update(|s, tx| Action::Back.run(s, tx));
    frame(&mut rt);
    assert_eq!(rt.state.root.as_ref(), Some(&mirror));
    rt.update(|s, tx| s.toggle_reading(tx));
    frame(&mut rt);
    click(&mut rt, "page-more");
    click(&mut rt, "more-mirror-source");
    settle(&mut rt);
    assert_eq!(rt.state.root.as_ref(), Some(&folder));
    assert_eq!(rt.state.reading_match.as_ref(), Some(&leaf));
    assert!(rt.state.page_scroll > 1000.);
    assert!(rt.state.reading_mode && rt.state.editing.is_none() && rt.state.fields.is_empty());
}

#[test]
fn calendar_palette_and_shortcut_preserve_selection_without_creating_a_journal() {
    let (mut s, source, _) = mirrored();
    let platform = KeyPlatform::Windows;
    s.prefs.shortcuts.replace(Action::Calendar, platform, vec![Chord::parse("f8").unwrap()]).unwrap();
    let mut rt = window(s, (900., 660.));
    rt.set_key_platform(platform);
    rt.update(|s, tx| s.focus(&source, false, Some((2, 0)), tx));
    frame(&mut rt);
    let revision = rt.state.doc.ws.tree.revision();
    for shortcut in [false, true] {
        if shortcut {
            key(&mut rt, Key::Function(8));
        } else {
            palette(&mut rt, "calendar", "calendar");
        }
        assert!(rt.state.sidebar.calendar.is_some());
        key(&mut rt, Key::Escape);
        assert!(rt.state.sidebar.calendar.is_none());
        let input = field(&source, false);
        let edit = &rt.state.fields[&input];
        assert_eq!((edit.anchor, edit.focus), ("原文".len(), 0));
        assert!(rt.elements().iter().any(|e| e.focused && e.key.as_ref() == Some(&input)));
        assert_eq!(rt.state.doc.ws.tree.revision(), revision);
        assert!(rt.state.back.is_empty());
    }
}

fn settle(rt: &mut Window) {
    frame(rt);
    rt.settle_all();
    frame(rt);
}

#[test]
fn page_edge_keys_scroll_the_virtual_page_without_moving_caret_or_block_selection() {
    for platform in [KeyPlatform::Mac, KeyPlatform::Windows, KeyPlatform::Linux] {
        let mut s = empty();
        s.prefs.sidebar = false;
        s.prefs.typewriter_mode = true;
        s.doc.import_text(&"- 行内文字🌲\n".repeat(160), None).unwrap();
        s.refresh(true);
        let id = s.rows[5].id.clone();
        let mut rt = window(s, (980., 600.));
        rt.set_key_platform(platform);
        let (up, down, mods) = if platform == KeyPlatform::Mac {
            (Key::Up, Key::Down, Mods::CMD | Mods::ALT)
        } else {
            (Key::Home, Key::End, Mods::CMD | Mods::CTRL)
        };
        rt.update(|s, tx| s.focus(&id, false, Some((3, 1)), tx));
        settle(&mut rt);
        let revision = rt.state.doc.ws.tree.revision();
        stroke(&mut rt, down.clone(), mods);
        settle(&mut rt);
        let bottom = rt.state.page_scroll;
        assert!(bottom > 2000., "{platform:?}: {bottom}");
        let edit = &rt.state.fields[&field(&id, false)];
        assert_eq!((edit.anchor, edit.focus), ("行内文".len(), "行".len()));
        // The caret can stay focused even when Rune culls the editor
        // from the draw list. Check the input route, not its current rect.
        rt.update(|s, tx| {
            assert!(tx.text_focused());
            assert_eq!(tx.focused(), s.field_key.as_deref());
        });
        stroke(&mut rt, up.clone(), mods);
        settle(&mut rt);
        assert!(rt.state.page_scroll < 1.);
        rt.update(|s, tx| {
            s.select(&id, false, tx);
            let other = s.rows[11].id.clone();
            s.select(&other, true, tx);
        });
        settle(&mut rt);
        let selection = rt.state.selected.clone();
        stroke(&mut rt, down, mods);
        settle(&mut rt);
        assert!((rt.state.page_scroll - bottom).abs() < 2.);
        stroke(&mut rt, up, mods);
        settle(&mut rt);
        assert_eq!(rt.state.selected, selection);
        assert!(rt.state.page_scroll < 1.);
        assert_eq!(rt.state.doc.ws.tree.revision(), revision);
        assert!(rt.state.back.is_empty());
    }
}

#[test]
fn explicit_page_scroll_wins_over_pending_caret_follow_and_ignores_search_text_fields() {
    let mut s = empty();
    s.prefs.typewriter_mode = true;
    s.doc.import_text(&"- line\n".repeat(140), None).unwrap();
    s.refresh(true);
    let id = s.rows[4].id.clone();
    let mut rt = window(s, (980., 600.));
    rt.set_key_platform(KeyPlatform::Windows);
    rt.update(|s, tx| {
        s.focus(&id, false, None, tx);
        Action::ScrollBottom.run(s, tx);
    });
    settle(&mut rt);
    assert!(rt.state.page_scroll > 2000.);
    commit(&mut rt, "编辑");
    settle(&mut rt);
    assert_eq!(rt.state.rows[4].text, "line编辑");
    let y = rt.find(&field(&id, false)).expect("typing returns to the off-screen caret").1;
    assert!((1.0..600.0).contains(&y));
    rt.update(|s, tx| Action::ScrollBottom.run(s, tx));
    settle(&mut rt);
    assert!(rt.state.page_scroll > 2000.);
    palette(&mut rt, "scroll to top", "scroll-top");
    settle(&mut rt);
    assert!(rt.state.page_scroll < 1.);
    rt.update(|s, tx| s.open(Panel::Search, tx));
    frame(&mut rt);
    stroke(&mut rt, Key::End, Mods::CMD | Mods::CTRL);
    settle(&mut rt);
    assert!(rt.state.overlay.visible() && rt.state.page_scroll < 1.);
    key(&mut rt, Key::Escape);
    rt.update(|s, tx| s.find_here(tx));
    settle(&mut rt);
    let before = rt.state.page_scroll;
    stroke(&mut rt, Key::End, Mods::CMD | Mods::CTRL);
    settle(&mut rt);
    assert!(rt.state.find.is_some() && (rt.state.page_scroll - before).abs() < 1.);
}

#[test]
fn navigation_overrides_round_trip_and_leave_native_selection_keys_alone() {
    let (mut s, source, mirror) = mirrored();
    let p = KeyPlatform::Windows;
    let prefs = &mut s.prefs.shortcuts;
    let chord = |key: &str| Chord::parse(key).unwrap();
    assert!(prefs.replace(Action::Calendar, p, vec![chord("ctrl+home")]).is_err());
    for key in ["home", "end", "ctrl+shift+home", "ctrl+shift+end"] {
        assert!(prefs.replace(Action::ScrollTop, p, vec![chord(key)]).is_err(), "{key}");
    }
    prefs.replace(Action::ScrollTop, p, vec![]).unwrap();
    prefs.replace(Action::ScrollBottom, p, vec![chord("f8")]).unwrap();
    prefs.replace(Action::MirrorSource, p, vec![chord("ctrl+home")]).unwrap();
    prefs.replace(Action::Calendar, p, vec![chord("ctrl+end")]).unwrap();
    let stored = serde_json::to_value(&*prefs).unwrap();
    assert_eq!(stored["windows"]["scroll-top"], serde_json::json!([]));
    assert_eq!(stored["windows"]["scroll-bottom"][0], "f8");
    assert_eq!(stored["windows"]["mirror-source"][0], "ctrl-home");
    assert_eq!(stored["windows"]["calendar"][0], "ctrl-end");
    *prefs = serde_json::from_value(stored).unwrap();
    let mut rt = window(s, (980., 600.));
    rt.set_key_platform(p);
    rt.update(|s, tx| s.focus(&mirror, false, None, tx));
    settle(&mut rt);
    stroke(&mut rt, Key::Home, Mods::CMD | Mods::CTRL);
    assert_eq!(rt.state.editing.as_ref(), Some(&source));
    stroke(&mut rt, Key::End, Mods::CMD | Mods::CTRL);
    assert!(rt.state.sidebar.calendar.is_some());
}
