use super::*;
use crate::tests::{Window, command, commit, empty, frame, key, stroke, window};
use rune::{Ime, Key, KeyPlatform, Mods};

fn add(s: &mut State, parent: Option<&str>, label: &str) -> String {
    s.doc.create(parent, u32::MAX, label).unwrap().focus.unwrap().id
}

fn focus(rt: &mut Window, id: &str, note: bool, at: u32) {
    rt.update(|s, tx| s.focus(id, note, Some((at, at)), tx));
    frame(rt);
}

fn check(rt: &Window, id: &str, note: bool, at: u32) {
    let f = rt.state.current_focus().expect("visible document caret");
    assert_eq!((f.id.as_str(), rt.state.note_mode, f.start, f.end), (id, note, at, at));
    assert!(rt.state.fields[rt.state.field_key.as_ref().unwrap()].focused);
}

#[test]
fn undo_and_redo_follow_body_and_note_carets_across_pages_without_adding_navigation_steps() {
    for note in [false, true] {
        let mut s = empty();
        let a = add(&mut s, None, "甲页");
        let row = add(&mut s, Some(&a), "甲🌲乙");
        s.doc.set_note(&row, "甲🌲乙").unwrap();
        let b = add(&mut s, None, "乙页");
        let other = add(&mut s, Some(&b), "另一行");
        s.refresh(true);
        s.go(Some(a.clone()), &mut Tx::default());
        let mut rt = window(s, (970., 730.));
        focus(&mut rt, &row, note, 4);
        key(&mut rt, Key::Left);
        commit(&mut rt, "中文");
        assert_eq!(rt.state.raw(&row, note), Some("甲🌲中文乙"));
        rt.update(|s, tx| s.go(Some(b.clone()), tx));
        focus(&mut rt, &other, false, 0);
        let back = rt.state.back.clone();
        command(&mut rt, 'z');
        assert_eq!(rt.state.root.as_ref(), Some(&a));
        assert_eq!(rt.state.raw(&row, note), Some("甲🌲乙"));
        assert_eq!(rt.state.back, back);
        check(&rt, &row, note, 3);
        rt.update(|s, tx| s.go(Some(b.clone()), tx));
        focus(&mut rt, &other, false, 0);
        command(&mut rt, 'y');
        assert_eq!(rt.state.root.as_ref(), Some(&a));
        assert_eq!(rt.state.raw(&row, note), Some("甲🌲中文乙"));
        check(&rt, &row, note, 5);
    }
}

fn mirrors() -> (Window, String, String, String) {
    let mut s = empty();
    let source = add(&mut s, None, "来源");
    let child = add(&mut s, Some(&source), "**甲乙**");
    s.doc.set_note(&child, "说明").unwrap();
    let page = add(&mut s, None, "引用页");
    for _ in 0..2 {
        let id = s.doc.ws.tree.create_mirror(source.parse().unwrap(), page.parse().unwrap(), 0).unwrap();
        s.doc.ws.tree.set_collapsed(id, false);
    }
    s.doc.ws.commit_with_imports(None, None, None);
    s.refresh(true);
    s.go(Some(page.clone()), &mut Tx::default());
    let first = s.rows[1].id.clone();
    let second = s.rows[3].id.clone();
    (window(s, (970., 730.)), page, first, second)
}

#[test]
fn note_history_stays_in_the_second_visible_mirror_despite_its_external_source() {
    let (mut rt, page, first, second) = mirrors();
    focus(&mut rt, &second, true, 1);
    commit(&mut rt, "🌲");
    assert_eq!(rt.state.raw(&first, true), Some("说🌲明"));
    focus(&mut rt, &first, false, 0);
    command(&mut rt, 'z');
    assert_eq!(rt.state.root.as_ref(), Some(&page));
    assert_eq!(rt.state.raw(&first, true), Some("说明"));
    check(&rt, &second, true, 1);
    focus(&mut rt, &first, true, 0);
    command(&mut rt, 'y');
    assert_eq!(rt.state.root.as_ref(), Some(&page));
    check(&rt, &second, true, 3);
}

#[test]
fn consecutive_note_keystrokes_coalesce_between_distinct_body_runs() {
    let mut s = empty();
    let row = add(&mut s, None, "甲");
    s.refresh(true);
    let mut rt = window(s, (970., 730.));
    focus(&mut rt, &row, false, 1);
    commit(&mut rt, "乙");
    stroke(&mut rt, Key::Enter, Mods::ALT);
    key(&mut rt, Key::Text("a".into()));
    key(&mut rt, Key::Text("b".into()));
    commit(&mut rt, "中文🌲");
    check(&rt, &row, true, 6);
    stroke(&mut rt, Key::Enter, Mods::ALT);
    commit(&mut rt, "丙");
    command(&mut rt, 'z');
    assert_eq!(rt.state.raw(&row, false), Some("甲乙"));
    assert_eq!(rt.state.raw(&row, true), Some("ab中文🌲"));
    check(&rt, &row, false, 2);
    command(&mut rt, 'z');
    assert_eq!(rt.state.raw(&row, false), Some("甲乙"));
    assert_eq!(rt.state.raw(&row, true), Some(""));
    check(&rt, &row, true, 0);
    command(&mut rt, 'z');
    assert_eq!(rt.state.raw(&row, false), Some("甲"));
    check(&rt, &row, false, 1);
    command(&mut rt, 'y');
    command(&mut rt, 'y');
    assert_eq!(rt.state.raw(&row, true), Some("ab中文🌲"));
    check(&rt, &row, true, 6);
}

#[test]
fn note_typing_keeps_mirror_occurrences_and_replacements_separate() {
    let (mut rt, _, first, second) = mirrors();
    focus(&mut rt, &first, true, 2);
    commit(&mut rt, "甲");
    focus(&mut rt, &second, true, 3);
    commit(&mut rt, "乙");
    commit(&mut rt, "丙");
    assert_eq!(rt.state.raw(&first, true), Some("说明甲乙丙"));
    stroke(&mut rt, Key::Left, Mods::SHIFT);
    commit(&mut rt, "新");
    command(&mut rt, 'z');
    assert_eq!(rt.state.raw(&first, true), Some("说明甲乙丙"));
    check(&rt, &second, true, 4);
    command(&mut rt, 'z');
    assert_eq!(rt.state.raw(&first, true), Some("说明甲"));
    check(&rt, &second, true, 3);
    command(&mut rt, 'z');
    check(&rt, &first, true, 2);
}

#[test]
fn undo_reopens_the_exact_mirror_note_hidden_by_a_branch_or_page_depth_fold() {
    for entire_page in [false, true] {
        let (mut rt, page, first, second) = mirrors();
        let parent = rt.state.rows[2].id.clone();
        let source = rt.state.doc.ws.tree.source(parent.parse().unwrap());
        focus(&mut rt, &second, true, 1);
        if entire_page {
            rt.set_key_platform(KeyPlatform::Windows);
            stroke(&mut rt, Key::Text("1".into()), Mods::ALT);
        } else {
            rt.update(|s, tx| s.collapse(&parent, true, tx));
            frame(&mut rt);
        }
        check(&rt, &parent, false, 2);
        assert!(!rt.state.row_by_id.contains_key(&second));
        assert_eq!(rt.state.row_by_id.contains_key(&first), !entire_page);
        assert!(!rt.state.doc.ws.tree.node(source).collapsed);
        command(&mut rt, 'z');
        assert_eq!(rt.state.root.as_ref(), Some(&page));
        check(&rt, &second, true, 1);
        command(&mut rt, 'y');
        assert_eq!(rt.state.root.as_ref(), Some(&page));
        check(&rt, &parent, false, 2);
        assert!(!rt.state.doc.ws.tree.node(source).collapsed);
    }
}

#[test]
fn redo_follows_a_new_sibling_in_the_second_mirror_after_focus_has_moved() {
    let (mut rt, page, first, second) = mirrors();
    focus(&mut rt, &second, false, 3);
    key(&mut rt, Key::Enter);
    let tail = rt.state.rows[5].id.clone();
    assert_eq!(rt.state.raw(&tail, false), Some("**乙**"));
    check(&rt, &tail, false, 2);
    command(&mut rt, 'z');
    assert_eq!(rt.state.root.as_ref(), Some(&page));
    assert_eq!(rt.state.raw(&second, false), Some("**甲乙**"));
    check(&rt, &second, false, 3);
    focus(&mut rt, &first, false, 0);
    command(&mut rt, 'y');
    assert_eq!(rt.state.root.as_ref(), Some(&page));
    check(&rt, &tail, false, 2);
    commit(&mut rt, "🌲");
    assert_eq!(rt.state.raw(&tail, false), Some("**🌲乙**"));
}

#[test]
fn history_on_the_source_title_stays_in_the_open_mirror_title() {
    let mut s = empty();
    let source = add(&mut s, None, "原文");
    add(&mut s, Some(&source), "子项");
    let mirror = s.doc.mirror_to(std::slice::from_ref(&source), None).unwrap().focus.unwrap().id;
    s.refresh(true);
    let mut rt = window(s, (1000., 720.));
    focus(&mut rt, &source, false, 1);
    commit(&mut rt, "🌲");
    rt.update(|s, tx| s.go(Some(mirror.clone()), tx));
    frame(&mut rt);
    command(&mut rt, 'z');
    assert_eq!(rt.state.root.as_ref(), Some(&mirror));
    assert_eq!(rt.state.title_raw(), "原文");
    check(&rt, &mirror, false, 1);
    command(&mut rt, 'y');
    check(&rt, &mirror, false, 3);
    assert_eq!(rt.state.title_raw(), "原🌲文");
}

#[test]
fn retyping_a_temporarily_blank_title_updates_only_default_backlinks_on_ime_commit() {
    let mut s = empty();
    let title = add(&mut s, None, "Alpha: original");
    let links = |stem: &str, full: &str| format!("[{stem}](flowie:{title}) [{full}](flowie:{title}) [别名](flowie:{title})");
    let old = links("Alpha", "Alpha: original");
    let new = links("乙组", "乙组: 新释义");
    let reference = add(&mut s, None, &old);
    s.doc.set_note(&reference, &old).unwrap();
    s.refresh(true);
    let mut rt = window(s, (970., 730.));
    focus(&mut rt, &title, false, 1);
    command(&mut rt, 'a');
    key(&mut rt, Key::Backspace);
    assert_eq!(rt.state.raw(&title, false), Some(""));
    rt.ime(Ime::Preedit("yizu".into(), None, vec![]));
    frame(&mut rt);
    assert_eq!(rt.state.raw(&title, false), Some(""));
    assert_eq!(rt.state.raw(&reference, false), Some(old.as_str()));
    commit(&mut rt, "乙组: 新释义");
    for note in [false, true] {
        assert_eq!(rt.state.raw(&reference, note), Some(new.as_str()));
    }
    command(&mut rt, 'z');
    assert_eq!(rt.state.raw(&title, false), Some("Alpha: original"));
    assert_eq!(rt.state.raw(&reference, false), Some(old.as_str()));
    assert_eq!(rt.state.raw(&reference, true), Some(old.as_str()));
    command(&mut rt, 'y');
    assert_eq!(rt.state.raw(&reference, true), Some(new.as_str()));
}

#[test]
fn clearing_and_renaming_a_virtual_row_uses_the_source_label_and_visible_caret() {
    let (mut rt, _, first, second) = mirrors();
    let target = rt.state.doc.ws.tree.source(second.parse().unwrap());
    let old = format!("[甲乙](flowie:{target})");
    let reference = add(&mut rt.state, None, &old).parse::<NodeId>().unwrap();
    rt.state.refresh(true);
    focus(&mut rt, &second, false, 3);
    command(&mut rt, 'a');
    key(&mut rt, Key::Backspace);
    commit(&mut rt, "新标题");
    assert_eq!(rt.state.raw(&first, false), Some("新标题"));
    assert_eq!(rt.state.doc.ws.tree.node(reference).text, format!("[新标题](flowie:{target})"));
    command(&mut rt, 'z');
    assert_eq!(rt.state.raw(&first, false), Some("**甲乙**"));
    assert_eq!(rt.state.doc.ws.tree.node(reference).text, old);
    assert_eq!(rt.state.editing.as_ref(), Some(&second));
}

#[test]
fn ending_a_blank_edit_discards_the_old_label_across_pages_and_history() {
    for undo_redo in [false, true] {
        let mut s = empty();
        let title = add(&mut s, None, "原题");
        let alias = format!("[原题](flowie:{title})");
        let reference = add(&mut s, None, &alias);
        s.refresh(true);
        let mut rt = window(s, (970., 730.));
        focus(&mut rt, &title, false, 1);
        command(&mut rt, 'a');
        key(&mut rt, Key::Backspace);
        if undo_redo {
            command(&mut rt, 'z');
            command(&mut rt, 'y');
        } else {
            rt.update(|s, tx| s.go(Some(reference.clone()), tx));
            rt.update(|s, tx| s.go(None, tx));
            focus(&mut rt, &title, false, 0);
        }
        assert_eq!(rt.state.raw(&title, false), Some(""));
        commit(&mut rt, "另起一题");
        assert_eq!(rt.state.raw(&title, false), Some("另起一题"));
        assert_eq!(rt.state.raw(&reference, false), Some(alias.as_str()));
    }
}

#[test]
fn history_after_forward_delete_and_backspace_restores_distinct_caret_endpoints() {
    for (key_event, at) in [(Key::Delete, 1), (Key::Backspace, 3)] {
        let mut s = empty();
        let id = add(&mut s, None, "甲🌲乙");
        s.refresh(true);
        let mut rt = window(s, (960., 620.));
        focus(&mut rt, &id, false, at);
        key(&mut rt, key_event);
        assert_eq!(rt.state.raw(&id, false), Some("甲乙"));
        command(&mut rt, 'z');
        assert_eq!(rt.state.raw(&id, false), Some("甲🌲乙"));
        check(&rt, &id, false, at);
        command(&mut rt, 'y');
        check(&rt, &id, false, 1);
    }
}

#[test]
fn hidden_completion_skips_the_branch_and_undo_returns_to_the_original_field() {
    for note in [false, true] {
        let mut s = empty();
        let task = add(&mut s, None, "甲🌲乙");
        s.doc.set_note(&task, "注🌲释").unwrap();
        add(&mut s, Some(&task), "子项");
        let next = add(&mut s, None, "下一项");
        s.doc.set_hide_completed(true);
        s.refresh(true);
        let mut rt = window(s, (970., 730.));
        focus(&mut rt, &task, note, 3);
        stroke(&mut rt, Key::Enter, Mods::CMD);
        assert_eq!(rt.state.rows.len(), 1);
        check(&rt, &next, false, 0);
        command(&mut rt, 'z');
        check(&rt, &task, note, 3);
        command(&mut rt, 'y');
        check(&rt, &next, false, 0);
        command(&mut rt, 'z');
        commit(&mut rt, "新");
        assert_eq!(rt.state.raw(&task, note), Some(if note { "注🌲新释" } else { "甲🌲新乙" }));
        assert_eq!(rt.state.raw(&next, false), Some("下一项"));
    }
}

#[test]
fn hidden_completion_restores_the_exact_virtual_occurrence_and_skips_hidden_siblings() {
    let (mut rt, page, first, second) = mirrors();
    let parent = rt.state.rows[2].id.clone();
    rt.update(|s, _| s.doc.set_hide_completed(true));
    focus(&mut rt, &second, true, 1);
    stroke(&mut rt, Key::Enter, Mods::CMD);
    assert!(!rt.state.row_by_id.contains_key(&first) && !rt.state.row_by_id.contains_key(&second));
    check(&rt, &parent, false, 0);
    command(&mut rt, 'z');
    assert_eq!(rt.state.root.as_ref(), Some(&page));
    check(&rt, &second, true, 1);
    command(&mut rt, 'y');
    check(&rt, &parent, false, 0);
}

#[test]
fn completing_the_only_search_hit_does_not_pin_it_on_redo() {
    let mut s = empty();
    let id = add(&mut s, None, "唯一命中");
    s.doc.set_hide_completed(true);
    s.filter = "命中".into();
    s.refresh(true);
    let mut rt = window(s, (970., 730.));
    focus(&mut rt, &id, false, 1);
    stroke(&mut rt, Key::Enter, Mods::CMD);
    assert!(rt.state.rows.is_empty() && rt.state.editing.is_none());
    command(&mut rt, 'z');
    check(&rt, &id, false, 1);
    command(&mut rt, 'y');
    assert!(rt.state.rows.is_empty() && rt.state.editing.is_none());
}

#[test]
fn leaving_a_style_with_the_keyboard_updates_the_next_undo_caret() {
    let mut s = empty();
    let id = add(&mut s, None, "**加粗**");
    s.refresh(true);
    let mut rt = window(s, (960., 620.));
    focus(&mut rt, &id, false, 4);
    command(&mut rt, 'b');
    check(&rt, &id, false, 6);
    commit(&mut rt, "续写");
    assert_eq!(rt.state.raw(&id, false), Some("**加粗**续写"));
    command(&mut rt, 'z');
    assert_eq!(rt.state.raw(&id, false), Some("**加粗**"));
    check(&rt, &id, false, 6);
}
