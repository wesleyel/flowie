use super::*;
use crate::tests::{Window, command, commit, empty, frame, window};

fn open(mut s: State) -> Window {
    s.doc.ws.commit_with_imports(None, None, None);
    s.refresh(true);
    window(s, (1080., 740.))
}

fn copy(rt: &mut Window, nodes: &[NodeId]) -> String {
    rt.update(|s, tx| {
        for id in nodes {
            s.select(&id.to_string(), false, tx);
        }
    });
    frame(rt);
    command(rt, 'c');
    let request = rt.take_copy_request().unwrap();
    assert!(rt.complete_copy(request.id().unwrap(), Ok(())));
    frame(rt);
    request.content().text().to_owned()
}

fn focus(rt: &mut Window, node: NodeId, note: bool, a: u32, b: u32) {
    rt.update(|s, tx| s.focus(&node.to_string(), note, Some((a, b)), tx));
    frame(rt);
}

fn paste(rt: &mut Window, text: &str) {
    rt.paste(text);
    frame(rt);
    assert!(rt.state.error.is_none(), "{:?}", rt.state.error);
}

fn caret(rt: &Window, node: NodeId, byte: usize) {
    assert_eq!(rt.state.editing.as_ref(), Some(&node.to_string()));
    let edit = &rt.state.fields[rt.state.field_key.as_ref().unwrap()];
    assert!(edit.focused);
    assert_eq!(edit.range(), (byte, byte));
}

#[test]
fn copied_forest_after_selected_code_keeps_notes_children_and_one_undo_step() {
    let mut s = empty();
    let tree = &mut s.doc.ws.tree;
    let code = tree.create_at(ROOT, 0, "héllo wörld");
    tree.set_kind(code, BlockKind::Code);
    tree.set_note(code, "保留");
    tree.create_at(code, 0, "原有子项");
    let source = tree.create_at(ROOT, 1, "second");
    tree.set_note(source, "说明");
    tree.set_kind(source, BlockKind::H2);
    let child = tree.create_at(source, 0, "隐藏任务");
    tree.set_kind(child, BlockKind::Todo);
    tree.set_completed(child, true);
    tree.set_collapsed(source, true);
    let end = tree.create_at(ROOT, 2, "末项🌲");
    let before = tree.to_items(&[code, source, end]);
    let mut rt = open(s);
    let text = copy(&mut rt, &[source, end]);
    focus(&mut rt, code, false, 1, 5);
    paste(&mut rt, &text.replace('\n', "\r\n"));
    let tree = &rt.state.doc.ws.tree;
    let added = tree.children(ROOT)[1];
    let last = tree.children(ROOT)[2];
    assert_eq!(tree.children(ROOT), [code, added, last, source, end]);
    assert_eq!(tree.to_items(&[code, source, end]), before);
    assert_eq!(tree.to_items(&[added, last]), before[1..]);
    assert_ne!(tree.children(added)[0], child);
    caret(&rt, last, "末项🌲".len());
    command(&mut rt, 'z');
    let tree = &rt.state.doc.ws.tree;
    assert_eq!(tree.children(ROOT), [code, source, end]);
    assert_eq!(tree.to_items(&[code, source, end]), before);
    caret(&rt, code, "héllo".len());
    command(&mut rt, 'y');
    caret(&rt, last, "末项🌲".len());
    assert_eq!(rt.state.doc.ws.tree.to_items(&[added, last]), before[1..]);
}

#[test]
fn only_a_truly_empty_code_row_can_take_the_first_copied_branch_in_place() {
    for occupied in [false, true] {
        let mut s = empty();
        let tree = &mut s.doc.ws.tree;
        let code = tree.create_at(ROOT, 0, "");
        tree.set_kind(code, BlockKind::Code);
        if occupied {
            tree.set_note(code, "保留备注");
            tree.create_at(code, 0, "已有内容");
        }
        let source = tree.create_at(ROOT, 1, "新条目");
        tree.set_kind(source, BlockKind::Todo);
        tree.set_note(source, "备注");
        tree.create_at(source, 0, "子项");
        let before = tree.to_items(&[code, source]);
        let mut rt = open(s);
        let text = copy(&mut rt, &[source]);
        focus(&mut rt, code, false, 0, 0);
        paste(&mut rt, &text);
        let tree = &rt.state.doc.ws.tree;
        let added = tree.children(ROOT)[usize::from(occupied)];
        if occupied {
            assert_eq!(tree.children(ROOT), [code, added, source]);
            assert_eq!(tree.to_items(&[code]), before[..1]);
        } else {
            assert_eq!(tree.children(ROOT), [code, source]);
        }
        assert_eq!(tree.to_items(&[added]), before[1..]);
        caret(&rt, added, "新条目".len());
        command(&mut rt, 'z');
        let tree = &rt.state.doc.ws.tree;
        assert_eq!(tree.children(ROOT), [code, source]);
        assert_eq!(tree.to_items(&[code, source]), before);
        caret(&rt, code, 0);
        command(&mut rt, 'y');
        caret(&rt, added, "新条目".len());
    }
}

#[test]
fn code_in_second_mirror_keeps_that_occurrence_on_paste_undo_and_redo() {
    let mut s = empty();
    let tree = &mut s.doc.ws.tree;
    let folder = tree.create_at(ROOT, 0, "来源");
    let code = tree.create_at(folder, 0, "fn x() {}");
    tree.set_kind(code, BlockKind::Code);
    let first = tree.create_mirror(folder, ROOT, 1).unwrap();
    let second = tree.create_mirror(folder, ROOT, 2).unwrap();
    tree.set_collapsed(first, false);
    tree.set_collapsed(second, false);
    let source = tree.create_at(ROOT, 3, "片段");
    tree.create_at(source, 0, "子树");
    let mut rt = open(s);
    let text = copy(&mut rt, &[source]);
    let target = virtual_id(second, code);
    focus(&mut rt, target, false, 2, 2);
    paste(&mut rt, &text);
    let tree = &rt.state.doc.ws.tree;
    let added = tree.children(folder)[1];
    assert_eq!(tree.to_items(&[added]), tree.to_items(&[source]));
    assert_eq!(tree.children(ROOT), [folder, first, second, source]);
    let occurrence = virtual_id(second, added);
    caret(&rt, occurrence, "片段".len());
    focus(&mut rt, virtual_id(first, added), false, 0, 0);
    command(&mut rt, 'z');
    assert_eq!(rt.state.doc.ws.tree.children(folder), [code]);
    caret(&rt, target, 2);
    focus(&mut rt, code, false, 0, 0);
    command(&mut rt, 'y');
    caret(&rt, occurrence, "片段".len());
}

#[test]
fn external_code_replaces_only_the_selection_and_keeps_the_caret_across_history() {
    let mut s = empty();
    let tree = &mut s.doc.ws.tree;
    let code = tree.create_at(ROOT, 0, "é = x;");
    tree.set_kind(code, BlockKind::Code);
    tree.set_note(code, "说明");
    let child = tree.create_at(code, 0, "保留");
    let mut rt = open(s);
    focus(&mut rt, code, false, 4, 5);
    paste(&mut rt, "{\r\n\t# comment  \r\n\r    - α\n}\r\n");
    let expected = "é = {\n\t# comment  \n\n    - α\n};";
    let tree = &rt.state.doc.ws.tree;
    assert_eq!(tree.node(code).text, expected);
    assert_eq!(tree.node(code).note, "说明");
    assert_eq!(tree.children(code), [child]);
    assert_eq!(tree.children(ROOT), [code]);
    caret(&rt, code, expected.len() - 1);
    commit(&mut rt, "!");
    command(&mut rt, 'z');
    assert_eq!(rt.state.doc.ws.tree.node(code).text, expected);
    caret(&rt, code, expected.len() - 1);
    command(&mut rt, 'z');
    assert_eq!(rt.state.doc.ws.tree.node(code).text, "é = x;");
    caret(&rt, code, "é = x".len());
    command(&mut rt, 'y');
    caret(&rt, code, expected.len() - 1);
}

#[test]
fn an_empty_mirror_is_not_a_replaceable_code_row() {
    let mut s = empty();
    let tree = &mut s.doc.ws.tree;
    let code = tree.create_at(ROOT, 0, "");
    tree.set_kind(code, BlockKind::Code);
    let alias = tree.create_mirror(code, ROOT, 1).unwrap();
    let source = tree.create_at(ROOT, 2, "来源");
    tree.create_at(source, 0, "附属项");
    let mut rt = open(s);
    let text = copy(&mut rt, &[source]);
    focus(&mut rt, alias, false, 0, 0);
    paste(&mut rt, &text);
    let tree = &rt.state.doc.ws.tree;
    let added = tree.children(ROOT)[2];
    assert_eq!(tree.children(ROOT), [code, alias, added, source]);
    assert_eq!(tree.node(alias).mirror, code);
    assert_eq!(tree.kind(alias), BlockKind::Code);
    assert!(tree.node(code).text.is_empty());
    assert_eq!(tree.to_items(&[added]), tree.to_items(&[source]));
    caret(&rt, added, "来源".len());
    command(&mut rt, 'z');
    assert_eq!(rt.state.doc.ws.tree.children(ROOT), [code, alias, source]);
    caret(&rt, alias, 0);
}

#[test]
fn changed_clipboard_invalidates_structure_and_external_markdown_stays_code() {
    let mut s = empty();
    let tree = &mut s.doc.ws.tree;
    let code = tree.create_at(ROOT, 0, "");
    tree.set_kind(code, BlockKind::Code);
    let source = tree.create_at(ROOT, 1, "片段");
    tree.create_at(source, 0, "子项");
    let mut rt = open(s);
    let md = copy(&mut rt, &[source]);
    focus(&mut rt, code, false, 0, 0);
    paste(&mut rt, "- A\r\n- B\r\n");
    assert_eq!(rt.state.doc.ws.tree.node(code).text, "- A\n- B");
    command(&mut rt, 'z');
    paste(&mut rt, &md);
    let tree = &rt.state.doc.ws.tree;
    assert_eq!(tree.children(ROOT), [code, source]);
    assert!(tree.children(code).is_empty());
    assert_eq!(tree.kind(code), BlockKind::Code);
    assert_eq!(tree.node(code).text, md.strip_suffix('\n').unwrap_or(&md));
    command(&mut rt, 'z');
    paste(&mut rt, "\r\n\r\n");
    assert_eq!(rt.state.doc.ws.tree.node(code).text, "\n\n");
}

#[test]
fn notes_and_page_titles_remain_text_even_with_a_matching_branch_copy() {
    let mut s = empty();
    let tree = &mut s.doc.ws.tree;
    let page = tree.create_at(ROOT, 0, "页面");
    tree.set_note(page, "原文");
    let source = tree.create_at(ROOT, 1, "正文");
    tree.create_at(source, 0, "附属");
    let mut rt = open(s);
    let md = copy(&mut rt, &[source]);
    focus(&mut rt, page, true, 0, 2);
    paste(&mut rt, &md);
    assert_eq!(rt.state.doc.ws.tree.node(page).note, md);
    assert_eq!(rt.state.doc.ws.tree.children(ROOT), [page, source]);
    command(&mut rt, 'z');
    assert_eq!(rt.state.doc.ws.tree.node(page).note, "原文");
    rt.update(|s, tx| s.go(Some(page.to_string()), tx));
    frame(&mut rt);
    focus(&mut rt, page, false, 0, 2);
    paste(&mut rt, &md);
    assert_eq!(rt.state.doc.ws.tree.node(page).text, md);
    assert!(rt.state.doc.ws.tree.children(page).is_empty());
    assert_eq!(rt.state.doc.ws.tree.children(ROOT), [page, source]);
    command(&mut rt, 'z');
    focus(&mut rt, page, true, 0, 2);
    paste(&mut rt, "- A\r\n- B\r\n\r\n");
    assert_eq!(rt.state.doc.ws.tree.node(page).note, "- A\n- B\n");
    assert!(rt.state.doc.ws.tree.children(page).is_empty());
}

#[test]
fn quote_and_paragraph_keep_prose_and_inherit_a_single_plain_branch() {
    for kind in [BlockKind::Paragraph, BlockKind::Quote] {
        let mut s = empty();
        let row = s.doc.ws.tree.create_at(ROOT, 0, "");
        s.doc.ws.tree.set_kind(row, kind);
        let mut rt = open(s);
        focus(&mut rt, row, false, 0, 0);
        paste(&mut rt, "序言\r\n  原文  \r\n");
        let tree = &rt.state.doc.ws.tree;
        assert_eq!(tree.children(ROOT), [row]);
        assert_eq!(tree.node(row).text, "序言\n  原文  ");
        assert_eq!(tree.kind(row), kind);
        command(&mut rt, 'z');
        paste(&mut rt, "- 来源\n  - 后续");
        let tree = &rt.state.doc.ws.tree;
        assert_eq!(tree.children(ROOT), [row]);
        assert_eq!(tree.node(row).text, "来源");
        assert_eq!(tree.kind(row), kind);
        assert_eq!(tree.node(tree.children(row)[0]).text, "后续");
        command(&mut rt, 'z');
        paste(&mut rt, "- 第一\n- 第二");
        let tree = &rt.state.doc.ws.tree;
        assert_eq!(tree.children(ROOT).len(), 2);
        assert_eq!(tree.kind(row), BlockKind::Bullet);
        assert_eq!(tree.node(row).text, "第一");
        assert_eq!(tree.node(tree.children(ROOT)[1]).text, "第二");
    }
}

#[test]
fn external_display_math_and_unfinished_formula_remain_a_single_text_edit() {
    let mut s = empty();
    let row = s.doc.ws.tree.create_at(ROOT, 0, "$x");
    let mut rt = open(s);
    focus(&mut rt, row, false, 2, 2);
    paste(&mut rt, "- a\n- b\n");
    assert_eq!(rt.state.doc.ws.tree.node(row).text, "$x- a\n- b");
    command(&mut rt, 'z');
    focus(&mut rt, row, false, 0, 2);
    paste(&mut rt, "\r$$\r  x + y\r- z\r$$\r");
    assert_eq!(rt.state.doc.ws.tree.node(row).text, "$$\n  x + y\n- z\n$$");
    assert_eq!(rt.state.doc.ws.tree.children(ROOT), [row]);
    assert!(rt.state.math.is_none());
    command(&mut rt, 'z');
    assert_eq!(rt.state.doc.ws.tree.node(row).text, "$x");
}
