use super::*;
use crate::tests::{Window, click, command, commit, empty, frame, key, stroke, window};
use rune::{ClipboardContent, CopyError, Ime};

fn outline(source: &str, index: usize) -> Window {
    let mut s = empty();
    s.doc.import_text(source, None).unwrap();
    s.refresh(true);
    let input = field(&s.rows[index].id, false);
    let mut rt = window(s, (1120., 745.));
    click(&mut rt, &input);
    key(&mut rt, Key::End);
    rt
}

fn selected(rt: &Window) -> Vec<&str> {
    rt.state.rows.iter().filter(|r| rt.state.selected.contains(&r.id)).map(|r| r.text.as_str()).collect()
}

#[test]
fn mirror_page_keeps_its_selection_across_indent_and_undo_without_escaping_the_page() {
    let mut s = empty();
    s.doc.import_text("- 来源\n  - 父项\n  - 子项甲\n  - 子项乙\n- 其他", None).unwrap();
    s.refresh(true);
    let source = s.rows[0].id.clone();
    let mirror = s.doc.mirror_to(std::slice::from_ref(&source), None).unwrap().focus.unwrap().id;
    s.go(Some(mirror), &mut Tx::default());
    let anchor = s.rows[1].id.clone();
    let mut rt = window(s, (960., 690.));
    click(&mut rt, &field(&anchor, false));
    stroke(&mut rt, Key::Down, Mods::SHIFT);
    assert_eq!(selected(&rt), ["子项甲", "子项乙"]);
    stroke(&mut rt, Key::Tab, Mods::SHIFT);
    assert_eq!(selected(&rt), ["子项甲", "子项乙"]);
    assert_eq!(rt.state.rows[1].depth, 0);
    key(&mut rt, Key::Tab);
    assert_eq!(selected(&rt), ["子项甲", "子项乙"]);
    assert_eq!(rt.state.rows[1].depth, 1);
    assert_eq!(rt.state.selection_anchor.as_ref(), Some(&rt.state.rows[1].id));
    assert_ne!(rt.state.rows[1].id, anchor);
    command(&mut rt, 'z');
    assert_eq!(selected(&rt), ["子项甲", "子项乙"]);
    assert_eq!(rt.state.selection_anchor.as_ref(), Some(&anchor));
    assert_eq!(rt.state.selection_head.as_ref(), Some(&rt.state.rows[2].id));
    assert_eq!(rt.state.doc.ws.tree.children(source.parse().unwrap()).len(), 3);
}

#[test]
fn selecting_the_same_child_through_a_mirror_moves_the_record_only_once() {
    let mut s = empty();
    s.doc.import_text("- 来源\n  - 甲\n  - 乙\n  - 丙", None).unwrap();
    s.refresh(true);
    let source = s.rows[0].id.clone();
    let id = s.rows[1].id.clone();
    let mirror = s.doc.mirror_to(&[source], None).unwrap().focus.unwrap().id;
    s.doc.set_collapsed(&mirror, false).unwrap();
    s.refresh(true);
    let alias = s.rows[5].id.clone();
    let mut tx = Tx::default();
    s.select(&id, false, &mut tx);
    s.select(&alias, false, &mut tx);
    s.selected_action("down", &mut tx);
    assert_eq!(s.rows[2].id, id);
    assert_eq!(s.rows[6].id, alias);
    assert_eq!(s.selected.len(), 2);
    s.undo(&mut tx);
    assert_eq!(s.rows[1].id, id);
    assert_eq!(s.rows[5].id, alias);
}

#[test]
fn delete_at_the_end_of_a_row_preserves_unicode_notes_and_undo_and_never_skips_hidden_content() {
    let mut rt = outline("- 甲🌲\n- 乙\n- 丙", 0);
    let first = rt.state.rows[0].id.clone();
    let second = rt.state.rows[1].id.clone();
    rt.state.doc.set_note(&second, "备注").unwrap();
    rt.state.refresh(true);
    key(&mut rt, Key::Delete);
    assert_eq!(rt.state.raw(&first, false), Some("甲🌲乙"));
    assert_eq!(rt.state.raw(&first, true), Some("备注"));
    assert_eq!(rt.state.fields[&field(&first, false)].focus, "甲🌲".len());
    command(&mut rt, 'z');
    assert_eq!(rt.state.raw(&second, true), Some("备注"));
    rt.update(|s, tx| {
        s.apply_filter("-乙".into(), tx);
        s.focus(&first, false, None, tx);
    });
    frame(&mut rt);
    key(&mut rt, Key::Delete);
    assert_eq!(rt.state.raw(&first, false), Some("甲🌲"));
    assert_eq!(rt.state.doc.bullet(&second).unwrap().text, "乙");
}

fn write(rt: &mut Window, key: char, result: Result<(), CopyError>) -> String {
    command(rt, key);
    let data = rt.take_copy_request().unwrap();
    assert!(rt.complete_copy(data.id().unwrap(), result));
    frame(rt);
    data.content().text().to_owned()
}

fn paste_rows(rt: &mut Window, text: &str) {
    command(rt, 'v');
    let requests = rt.take_clipboard_read_requests();
    assert_eq!(requests.len(), 1);
    assert!(rt.complete_clipboard_read(requests[0].id, ClipboardContent::new(text)));
    frame(rt);
}

#[test]
fn cut_only_trashes_the_requested_selection_after_a_successful_write() {
    let mut rt = outline("- 甲\n- 乙\n- 丙🌲\n- 丁", 1);
    stroke(&mut rt, Key::Down, Mods::SHIFT);
    let before = rt.state.rows.clone();
    write(&mut rt, 'x', Err(CopyError::Failed("denied".into())));
    assert_eq!(rt.state.rows, before);
    command(&mut rt, 'x');
    let pending = rt.take_copy_request().unwrap();
    key(&mut rt, Key::Down);
    assert_eq!(selected(&rt), ["丁"]);
    assert!(rt.complete_copy(pending.id().unwrap(), Ok(())));
    frame(&mut rt);
    assert_eq!(rt.state.rows, before);
    let data = write(&mut rt, 'x', Ok(()));
    assert!(data.contains("丁") && !data.contains("乙"));
    assert_eq!(rt.state.rows, before[..3]);
    command(&mut rt, 'z');
    assert_eq!(rt.state.rows, before);
}

#[test]
fn markdown_round_trip_preserves_hidden_descendants_notes_and_generates_fresh_ids() {
    let mut s = empty();
    s.doc.import_text("- **要点**\n  - [x] 细节🌲\n- 尾", None).unwrap();
    s.refresh(true);
    let first = s.rows[0].id.clone();
    s.doc.set_note(&first, "备注").unwrap();
    s.doc.set_collapsed(&first, true).unwrap();
    s.refresh(true);
    let mut rt = window(s, (1050., 640.));
    command(&mut rt, 'a');
    key(&mut rt, Key::Home);
    stroke(&mut rt, Key::Command('c'), Mods::CMD | Mods::SHIFT);
    assert_eq!(rt.take_copy_request().unwrap().content().text(), "要点\n备注\n\t细节🌲\n");
    let markdown = write(&mut rt, 'c', Ok(()));
    assert!(markdown.contains("细节🌲") && markdown.contains("**要点**"));
    key(&mut rt, Key::Down);
    for count in [3, 4] {
        paste_rows(&mut rt, &markdown.replace('\n', "\r\n"));
        assert_eq!(rt.state.rows.len(), count);
        let last = rt.state.rows.last().unwrap();
        assert!(last.collapsed && last.has_children);
        assert_eq!(last.note, "备注");
        assert_eq!(rt.state.selection_head.as_ref(), Some(&last.id));
        assert_eq!(rt.state.row_by_id.len(), count);
    }
    command(&mut rt, 'z');
    assert_eq!(rt.state.rows.len(), 3);
    command(&mut rt, 'z');
    assert_eq!(rt.state.rows.len(), 2);
}

#[test]
fn late_paste_and_composing_shortcuts_cannot_redirect_an_edit() {
    let mut rt = outline("- 甲\n- 乙\n- 丙", 0);
    stroke(&mut rt, Key::Down, Mods::SHIFT);
    command(&mut rt, 'v');
    let pending = rt.take_clipboard_read_requests();
    assert_eq!(pending.len(), 1);
    key(&mut rt, Key::Down);
    assert!(rt.complete_clipboard_read(pending[0].id, ClipboardContent::new("- 外来\n- 数据")));
    frame(&mut rt);
    assert_eq!(rt.state.rows.len(), 3);
    key(&mut rt, Key::Enter);
    let field = rt.state.field_key.clone().unwrap();
    assert_eq!(rt.state.fields[&field].range(), ("丙".len(), "丙".len()));
    rt.ime(Ime::Preedit("nihao".into(), None, vec![]));
    frame(&mut rt);
    stroke(&mut rt, Key::Enter, Mods::ALT);
    stroke(&mut rt, Key::Up, Mods::CMD | Mods::SHIFT);
    assert!(!rt.state.note_mode && rt.state.selected.is_empty());
    assert!(rt.state.fields[&field].is_composing());
    assert_eq!(rt.state.fields[&field].range(), ("丙".len(), "丙".len()));
    commit(&mut rt, "你好🌲");
    assert_eq!(rt.state.rows[2].text, "丙你好🌲");
    assert_eq!(rt.state.rows.len(), 3);
}

#[test]
fn pasting_and_duplicating_in_a_mirror_keeps_focus_and_selection_at_that_occurrence() {
    let mut s = empty();
    s.doc.import_text("- 收集\n  - 起点", None).unwrap();
    s.refresh(true);
    let source = s.rows[0].id.clone();
    s.doc.mirror_to(&[source], None).unwrap();
    s.refresh(true);
    let mirror = s.rows.iter().find(|r| r.is_mirror).unwrap().id.clone();
    s.doc.set_collapsed(&mirror, false).unwrap();
    s.refresh(true);
    let start = s.rows.last().unwrap().id.clone();
    let mut rt = window(s, (1120., 805.));
    click(&mut rt, &field(&start, false));
    key(&mut rt, Key::End);
    rt.paste("- 列表\n  - 子项\n- 收尾🌲");
    frame(&mut rt);
    let last = rt.state.rows.last().unwrap();
    assert_eq!(last.text, "收尾🌲");
    assert_eq!(rt.state.editing.as_ref(), Some(&last.id));
    assert!(last.id.parse::<NodeId>().unwrap().is_virtual());
    commit(&mut rt, "续");
    assert_eq!(rt.state.rows.iter().filter(|r| r.text == "收尾🌲续").count(), 2);
    stroke(&mut rt, Key::Down, Mods::SHIFT);
    let old = rt.state.selection_head.clone();
    command(&mut rt, 'd');
    assert_eq!(selected(&rt), ["收尾🌲续"]);
    assert_ne!(rt.state.selection_head, old);
    assert_eq!(rt.state.selection_head.as_ref(), Some(&rt.state.rows.last().unwrap().id));
    paste_rows(&mut rt, "再贴一行");
    let last = rt.state.rows.last().unwrap();
    assert_eq!(last.text, "再贴一行");
    assert_eq!(rt.state.selection_head.as_ref(), Some(&last.id));
    assert_eq!(rt.state.rows.iter().filter(|r| r.text == "再贴一行").count(), 2);
}

#[test]
fn rich_copy_plain_copy_and_paste_keep_unicode_ranges_and_notes_intact() {
    let mut rt = outline("- **中文** [链接](https://example.org)🌲\n- 末行", 0);
    stroke(&mut rt, Key::Command('c'), Mods::CMD | Mods::SHIFT);
    assert_eq!(rt.take_copy_request().unwrap().content().text(), "中文 链接🌲");
    command(&mut rt, 'a');
    command(&mut rt, 'c');
    let rich = rt.take_copy_request().unwrap();
    assert_eq!(rich.content().text(), rt.state.rows[0].text);
    key(&mut rt, Key::End);
    stroke(&mut rt, Key::Enter, Mods::ALT);
    rt.paste("- 甲\n- 乙");
    frame(&mut rt);
    assert_eq!(rt.state.rows.len(), 2);
    assert_eq!(rt.state.rows[0].note, "- 甲\n- 乙");
    stroke(&mut rt, Key::Enter, Mods::ALT);
    key(&mut rt, Key::End);
    stroke(&mut rt, Key::Down, Mods::SHIFT);
    let markdown = write(&mut rt, 'c', Ok(()));
    key(&mut rt, Key::Enter);
    key(&mut rt, Key::Enter);
    let empty = rt.state.rows.last().unwrap().id.clone();
    rt.paste(&markdown);
    frame(&mut rt);
    assert_eq!(rt.state.rows.len(), 4);
    assert_eq!(rt.state.rows[2].id, empty);
    assert_eq!(rt.state.rows[2].note, "- 甲\n- 乙");
    assert_eq!(rt.state.editing.as_ref(), Some(&rt.state.rows[3].id));
    command(&mut rt, 'z');
    assert_eq!(rt.state.rows.len(), 3);
    assert!(rt.state.rows[2].text.is_empty());
}

#[test]
fn shift_arrows_start_with_text_then_extend_shrink_and_reverse_row_selection() {
    let mut rt = outline("- 甲\n  - 乙项\n- 丙\n- 丁", 1);
    let id = rt.state.rows[1].id.clone();
    key(&mut rt, Key::Left);
    stroke(&mut rt, Key::Down, Mods::SHIFT);
    assert_eq!(rt.state.fields[&field(&id, false)].range(), ("乙".len(), "乙项".len()));
    assert!(rt.state.selected.is_empty());
    stroke(&mut rt, Key::Down, Mods::SHIFT);
    assert_eq!(selected(&rt), ["乙项", "丙"]);
    stroke(&mut rt, Key::Down, Mods::SHIFT);
    assert_eq!(selected(&rt), ["乙项", "丙", "丁"]);
    stroke(&mut rt, Key::Up, Mods::SHIFT);
    stroke(&mut rt, Key::Up, Mods::SHIFT);
    assert_eq!(selected(&rt), ["乙项"]);
    stroke(&mut rt, Key::Up, Mods::SHIFT);
    assert_eq!(selected(&rt), ["甲", "乙项"]);
    key(&mut rt, Key::Enter);
    assert!(rt.state.selected.is_empty());
    assert_eq!(rt.state.editing.as_ref(), Some(&rt.state.rows[0].id));
    commit(&mut rt, "尾");
    assert_eq!(rt.state.rows[0].text, "甲尾");
}

#[test]
fn command_palette_and_nested_row_menu_restore_the_same_editor_selection() {
    let mut rt = outline("- 甲🌲乙\n- 新的一行", 0);
    let id = rt.state.rows[0].id.clone();
    let original = rt.state.rows.clone();
    stroke(&mut rt, Key::Left, Mods::SHIFT);
    stroke(&mut rt, Key::Command('k'), Mods::CMD | Mods::SHIFT);
    assert!(rt.find("command-palette").is_some());
    commit(&mut rt, "创建副本");
    assert!(rt.find("palette-cmd-duplicate").is_some());
    // A destructive outline command over the palette edits only its field.
    stroke(&mut rt, Key::Backspace, Mods::CMD | Mods::SHIFT);
    assert_eq!(rt.state.rows, original);
    command(&mut rt, 'k');
    assert!(rt.find("search-palette").is_some());
    key(&mut rt, Key::Escape);
    let input = field(&id, false);
    assert!(rt.state.fields[&input].focused);
    assert_eq!(rt.state.fields[&input].range(), ("甲🌲".len(), "甲🌲乙".len()));
    rt.update(|s, tx| s.open(crate::overlays::Panel::Row(id.clone()), tx));
    frame(&mut rt);
    click(&mut rt, "row-format");
    assert!(rt.find("row-formats").is_some());
    key(&mut rt, Key::Escape);
    assert!(rt.find("row-menu").is_some());
    key(&mut rt, Key::Escape);
    assert!(!rt.state.overlay.visible());
    commit(&mut rt, "丙");
    assert_eq!(rt.state.rows[0].text, "甲🌲丙");
}

#[test]
fn font_shortcuts_and_link_formatting_preserve_the_page_caret() {
    let mut rt = outline("- 文字", 0);
    rt.set_key_platform(KeyPlatform::Windows);
    let initial = rt.state.prefs.font_size;
    let revision = rt.state.doc.ws.tree.revision();
    command(&mut rt, '=');
    assert_eq!(rt.state.prefs.font_size, initial + 1.);
    command(&mut rt, '0');
    assert_eq!(rt.state.prefs.font_size, initial);
    assert_eq!(rt.state.doc.ws.tree.revision(), revision);
    command(&mut rt, 'a');
    stroke(&mut rt, Key::Text("k".into()), Mods::ALT);
    assert_eq!(rt.state.rows[0].text, "[文字](https://)");
    commit(&mut rt, "https://example.org");
    assert_eq!(rt.state.rows[0].text, "[文字](https://example.org)");
    command(&mut rt, 'z');
    assert_eq!(rt.state.rows[0].text, "[文字](https://)");
    command(&mut rt, 'z');
    assert_eq!(rt.state.rows[0].text, "文字");
}

#[test]
fn move_picker_acts_on_selected_branches_in_document_order_with_one_undo() {
    let mut rt = outline("- 观测\n  - 第一天\n- 记录\n- 归档", 0);
    let before = rt.state.rows.clone();
    stroke(&mut rt, Key::Down, Mods::SHIFT);
    stroke(&mut rt, Key::Down, Mods::SHIFT);
    let open = |rt: &mut Window| stroke(rt, Key::Command('m'), Mods::CMD | Mods::SHIFT);
    open(&mut rt);
    assert!(rt.find("destination-palette").is_some());
    commit(&mut rt, "第一天");
    key(&mut rt, Key::Enter);
    assert!(rt.state.overlay.visible());
    key(&mut rt, Key::Escape);
    assert_eq!(selected(&rt), ["观测", "第一天", "记录"]);
    open(&mut rt);
    commit(&mut rt, "归档");
    key(&mut rt, Key::Enter);
    assert_eq!(
        rt.state.rows.iter().map(|r| (r.text.as_str(), r.depth)).collect::<Vec<_>>(),
        [("归档", 0), ("观测", 1), ("第一天", 2), ("记录", 1)]
    );
    command(&mut rt, 'z');
    assert_eq!(rt.state.rows, before);
}

#[test]
fn next_and_previous_match_wrap_without_stopping_on_context_rows() {
    let mut rt = outline("- 父一\n  - 目标甲\n- 父二\n  - 目标乙", 0);
    rt.set_key_platform(KeyPlatform::Windows);
    command(&mut rt, 'f');
    commit(&mut rt, "目标");
    command(&mut rt, 'g');
    assert_eq!(rt.state.editing.as_ref(), Some(&rt.state.rows[1].id));
    key(&mut rt, Key::Function(3));
    assert_eq!(rt.state.editing.as_ref(), Some(&rt.state.rows[3].id));
    command(&mut rt, 'g');
    assert_eq!(rt.state.editing.as_ref(), Some(&rt.state.rows[1].id));
    stroke(&mut rt, Key::Command('g'), Mods::CMD | Mods::SHIFT);
    assert_eq!(rt.state.editing.as_ref(), Some(&rt.state.rows[3].id));
}

#[test]
fn page_selection_reaches_unmounted_rows_and_can_reverse() {
    let text = (0..180).map(|i| format!("- 资料第{i}行")).collect::<Vec<_>>().join("\n");
    let mut rt = outline(&text, 0);
    assert!(rt.state.virtualized());
    stroke(&mut rt, Key::PageDown, Mods::SHIFT);
    let page = rt.state.selected.len();
    assert!((5..80).contains(&page), "measured first page selected {page} rows");
    stroke(&mut rt, Key::PageDown, Mods::SHIFT);
    assert!(rt.state.selected.len() > page);
    stroke(&mut rt, Key::Home, Mods::SHIFT);
    assert_eq!(selected(&rt), ["资料第0行"]);
    stroke(&mut rt, Key::End, Mods::SHIFT);
    assert_eq!(rt.state.selected.len(), 180);
    key(&mut rt, Key::Enter);
    commit(&mut rt, "末");
    assert_eq!(rt.state.rows.last().unwrap().text, "资料第179行末");
}

#[test]
fn bulk_move_completion_and_deletion_each_undo_as_one_command() {
    let mut rt = outline("- A\n- B\n- C\n- D", 1);
    stroke(&mut rt, Key::Down, Mods::SHIFT);
    assert_eq!(selected(&rt), ["B", "C"]);
    stroke(&mut rt, Key::Down, Mods::CMD | Mods::SHIFT);
    assert_eq!(rt.state.rows[1].text, "D");
    assert_eq!(selected(&rt), ["B", "C"]);
    command(&mut rt, 'z');
    assert_eq!(rt.state.rows[1].text, "B");
    assert_eq!(selected(&rt), ["B", "C"]);
    stroke(&mut rt, Key::Enter, Mods::CMD);
    assert!(rt.state.rows[1].completed && rt.state.rows[2].completed);
    command(&mut rt, 'z');
    assert!(!rt.state.rows.iter().any(|r| r.completed));
    key(&mut rt, Key::Delete);
    assert_eq!(rt.state.rows.len(), 2);
    command(&mut rt, 'z');
    assert_eq!(rt.state.rows.len(), 4);
}

#[test]
fn in_page_search_expansion_is_ephemeral_for_mouse_and_keyboard() {
    let mut s = empty();
    s.doc.import_text("- A target\n  - Child\n    - Deep\n- B target\n  - Other", None).unwrap();
    s.refresh(true);
    let a = s.rows[0].id.clone();
    let b = s.rows[3].id.clone();
    s.doc.set_collapsed(&a, true).unwrap();
    let revision = s.doc.ws.tree.revision();
    s.filter = "target".into();
    s.refresh(true);
    let mut rt = window(s, (1080., 650.));
    assert_eq!(rt.state.rows.len(), 2);
    assert!(rt.state.rows.iter().all(|r| r.collapsed));
    click(&mut rt, &format!("fold-{a}"));
    assert_eq!(rt.state.rows.len(), 3);
    assert_eq!(rt.state.rows[1].text, "Child");
    command(&mut rt, 'f');
    command(&mut rt, 'a');
    commit(&mut rt, "Other");
    assert_eq!(rt.state.rows[0].id, b);
    key(&mut rt, Key::Escape);
    assert_eq!(rt.state.rows[1].text, "Child");
    command(&mut rt, 'a');
    stroke(&mut rt, Key::Up, Mods::CMD);
    assert_eq!(rt.state.rows.len(), 2);
    stroke(&mut rt, Key::Down, Mods::CMD);
    assert_eq!(rt.state.rows.len(), 4);
    assert_eq!(rt.state.doc.ws.tree.revision(), revision);
    key(&mut rt, Key::Escape);
    click(&mut rt, "clear-filter");
    assert!(rt.state.search_expanded.is_empty());
    assert_eq!(rt.state.rows.len(), 3);
    assert!(rt.state.rows[0].collapsed && !rt.state.rows[1].collapsed);
    assert_eq!(rt.state.rows[2].text, "Other");
}

#[test]
fn select_all_then_fold_changes_only_selected_roots_and_undo_is_atomic() {
    let mut rt = outline("- A\n  - A1\n    - A2\n- B\n  - B1\n- C", 0);
    command(&mut rt, 'a');
    assert!(rt.state.selected.is_empty());
    command(&mut rt, 'a');
    assert_eq!(selected(&rt), ["A", "A1", "A2", "B", "B1", "C"]);
    stroke(&mut rt, Key::Up, Mods::CMD);
    assert_eq!(selected(&rt), ["A", "B", "C"]);
    assert_eq!(rt.state.rows.len(), 3);
    command(&mut rt, 'z');
    assert_eq!(rt.state.rows.len(), 6);
    command(&mut rt, 'y');
    assert_eq!(rt.state.rows.len(), 3);
    stroke(&mut rt, Key::Down, Mods::CMD);
    assert_eq!(rt.state.rows.len(), 6);
    assert!(!rt.state.rows[1].collapsed);
    key(&mut rt, Key::Escape);
    assert!(rt.state.selected.is_empty() && rt.state.selection_head.is_none() && rt.state.selection_anchor.is_none());
}

#[test]
fn level_shortcuts_use_control_on_mac_and_alt_elsewhere() {
    let mut rt = outline("- A\n  - B\n    - C\n      - D", 0);
    for (platform, modifier) in [(KeyPlatform::Mac, Mods::CTRL), (KeyPlatform::Windows, Mods::ALT), (KeyPlatform::Linux, Mods::ALT)] {
        rt.set_key_platform(platform);
        for (digit, count) in [("1", 1), ("2", 2), ("3", 3), ("0", 4)] {
            stroke(&mut rt, Key::Text(digit.into()), modifier);
            assert_eq!(rt.state.rows.len(), count, "{platform:?} {digit}");
            assert_eq!(rt.state.rows[0].text, "A");
        }
    }
    stroke(&mut rt, Key::Up, Mods::CMD);
    assert_eq!(rt.state.rows.len(), 1);
    stroke(&mut rt, Key::Down, Mods::CMD);
    assert_eq!(rt.state.rows.len(), 4);
}

#[test]
fn alt_enter_transfers_the_tail_and_undo_redo_restore_the_correct_field() {
    let mut rt = outline("- 标题🌲正文", 0);
    let id = rt.state.rows[0].id.clone();
    rt.state.doc.set_note(&id, "原备注").unwrap();
    rt.state.refresh(true);
    key(&mut rt, Key::Left);
    key(&mut rt, Key::Left);
    stroke(&mut rt, Key::Enter, Mods::ALT);
    assert_eq!(rt.state.raw(&id, false), Some("标题🌲"));
    assert_eq!(rt.state.raw(&id, true), Some("正文\n原备注"));
    assert!(rt.state.note_mode);
    assert_eq!(rt.state.fields[&field(&id, true)].focus, 0);
    command(&mut rt, 'z');
    assert_eq!(rt.state.raw(&id, false), Some("标题🌲正文"));
    assert_eq!(rt.state.raw(&id, true), Some("原备注"));
    assert!(!rt.state.note_mode);
    assert_eq!(rt.state.fields[&field(&id, false)].focus, "标题🌲".len());
    command(&mut rt, 'y');
    assert!(rt.state.note_mode);
    commit(&mut rt, "补充");
    stroke(&mut rt, Key::Enter, Mods::SHIFT);
    stroke(&mut rt, Key::Enter, Mods::ALT);
    assert_eq!(rt.state.raw(&id, true), Some("补充\n正文\n原备注"));
    assert!(!rt.state.note_mode);
    assert_eq!(rt.state.fields[&field(&id, false)].focus, "标题🌲".len());
}

#[test]
fn empty_note_backspace_returns_to_body_and_double_return_creates_a_row() {
    let mut rt = outline("- [ ] 事项\n- 其他", 0);
    stroke(&mut rt, Key::Enter, Mods::ALT);
    assert!(rt.state.note_mode);
    key(&mut rt, Key::Backspace);
    assert!(!rt.state.note_mode);
    stroke(&mut rt, Key::Enter, Mods::CMD | Mods::SHIFT);
    assert!(rt.state.note_mode);
    commit(&mut rt, "备注");
    key(&mut rt, Key::Enter);
    assert_eq!(rt.state.rows[0].note, "备注\n");
    key(&mut rt, Key::Enter);
    assert_eq!(rt.state.rows[0].note, "备注");
    assert_eq!(rt.state.rows[1].kind, "todo");
    assert_eq!(rt.state.rows[1].text, "");
    assert_eq!(rt.state.rows.len(), 3);
    assert!(!rt.state.note_mode);
    command(&mut rt, 'z');
    assert_eq!(rt.state.rows.len(), 2);
    assert_eq!(rt.state.rows[0].note, "备注\n");
    assert!(rt.state.note_mode);
}
