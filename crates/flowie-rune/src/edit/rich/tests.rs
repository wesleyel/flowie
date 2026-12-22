use super::*;
use crate::tests::{Window, command, commit, empty, frame, key, window};
use rune::{Ime, Key};

fn line(text: &str, kind: &str, selected: (u32, u32)) -> Window {
    let mut s = empty();
    let id = s.doc.create(None, 0, text).unwrap().focus.unwrap().id;
    s.doc.set_kind(&id, kind).unwrap();
    s.refresh(true);
    let mut rt = window(s, (1000., 730.));
    rt.update(|s, tx| s.focus(&id, false, Some(selected), tx));
    frame(&mut rt);
    rt
}

#[test]
fn return_balances_both_halves_and_keeps_children_notes_and_the_tail_caret() {
    let mut s = empty();
    s.doc.import_text("- [ ] **甲🌲乙**\n  - 子项", None).unwrap();
    s.refresh(true);
    let id = s.rows[0].id.clone();
    let child = s.rows[1].id.clone();
    s.doc.set_note(&id, "附注").unwrap();
    s.refresh(true);
    let mut rt = window(s, (1000., 730.));
    rt.update(|s, tx| s.focus(&id, false, Some((5, 5)), tx));
    frame(&mut rt);
    key(&mut rt, Key::Enter);
    assert_eq!(rt.state.rows[0].text, "**甲🌲**");
    assert_eq!(rt.state.rows[0].note, "附注");
    assert_eq!(rt.state.rows[1].id, child);
    assert_eq!(rt.state.rows[2].text, "**乙**");
    assert_eq!(rt.state.rows[2].kind, "todo");
    assert_eq!(rt.state.current_focus().unwrap().start, 2);
    command(&mut rt, 'z');
    assert_eq!(rt.state.rows.len(), 2);
    assert_eq!(rt.state.rows[0].text, "**甲🌲乙**");
    assert_eq!(rt.state.current_focus().unwrap().start, 5);
    command(&mut rt, 'y');
    commit(&mut rt, "新");
    assert_eq!(rt.state.rows[2].text, "**新乙**");
}

#[test]
fn visual_edges_follow_the_existing_title_and_child_rules() {
    let mut s = empty();
    s.doc.import_text("- **标题**\n  - [ ] 任务", None).unwrap();
    s.refresh(true);
    let id = s.rows[0].id.clone();
    let child = s.rows[1].id.clone();
    let mut tx = Tx::default();
    s.focus(&id, false, Some((2, 2)), &mut tx);
    s.enter(&id, &mut tx);
    assert!(s.rows[0].text.is_empty());
    assert_eq!(s.rows[1].text, "**标题**");
    assert_eq!(s.editing.as_ref(), Some(&id));
    s.undo(&mut tx);
    s.focus(&id, false, Some((4, 4)), &mut tx);
    s.enter(&id, &mut tx);
    assert_eq!(s.rows[0].text, "**标题**");
    assert!(s.rows[1].text.is_empty());
    assert_eq!((s.rows[1].depth, s.rows[1].kind.as_str()), (1, "todo"));
    assert_eq!(s.rows[2].id, child);
    s.undo(&mut tx);
    s.go(Some(id.clone()), &mut tx);
    s.focus(&id, false, Some((3, 3)), &mut tx);
    s.enter(&id, &mut tx);
    assert_eq!(s.rows.len(), 1);
    assert_eq!(s.editing.as_ref(), Some(&child));
    assert_eq!(s.raw(&id, false), Some("**标题**"));
}

#[test]
fn paragraph_return_uses_a_soft_break_then_splits_the_style_and_code_stays_literal() {
    let mut rt = line("**甲乙**", "paragraph", (3, 3));
    key(&mut rt, Key::Enter);
    assert_eq!(rt.state.rows[0].text, "**甲\n乙**");
    key(&mut rt, Key::Enter);
    assert_eq!(rt.state.rows[0].text, "**甲**");
    assert_eq!(rt.state.rows[1].text, "**乙**");
    assert_eq!(rt.state.rows[1].kind, "paragraph");
    command(&mut rt, 'z');
    assert_eq!(rt.state.rows[0].text, "**甲\n乙**");
    let mut rt = line("**甲乙**", "code", (3, 3));
    key(&mut rt, Key::Enter);
    assert_eq!(rt.state.rows[0].text, "**甲");
    assert_eq!(rt.state.rows[1].text, "乙**");
}

#[test]
fn selected_styled_content_is_removed_without_leaving_empty_markers() {
    let mut rt = line("甲**🌲**乙", "bullet", (3, 5));
    key(&mut rt, Key::Enter);
    assert_eq!(rt.state.rows[0].text, "甲");
    assert_eq!(rt.state.rows[1].text, "乙");
    command(&mut rt, 'z');
    assert_eq!(rt.state.rows[0].text, "甲**🌲**乙");
}

#[test]
fn deleting_the_last_styled_glyph_balances_both_directions_and_replays_the_caret() {
    for (key_event, at) in [(Key::Backspace, 5), (Key::Delete, 3)] {
        let mut rt = line("甲**🌲**乙", "bullet", (at, at));
        key(&mut rt, key_event);
        assert_eq!(rt.state.rows[0].text, "甲乙");
        assert_eq!(rt.state.current_focus().unwrap().start, 1);
        command(&mut rt, 'z');
        assert_eq!(rt.state.rows[0].text, "甲**🌲**乙");
        assert_eq!(rt.state.current_focus().unwrap().start, at);
        command(&mut rt, 'y');
        assert_eq!(rt.state.current_focus().unwrap().start, 1);
        commit(&mut rt, "新");
        assert_eq!(rt.state.rows[0].text, "甲新乙");
    }
}

#[test]
fn cut_balances_a_note_but_a_code_body_stays_literal() {
    let mut rt = line("甲**🌲**乙", "code", (5, 5));
    key(&mut rt, Key::Backspace);
    assert_eq!(rt.state.rows[0].text, "甲****乙");
    let id = rt.state.rows[0].id.clone();
    rt.update(|s, tx| {
        s.doc.set_note(&id, "甲**🌲**乙").unwrap();
        s.refresh(true);
        s.focus(&id, true, Some((3, 5)), tx);
    });
    frame(&mut rt);
    command(&mut rt, 'x');
    let request = rt.take_copy_request().unwrap();
    assert_eq!(request.content().text(), "**🌲**");
    if let Some(id) = request.id() {
        assert!(rt.complete_copy(id, Ok(())));
        frame(&mut rt);
    }
    assert_eq!(rt.state.raw(&id, true), Some("甲乙"));
    assert_eq!(rt.state.current_focus().unwrap().start, 1);
    command(&mut rt, 'z');
    assert_eq!(rt.state.raw(&id, true), Some("甲**🌲**乙"));
    assert!(rt.state.note_mode);
}

#[test]
fn ime_replacement_across_a_style_edge_closes_it_only_on_commit() {
    let mut rt = line("甲**乙丙**丁", "bullet", (4, 8));
    rt.ime(Ime::Preedit("xin".into(), None, vec![]));
    frame(&mut rt);
    assert_eq!(rt.state.rows[0].text, "甲**乙丙**丁");
    commit(&mut rt, "新🌲");
    assert_eq!(rt.state.rows[0].text, "甲**乙**新🌲");
    assert_eq!(rt.state.current_focus().unwrap().start, 9);
    command(&mut rt, 'z');
    assert_eq!(rt.state.rows[0].text, "甲**乙丙**丁");
}

#[test]
fn a_style_boundary_moves_the_caret_without_an_edit_and_a_partial_marker_toggles() {
    let mut rt = line("**甲🌲**", "bullet", (5, 5));
    let revision = rt.state.doc.ws.tree.revision();
    command(&mut rt, 'b');
    assert_eq!(rt.state.current_focus().unwrap().start, 7);
    command(&mut rt, 'b');
    assert_eq!(rt.state.current_focus().unwrap().start, 5);
    assert_eq!(rt.state.doc.ws.tree.revision(), revision);
    let id = rt.state.rows[0].id.clone();
    rt.update(|s, tx| s.focus(&id, false, Some((5, 0)), tx));
    frame(&mut rt);
    command(&mut rt, 'b');
    assert_eq!(rt.state.rows[0].text, "甲🌲");
    let edit = &rt.state.fields[rt.state.field_key.as_ref().unwrap()];
    assert_eq!((edit.anchor, edit.focus), ("甲🌲".len(), 0));
    command(&mut rt, 'z');
    assert_eq!(rt.state.rows[0].text, "**甲🌲**");
}

#[test]
fn formatting_an_atomic_span_is_a_noop_and_a_styled_link_preselects_the_url() {
    let mut rt = line("`甲乙`", "bullet", (1, 2));
    let revision = rt.state.doc.ws.tree.revision();
    for fmt in [TextFormat::Bold, TextFormat::Link] {
        rt.update(|s, tx| s.format(fmt, tx));
        assert_eq!(rt.state.rows[0].text, "`甲乙`");
        assert_eq!(rt.state.doc.ws.tree.revision(), revision);
    }
    let mut rt = line("**文字**", "bullet", (0, 6));
    rt.update(|s, tx| s.format(TextFormat::Link, tx));
    frame(&mut rt);
    assert_eq!(rt.state.rows[0].text, "[文字](https://)");
    commit(&mut rt, "https://example.com");
    assert_eq!(rt.state.rows[0].text, "[文字](https://example.com)");
}
