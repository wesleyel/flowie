use super::ParagraphEnter::{self, Newline, Split};
use crate::{
    Prefs,
    overlays::Panel,
    tests::{Window, click, command, commit, empty, frame, key, stroke, window},
};
use rune::{Ime, Key, Mods};

fn paragraph(mode: ParagraphEnter, text: &str, selection: (u32, u32)) -> Window {
    let mut s = empty();
    s.prefs.paragraph_enter = mode;
    let id = s.doc.create(None, 0, text).unwrap().focus.unwrap().id;
    s.doc.set_kind(&id, "paragraph").unwrap();
    s.refresh(true);
    let mut rt = window(s, (980., 720.));
    rt.update(|s, tx| s.focus(&id, false, Some(selection), tx));
    frame(&mut rt);
    rt
}

#[test]
fn old_or_unrecognized_paragraph_preferences_keep_the_default_and_other_fields() {
    for value in [r#"{"compact":true}"#, r#"{"compact":true,"paragraph_enter":"future"}"#, r#"{"compact":true,"paragraph_enter":null}"#] {
        let prefs: Prefs = serde_json::from_str(value).unwrap();
        assert!(prefs.compact);
        assert_eq!(prefs.paragraph_enter, Newline);
    }
    for (mode, name) in [(Newline, "newline"), (Split, "split")] {
        let value = serde_json::to_value(Prefs { paragraph_enter: mode, ..Prefs::default() }).unwrap();
        assert_eq!(value["paragraph_enter"], name);
        assert_eq!(serde_json::from_value::<Prefs>(value).unwrap().paragraph_enter, mode);
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn paragraph_setting_survives_restart_without_creating_a_document_edit() {
    use crate::{State, storage::Storage};
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("paragraph.sqlite");
    {
        let (store, doc) = Storage::at(&db).unwrap();
        let mut s = State::new(store, doc, false);
        s.set_paragraph_enter(Split);
        assert!(!s.doc.can_undo());
    }
    let (store, doc) = Storage::at(&db).unwrap();
    assert_eq!(State::new(store, doc, false).prefs.paragraph_enter, Split);
}

#[test]
fn narrow_and_wide_settings_can_switch_both_ways_in_place() {
    for (size, zh) in [((320., 690.), false), ((1080., 800.), true)] {
        let mut s = empty();
        s.prefs.zh = zh;
        let mut rt = window(s, size);
        rt.update(|s, tx| s.open(Panel::Appearance, tx));
        frame(&mut rt);
        rt.update(|_, tx| tx.scroll_into_view("paragraph-enter"));
        frame(&mut rt);
        rt.settle_all();
        frame(&mut rt);
        for (target, mode) in [("paragraph-split", Split), ("paragraph-newline", Newline)] {
            click(&mut rt, target);
            assert_eq!(rt.state.prefs.paragraph_enter, mode, "{size:?}");
            assert!(rt.state.overlay.appearance_open());
        }
        assert!(!rt.state.doc.can_undo());
    }
}

#[test]
fn a_styled_selection_splits_once_and_restores_the_rich_tail_caret() {
    let original = "**甲🌲乙**";
    for mode in [Split, Newline] {
        let mut rt = paragraph(mode, original, (3, 5));
        if mode == Newline {
            key(&mut rt, Key::Enter);
            assert_eq!(rt.state.rows.len(), 1);
            assert_eq!(rt.state.rows[0].text, "**甲\n乙**");
            assert_eq!(rt.state.current_focus().unwrap().start, 4);
        }
        key(&mut rt, Key::Enter);
        assert_eq!(rt.state.rows.len(), 2);
        assert_eq!(rt.state.rows[0].text, "**甲**");
        assert_eq!(rt.state.rows[1].text, "**乙**");
        assert_eq!(rt.state.rows[1].kind, "paragraph");
        assert_eq!(rt.state.current_focus().unwrap().start, 2);
        command(&mut rt, 'z');
        assert_eq!(rt.state.rows.len(), 1);
        assert_eq!(rt.state.rows[0].text, if mode == Newline { "**甲\n乙**" } else { original });
        assert_eq!(rt.state.prefs.paragraph_enter, mode);
        command(&mut rt, 'y');
        assert_eq!(rt.state.current_focus().unwrap().start, 2);
        commit(&mut rt, "新");
        assert_eq!(rt.state.rows[1].text, "**新乙**");
    }
}

#[test]
fn empty_lists_mirrors_and_expanded_parents_follow_the_shared_document_rules() {
    use crate::edit::rich;
    use flowie_core::{BlockKind, ROOT};

    for mode in [Split, Newline] {
        let mut s = empty();
        let tree = &mut s.doc.ws.tree;
        for kind in [BlockKind::Todo, BlockKind::Numbered, BlockKind::Paragraph] {
            let id = tree.create_at(ROOT, 0, "");
            tree.set_kind(id, kind);
            let after = rich::enter(tree, id, 0..0, ROOT, mode);
            assert_eq!(after.node, id);
            assert_eq!(tree.kind(id), BlockKind::Bullet);
        }
        let text = "**正文**";
        let source = tree.create_at(ROOT, 0, text);
        tree.set_kind(source, BlockKind::Paragraph);
        let mirror = tree.create_mirror(source, ROOT, 1).unwrap();
        let sibling = rich::enter(tree, mirror, 2..2, ROOT, mode);
        assert_eq!(tree.children(ROOT)[2], sibling.node);
        assert_eq!(tree.kind(sibling.node), BlockKind::Bullet);
        assert_eq!(tree.content(mirror).text, text);

        let child = tree.create_at(source, 0, "任务");
        tree.set_kind(child, BlockKind::Todo);
        tree.set_collapsed(source, false);
        let mut end = text.len();
        if mode == Newline {
            let first = rich::enter(tree, source, end..end, ROOT, mode);
            assert_eq!(first.node, source);
            end = first.offset;
        }
        let after = rich::enter(tree, source, end..end, ROOT, mode);
        assert_eq!(tree.children(source), &[after.node, child]);
        assert_eq!(tree.kind(after.node), BlockKind::Todo);
        assert_eq!(tree.node(source).text, text);
    }
}

#[test]
fn shift_enter_and_preedit_stay_inside_a_split_paragraph() {
    let mut rt = paragraph(Split, "甲乙", (1, 1));
    rt.ime(Ime::Preedit("xin".into(), None, vec![]));
    frame(&mut rt);
    key(&mut rt, Key::Enter);
    assert_eq!(rt.state.rows.len(), 1);
    assert_eq!(rt.state.rows[0].text, "甲乙");
    commit(&mut rt, "新");
    stroke(&mut rt, Key::Enter, Mods::SHIFT);
    assert_eq!(rt.state.rows.len(), 1);
    assert_eq!(rt.state.rows[0].text, "甲新\n乙");
    key(&mut rt, Key::Enter);
    assert_eq!(rt.state.rows[0].text, "甲新\n");
    assert_eq!(rt.state.rows[1].text, "乙");
}

#[test]
fn repeated_return_leaves_an_empty_paragraph_then_behaves_like_a_bullet() {
    for mode in [Split, Newline] {
        let mut rt = paragraph(mode, "正文", (2, 2));
        if mode == Newline {
            key(&mut rt, Key::Enter);
            assert_eq!(rt.state.rows[0].text, "正文\n");
        }
        key(&mut rt, Key::Enter);
        assert_eq!(rt.state.rows[0].text, "正文");
        assert_eq!(rt.state.rows[1].kind, "paragraph");
        let blank = rt.state.rows[1].id.clone();
        key(&mut rt, Key::Enter);
        assert_eq!(rt.state.rows.len(), 2);
        assert_eq!(rt.state.rows[1].id, blank);
        assert_eq!(rt.state.rows[1].kind, "bullet");
        key(&mut rt, Key::Enter);
        assert_eq!(rt.state.rows.len(), 3);
        assert_eq!(rt.state.rows[2].kind, "bullet");
        assert_eq!(rt.state.editing.as_ref(), Some(&rt.state.rows[2].id));
    }
}

#[test]
fn returns_in_notes_and_titles_keep_their_own_destinations() {
    for mode in [Split, Newline] {
        let mut rt = paragraph(mode, "标题", (1, 1));
        let id = rt.state.rows[0].id.clone();
        rt.update(|s, tx| {
            s.doc.set_note(&id, "第一行\n第二行").unwrap();
            s.refresh(true);
            s.focus(&id, true, None, tx);
        });
        frame(&mut rt);
        key(&mut rt, Key::Enter);
        assert_eq!(rt.state.rows[0].note, "第一行\n第二行\n");
        key(&mut rt, Key::Enter);
        assert!(!rt.state.note_mode);
        assert_eq!(rt.state.rows[0].note, "第一行\n第二行");
        assert_eq!(rt.state.rows[1].kind, "paragraph");
        rt.update(|s, tx| {
            s.doc.create(Some(&id), 0, "子项").unwrap();
            s.go(Some(id.clone()), tx);
            s.focus(&id, false, Some((1, 1)), tx);
        });
        frame(&mut rt);
        key(&mut rt, Key::Enter);
        assert_eq!(rt.state.raw(&id, false), Some("标题"));
        assert_eq!(rt.state.rows.len(), 1);
        assert_eq!(rt.state.rows[0].text, "子项");
        assert_eq!(rt.state.editing.as_ref(), Some(&rt.state.rows[0].id));
    }
}
