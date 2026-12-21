use super::*;
use flowie_doc::api::Outline;
use rune::{Env, Ime, Key, KeyEvent, Mods, Runtime, runtime::api::RuntimeConfig};

fn frame(rt: &mut Runtime<State>) {
    rt.frame(1. / 60.);
    rt.frame(1. / 60.);
}

fn window(doc: Outline, id: &str) -> Runtime<State> {
    let state = State::new(Default::default(), doc, false);
    let mut rt = Runtime::new(state, crate::view, (1040., 720.), Env::new(true, 1.));
    rt.configure(RuntimeConfig { on_key_capture: Some(State::keys), ..Default::default() });
    rt.window_focus(true);
    frame(&mut rt);
    let (x, y) = rt.find(&crate::edit::field(id, false)).unwrap();
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    frame(&mut rt);
    rt.pointer_up(x, y);
    frame(&mut rt);
    assert_eq!(rt.state.editing.as_deref(), Some(id));
    rt
}

fn command(rt: &mut Runtime<State>, ch: char) {
    rt.key(KeyEvent { key: Key::Command(ch), mods: Mods { cmd: true, ..Mods::default() } });
    frame(rt);
}

#[test]
fn plain_paste_is_separate_from_chinese_typing_on_both_sides() {
    let mut doc = Outline::in_memory();
    let id = doc.create(None, 0, "").unwrap().focus.unwrap().id;
    let mut rt = window(doc, &id);
    rt.ime(Ime::Commit("连续".into()));
    rt.ime(Ime::Commit("输入".into()));
    frame(&mut rt);
    rt.paste("😀");
    frame(&mut rt);
    rt.ime(Ime::Commit("收尾".into()));
    frame(&mut rt);
    assert_eq!(rt.state.rows[0].text, "连续输入😀收尾");
    for (action, expected) in
        [('z', "连续输入😀"), ('z', "连续输入"), ('z', ""), ('y', "连续输入"), ('y', "连续输入😀"), ('y', "连续输入😀收尾")]
    {
        command(&mut rt, action);
        assert_eq!(rt.state.rows[0].text, expected);
        assert_eq!(rt.state.editing.as_ref(), Some(&id));
    }
}

#[test]
fn replacing_deleting_and_formatting_selected_text_leave_the_draft_recoverable() {
    let mut doc = Outline::in_memory();
    let id = doc.create(None, 0, "").unwrap().focus.unwrap().id;
    let mut rt = window(doc, &id);
    rt.ime(Ime::Commit("草稿".into()));
    frame(&mut rt);
    command(&mut rt, 'a');
    rt.paste("替换");
    frame(&mut rt);
    assert_eq!(rt.state.rows[0].text, "替换");
    command(&mut rt, 'z');
    assert_eq!(rt.state.rows[0].text, "草稿");

    rt.ime(Ime::Commit("一".into()));
    frame(&mut rt);
    command(&mut rt, 'a');
    rt.key(KeyEvent { key: Key::Backspace, mods: Mods::default() });
    frame(&mut rt);
    assert!(rt.state.rows[0].text.is_empty());
    command(&mut rt, 'z');
    assert_eq!(rt.state.rows[0].text, "草稿一");

    command(&mut rt, 'a');
    command(&mut rt, 'b');
    assert_eq!(rt.state.rows[0].text, "**草稿一**");
    rt.ime(Ime::Commit("新内容".into()));
    frame(&mut rt);
    assert_eq!(rt.state.rows[0].text, "**新内容**");
    command(&mut rt, 'z');
    assert_eq!(rt.state.rows[0].text, "**草稿一**");
    command(&mut rt, 'z');
    assert_eq!(rt.state.rows[0].text, "草稿一");
}

#[test]
fn a_space_converts_only_a_complete_marker_and_undo_restores_the_prefix() {
    let mut doc = Outline::in_memory();
    let id = doc.create(None, 0, "").unwrap().focus.unwrap().id;
    let mut rt = window(doc, &id);
    for ch in ["#", "#", " "] {
        rt.key(KeyEvent { key: Key::Text(ch.into()), mods: Mods::default() });
        frame(&mut rt);
    }
    assert_eq!(rt.state.rows[0].kind, "h2");
    assert!(rt.state.rows[0].text.is_empty());
    let key = crate::edit::field(&id, false);
    assert_eq!(rt.state.fields[&key].range(), (0, 0));
    command(&mut rt, 'z');
    assert_eq!(rt.state.rows[0].kind, "bullet");
    assert_eq!(rt.state.rows[0].text, "##");
    assert_eq!(rt.state.fields[&key].range(), (2, 2));
    command(&mut rt, 'y');
    rt.ime(Ime::Commit("新标题".into()));
    frame(&mut rt);
    assert_eq!(rt.state.rows[0].text, "新标题");
    assert_eq!(rt.state.rows[0].kind, "h2");
}

#[test]
fn paste_reuses_the_row_preserves_neighbors_and_undo_restores_everything() {
    let mut doc = Outline::in_memory();
    let page = doc.create(None, 0, "Page").unwrap().focus.unwrap().id;
    let id = doc.create(Some(&page), 0, "").unwrap().focus.unwrap().id;
    doc.set_note(&id, "existing note").unwrap();
    doc.create(Some(&id), 0, "Existing child").unwrap();
    doc.create(Some(&page), 1, "Next sibling").unwrap();
    let mut rt = window(doc, &id);
    let before = rt.state.rows.clone();
    rt.paste("- [ ] 规划\r\n  - [x] 已验证\r\n    - 留档\r\n- 第二项\r\n  1. 收尾😀\r\n");
    frame(&mut rt);
    let rows = &rt.state.rows;
    assert_eq!(
        rows.iter().map(|r| (r.text.as_str(), r.depth)).collect::<Vec<_>>(),
        [("Page", 0), ("规划", 1), ("已验证", 2), ("留档", 3), ("Existing child", 2), ("第二项", 1), ("收尾😀", 2), ("Next sibling", 1)]
    );
    assert_eq!(rows[1].id, id);
    assert_eq!(rows[1].note, "existing note");
    assert!(rows[1].kind == "todo" && !rows[1].completed);
    assert!(rows[2].kind == "todo" && rows[2].completed);
    assert_eq!(rows[6].kind, "numbered");
    assert_eq!(rt.state.editing.as_ref(), Some(&rows[6].id));
    assert_eq!(rt.state.fields[rt.state.field_key.as_ref().unwrap()].focus, "收尾😀".len());
    command(&mut rt, 'z');
    assert_eq!(rt.state.rows, before);
    assert_eq!(rt.state.editing.as_ref(), Some(&id));
    command(&mut rt, 'y');
    assert_eq!(rt.state.rows[6].text, "收尾😀");
}

#[test]
fn prose_and_soft_returns_keep_a_single_row() {
    let mut doc = Outline::in_memory();
    let id = doc.create(None, 0, "").unwrap().focus.unwrap().id;
    let mut rt = window(doc, &id);
    rt.paste("- one\nplain continuation");
    frame(&mut rt);
    rt.key(KeyEvent { key: Key::Enter, mods: Mods { shift: true, ..Mods::default() } });
    frame(&mut rt);
    rt.ime(Ime::Commit("- two".into()));
    frame(&mut rt);
    assert_eq!(rt.state.rows.len(), 1);
    assert_eq!(rt.state.rows[0].text, "- one\nplain continuation\n- two");
}

#[test]
fn shorthand_is_explicit_and_untrusted_directives_stay_literal() {
    for (prefix, kind) in [
        ("#", BlockKind::H1),
        ("###", BlockKind::H3),
        ("[]", BlockKind::Todo),
        ("- [ ]", BlockKind::Todo),
        ("1.", BlockKind::Numbered),
        (">", BlockKind::Quote),
    ] {
        let items = markdown::recognize(prefix, &format!("{prefix} ")).unwrap();
        assert_eq!(items[0].kind, kind);
        assert!(items[0].text.is_empty());
    }
    for literal in [
        "#标签 ",
        "- ",
        "42. ",
        "## 标题",
        "普通\n段落",
        "- only\n",
        "- a\nnot an item\n- b",
        "- a\n- b [delete]",
        "- a\n- ![image](notes.png)",
        "1.23\n3.14",
    ] {
        assert!(markdown::recognize("", literal).is_none(), "{literal:?}");
    }
    assert!(markdown::recognize("replace", "- one\n- two").is_none());
    assert!(markdown::recognize("- one", "- one\n- two").is_none());
}

#[test]
fn code_note_title_and_active_composition_are_never_restructured() {
    let mut doc = Outline::in_memory();
    let id = doc.create(None, 0, "").unwrap().focus.unwrap().id;
    doc.set_kind(&id, "code").unwrap();
    let mut s = State::new(Default::default(), doc, false);
    let mut tx = Tx::default();
    s.activate(&id, false);
    s.bind_field(&id, false).unwrap().paste("- a\n- b");
    assert!(!s.compose_input(&id, false, &mut tx));
    s.set_kind(&id, "bullet", &mut tx);
    s.activate(&id, true);
    s.bind_field(&id, true).unwrap().paste("## ");
    assert!(!s.compose_input(&id, true, &mut tx));
    s.activate(&id, false);
    let edit = s.bind_field(&id, false).unwrap();
    edit.paste("## ");
    edit.ime(&Ime::Preedit("shu".into(), None, vec![]));
    assert!(!s.compose_input(&id, false, &mut tx));
    s.go(Some(id.clone()), &mut tx);
    s.activate(&id, false);
    s.bind_field(&id, false).unwrap().paste("## ");
    assert!(!s.compose_input(&id, false, &mut tx));
    assert!(s.page_text(false).is_empty());
}
