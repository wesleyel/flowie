use super::*;
use crate::{
    edit::field,
    overlays::Panel,
    tests::{Window, click, command, commit, empty, frame, key, stroke, window},
};
use rune::{ClipboardContent, Ime, Key, KeyPlatform, Mods};

fn outline(raw: &str) -> State {
    let mut s = empty();
    s.prefs.sidebar = false;
    s.doc.import_text(raw, None).unwrap();
    s.refresh(true);
    s
}

fn toggle(rt: &mut Window) {
    rt.update(|s, tx| Action::ReadingMode.run(s, tx));
    frame(rt);
}

#[track_caller]
fn no_editor(s: &State) {
    assert!(s.reading_mode);
    assert!(s.editing.is_none() && s.doc.ws.editing().is_none());
    assert!(s.fields.is_empty() && s.field_key.is_none() && s.selected.is_empty());
    assert!(s.math.is_none() && s.slash.is_none() && !s.note_mode);
}

#[test]
fn reading_disables_direct_capture_and_keeps_depth_navigation() {
    use flowie_editor::page_model::PageDepthStep;
    let mut rt = window(outline("- part\n  - child"), (1000., 700.));
    toggle(&mut rt);
    assert!(!Action::QuickCapture.available(&rt.state));
    rt.update(crate::capture::open);
    frame(&mut rt);
    assert!(!rt.state.overlay.visible());
    rt.update(|s, tx| Action::StepDepth(PageDepthStep::Less).run(s, tx));
    frame(&mut rt);
    no_editor(&rt.state);
    assert_eq!(rt.state.rows.len(), 1);
    toggle(&mut rt);
    assert!(Action::QuickCapture.available(&rt.state));
    command(&mut rt, 'z');
    assert_eq!(rt.state.rows.len(), 2);
}

#[test]
fn reading_is_local_and_exits_from_the_header_palette_and_menu() {
    for platform in [KeyPlatform::Mac, KeyPlatform::Linux, KeyPlatform::Windows] {
        let mut rt = window(empty(), (1140., 930.));
        rt.set_key_platform(platform);
        let (key_press, mods) = if platform == KeyPlatform::Mac {
            (Key::Command('r'), Mods::CMD | Mods::ALT)
        } else {
            (Key::Text("R".into()), Mods::ALT | Mods::SHIFT)
        };
        let prefs = serde_json::to_value(&rt.state.prefs).unwrap();
        stroke(&mut rt, key_press.clone(), mods);
        no_editor(&rt.state);
        assert_eq!(serde_json::to_value(&rt.state.prefs).unwrap(), prefs);
        for hidden in ["nav-new", "add-item", "undo", "redo"] {
            assert!(rt.find(hidden).is_none(), "{hidden}");
        }
        click(&mut rt, "exit-reading");
        assert!(!rt.state.reading_mode);
        click(&mut rt, "page-more");
        click(&mut rt, "more-reading-mode");
        no_editor(&rt.state);
        rt.update(|s, tx| s.open(Panel::Commands, tx));
        frame(&mut rt);
        commit(&mut rt, "reading mode");
        assert!(rt.find("palette-cmd-reading-mode").is_some());
        key(&mut rt, Key::Enter);
        assert!(!rt.state.reading_mode);
        rt.state.prefs.shortcuts.replace(Action::ReadingMode, platform, vec![]).unwrap();
        stroke(&mut rt, key_press, mods);
        assert!(!rt.state.reading_mode && !rt.state.doc.can_undo());
    }
}

#[test]
fn switching_drops_only_unconfirmed_ime_and_preserves_the_last_undo_group() {
    for note in [false, true] {
        let mut s = outline("- 原稿");
        let id = s.rows[0].id.clone();
        s.doc.set_note(&id, "备注").unwrap();
        s.refresh(true);
        let mut rt = window(s, (960., 690.));
        rt.update(|s, tx| s.focus(&id, note, None, tx));
        frame(&mut rt);
        commit(&mut rt, "已确认🌲");
        rt.ime(Ime::Preedit("zu".into(), None, vec![]));
        frame(&mut rt);
        assert!(rt.state.fields[&field(&id, note)].is_composing());
        toggle(&mut rt);
        no_editor(&rt.state);
        let before = if note { "备注" } else { "原稿" };
        let committed = format!("{before}已确认🌲");
        assert_eq!(rt.state.raw(&id, note), Some(committed.as_str()));
        commit(&mut rt, "组");
        command(&mut rt, 'z');
        no_editor(&rt.state);
        assert_eq!(rt.state.raw(&id, note), Some(committed.as_str()));
        click(&mut rt, "exit-reading");
        command(&mut rt, 'z');
        assert_eq!(rt.state.raw(&id, note), Some(before));
        assert_eq!(rt.state.note_mode, note);
    }
}

#[test]
fn static_rows_notes_titles_and_equations_do_not_open_a_text_input() {
    for size in [(1140., 840.), (360., 690.)] {
        let mut s = outline("- 文章\n  - 普通正文\n  - $x^2$\n  - 行间 $a+b$ 公式");
        let page = s.rows[0].id.clone();
        s.root = Some(page.clone());
        let id = s.rows[1].id.clone();
        s.doc.set_note(&id, "**备注**").unwrap();
        s.refresh(true);
        let equation = s.rows[1].id.clone();
        let inline = s.rows[2].id.clone();
        let rev = s.doc.ws.tree.revision();
        let mut rt = window(s, size);
        rt.update(|s, tx| s.select_all_rows(tx));
        frame(&mut rt);
        toggle(&mut rt);
        no_editor(&rt.state);
        assert!(rt.find(&format!("insert-{id}")).is_none());
        for key in [field(&page, false), field(&id, false), field(&id, true), field(&equation, false), field(&inline, false)] {
            click(&mut rt, &key);
            commit(&mut rt, "禁止修改");
            no_editor(&rt.state);
        }
        for c in ['a', 'b', 'n', 'v', 'z', 'y', 'd'] {
            command(&mut rt, c);
        }
        key(&mut rt, Key::Enter);
        key(&mut rt, Key::Delete);
        rt.paste("- 新内容");
        frame(&mut rt);
        no_editor(&rt.state);
        assert_eq!(rt.state.doc.ws.tree.revision(), rev);
        click(&mut rt, "exit-reading");
        click(&mut rt, &field(&id, true));
        assert!(rt.state.note_mode && rt.state.editing.as_ref() == Some(&id));
    }
}

#[test]
fn remaining_context_actions_and_stale_callbacks_cannot_write() {
    let mut s = outline("- [ ] 已有条目");
    let id = s.rows[0].id.clone();
    let mut tx = Tx::default();
    let revision = s.doc.ws.tree.revision();
    s.toggle_reading(&mut tx);
    s.open(Panel::Row(id.clone()), &mut tx);
    use Action::*;
    for action in [Copy, CopyPlain, CopyLink, Star, OpenRow, Save(flowie_doc::api::ExportFormat::Markdown)] {
        assert!(action.available(&s), "{action:?}");
    }
    for action in [
        Create,
        NewPage,
        AddTask,
        Complete,
        Note,
        SelectAll,
        Undo,
        Redo,
        Paste,
        PasteRows,
        Images,
        Import,
        Cut,
        Duplicate,
        MoveTo,
        MirrorTo,
        ToggleTemplate,
        InsertMirror,
        InsertTemplate,
        Templates,
        Format,
        Kind("h1"),
        Indent,
        Outdent,
        MoveUp,
        MoveDown,
        Delete,
    ] {
        assert!(!action.available(&s), "{action:?}");
        action.run(&mut s, &mut tx);
    }
    s.close_panel(&mut tx);
    s.new_page(&mut tx);
    s.create(&mut tx);
    s.insert_after(&id, &mut tx);
    s.undo(&mut tx);
    s.redo(&mut tx);
    s.select(&id, false, &mut tx);
    s.paste_outline_content(&ClipboardContent::new("- 迟到的粘贴"), &mut tx);
    s.apply_row_action(vec![id.clone()], "delete", &mut tx);
    s.open_journal("2026-05-22", &mut tx);
    assert!(s.doc.journal_day("2026-05-22").unwrap().is_none());
    assert!(s.bind_field(&id, true).is_none());
    assert_eq!(s.doc.ws.tree.revision(), revision);
    no_editor(&s);
}

#[test]
fn late_clipboard_replies_are_cancelled_even_if_the_selection_is_recreated() {
    let mut rt = window(outline("- 原文\n- 另一条"), (1040., 720.));
    command(&mut rt, 'a');
    command(&mut rt, 'x');
    let cut = rt.take_copy_request().unwrap();
    command(&mut rt, 'v');
    let paste = rt.take_clipboard_read_requests();
    assert_eq!(paste.len(), 1);
    toggle(&mut rt);
    no_editor(&rt.state);
    toggle(&mut rt);
    command(&mut rt, 'a');
    assert_eq!(rt.state.selected.len(), 2);
    assert!(rt.complete_copy(cut.id().unwrap(), Ok(())));
    assert!(rt.complete_clipboard_read(paste[0].id, ClipboardContent::new("- 迟到的粘贴")));
    frame(&mut rt);
    assert_eq!(rt.state.rows.len(), 2);
    assert_eq!(rt.state.rows[0].text, "原文");
}

#[test]
fn links_after_hidden_markup_keep_their_hit_boxes_across_navigation() {
    let mut s = outline("- 起点\n- 目标");
    let id = s.rows[0].id.clone();
    let target = s.rows[1].id.clone();
    let raw = format!("**开头** 👩‍💻 [跳转到目标](flowie:{target}) #筛选");
    s.doc.set_text(&id, &raw).unwrap();
    s.refresh(true);
    let mut rt = window(s, (960., 680.));
    toggle(&mut rt);
    let key = field(&id, false);
    click(&mut rt, &format!("{key}-link-0"));
    assert_eq!(rt.state.root.as_ref(), Some(&target));
    no_editor(&rt.state);
    click(&mut rt, "back");
    click(&mut rt, &format!("{key}-link-1"));
    assert_eq!(rt.state.filter, "#筛选");
    no_editor(&rt.state);
}

#[test]
fn query_and_todo_clicks_stay_interactive_and_undoable_after_exit() {
    let s = outline("- {{query is:todo is:open}}\n- [ ] 任务");
    let query = s.rows[0].id.clone();
    let task = s.rows[1].id.clone();
    let mut rt = window(s, (960., 680.));
    toggle(&mut rt);
    click(&mut rt, &format!("query-{query}"));
    assert!(rt.state.rows[0].collapsed);
    click(&mut rt, &format!("query-fold-{query}"));
    click(&mut rt, &format!("query-check-{query}-{task}"));
    assert!(rt.state.doc.bullet(&task).unwrap().completed);
    click(&mut rt, &format!("marker-{task}"));
    assert!(!rt.state.doc.bullet(&task).unwrap().completed);
    command(&mut rt, 'z');
    assert!(!rt.state.doc.bullet(&task).unwrap().completed);
    no_editor(&rt.state);
    click(&mut rt, "exit-reading");
    command(&mut rt, 'z');
    assert!(rt.state.doc.bullet(&task).unwrap().completed);
}

#[test]
fn next_and_previous_match_wrap_without_creating_a_virtual_editor() {
    let s = outline(&"- 关键词\n".repeat(160));
    let first = s.rows[0].id.clone();
    let second = s.rows[1].id.clone();
    let last = s.rows[159].id.clone();
    let mut rt = window(s, (970., 640.));
    toggle(&mut rt);
    command(&mut rt, 'f');
    commit(&mut rt, "关键词");
    key(&mut rt, Key::Enter);
    assert!(rt.state.virtualized());
    for (next, target) in [(true, &first), (true, &second), (false, &first), (false, &last)] {
        rt.update(|s, tx| s.jump_match(next, tx));
        frame(&mut rt);
        assert_eq!(rt.state.reading_match.as_ref(), Some(target));
        no_editor(&rt.state);
    }
    rt.settle_all();
    frame(&mut rt);
    assert!(rt.find(&field(&last, false)).is_some());
    assert!(rt.state.page_scroll > 0.);
    key(&mut rt, Key::Escape);
    assert!(rt.state.reading_match.is_none());
    no_editor(&rt.state);
}
