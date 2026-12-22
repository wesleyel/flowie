use super::*;
use crate::tests::{Window, click, command, commit, empty, frame, key, stroke, window};
use flowie_core::{ROOT, tree::virtual_id};
use rune::{CloseResponse, Ime, Key, Mods, QuitResponse};

fn launch(mut s: State, width: f32) -> Window {
    s.doc.ws.commit_with_imports(None, None, None);
    s.refresh(true);
    window(s, (width, 650.))
}

fn setup(raw: &str, width: f32) -> (Window, NodeId) {
    let mut s = empty();
    let id = s.doc.ws.tree.create_at(ROOT, 0, raw);
    (launch(s, width), id)
}

fn focus(rt: &mut Window, id: NodeId, note: bool, a: u32, b: u32) {
    rt.update(|s, tx| s.focus(&id.to_string(), note, Some((a, b)), tx));
    frame(rt);
}

fn caret(rt: &Window, id: NodeId, note: bool, offset: usize) {
    let name = field(&id.to_string(), note);
    assert_eq!(rt.state.field_key.as_ref(), Some(&name));
    assert_eq!(rt.state.fields[&name].range(), (offset, offset));
    assert!(rt.state.fields[&name].focused);
}

fn context(rt: &mut Window, name: &str) {
    let (x, y) = rt.find(name).unwrap_or_else(|| panic!("missing {name}"));
    rt.pointer_move(x, y);
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    frame(rt);
}

fn rename(rt: &mut Window, new: &str) {
    key(rt, Key::Function(2));
    assert!(rt.find(INPUT).is_some());
    assert!(rt.state.overlay.query.focused);
    command(rt, 'a');
    commit(rt, new);
    assert_eq!(rt.state.overlay.query.text, new);
}

#[test]
fn rename_rewrites_child_prefixes_and_notes_once_and_tracks_the_second_occurrence() {
    let mut s = empty();
    let tree = &mut s.doc.ws.tree;
    let prefix = "😀 #WORK/甲 与 ";
    let raw = format!("{prefix}#work。");
    let row = tree.create_at(ROOT, 0, &raw);
    tree.set_note(row, "保留 #worker 和 #work/乙");
    let folder = tree.create_at(ROOT, 1, "资料");
    let hidden = tree.create_at(folder, 0, "#Work #work ");
    tree.set_collapsed(folder, true);
    let mirror = tree.create_mirror(row, ROOT, 2).unwrap();
    let mut rt = launch(s, 1020.);
    let a = prefix.encode_utf16().count() as u32;
    focus(&mut rt, row, false, a, a + 5);
    rename(&mut rt, "项目/工作");
    let draft = rt.state.overlay.tag.as_ref().unwrap();
    assert_eq!(draft.usage, (5, 2));
    assert_eq!(draft.cap.raw_range, prefix.len()..prefix.len() + 5);
    assert_eq!(rt.state.doc.ws.tree.node(row).text, raw);
    key(&mut rt, Key::Enter);
    let tree = &rt.state.doc.ws.tree;
    let result = "😀 #项目/工作/甲 与 #项目/工作";
    assert_eq!(tree.node(row).text, format!("{result}。"));
    assert_eq!(tree.node(row).note, "保留 #worker 和 #项目/工作/乙");
    assert_eq!(tree.node(hidden).text, "#项目/工作 #项目/工作 ");
    assert_eq!(tree.content(mirror).text, tree.node(row).text);
    assert!(tree.node(folder).collapsed);
    caret(&rt, row, false, result.len());
    command(&mut rt, 'z');
    let tree = &rt.state.doc.ws.tree;
    assert_eq!(tree.node(row).text, raw);
    assert_eq!(tree.node(row).note, "保留 #worker 和 #work/乙");
    assert_eq!(tree.node(hidden).text, "#Work #work ");
    caret(&rt, row, false, prefix.len() + 5);
    command(&mut rt, 'y');
    caret(&rt, row, false, result.len());
}

#[test]
fn note_in_a_virtual_branch_is_restored_by_undo_and_redo_after_moving_away() {
    let mut s = empty();
    let tree = &mut s.doc.ws.tree;
    let parent = tree.create_at(ROOT, 0, "资料");
    let child = tree.create_at(parent, 0, "#a");
    tree.set_note(child, "备注 #a");
    let alias = tree.create_mirror(parent, ROOT, 1).unwrap();
    tree.set_collapsed(alias, false);
    let id = virtual_id(alias, child);
    let mut rt = launch(s, 900.);
    focus(&mut rt, id, true, 5, 5);
    rename(&mut rt, "#新标签");
    click(&mut rt, "tag-apply");
    assert_eq!(rt.state.doc.ws.tree.node(child).text, "#新标签");
    assert_eq!(rt.state.doc.ws.tree.node(child).note, "备注 #新标签");
    caret(&rt, id, true, "备注 #新标签".len());
    focus(&mut rt, child, false, 0, 0);
    command(&mut rt, 'z');
    assert_eq!(rt.state.doc.ws.tree.node(child).note, "备注 #a");
    caret(&rt, id, true, "备注 #a".len());
    focus(&mut rt, child, false, 0, 0);
    command(&mut rt, 'y');
    caret(&rt, id, true, "备注 #新标签".len());
}

#[test]
fn secondary_press_uses_shaped_glyphs_in_a_mixed_line_and_leaves_normal_taps_alone() {
    let prefix = "**中文** $x$ [文档](flowie:0000000000000000000000000000002a) #旧 ";
    let raw = format!("{prefix}#旧");
    let (mut rt, id) = setup(&raw, 1050.);
    let key_name = field(&id.to_string(), false);
    context(&mut rt, &format!("{key_name}-link-2"));
    assert_eq!(rt.state.overlay.tag.as_ref().unwrap().cap.raw_range, prefix.len()..raw.len());
    key(&mut rt, Key::Escape);
    caret(&rt, id, false, raw.len());
    let first = format!("{key_name}-tag-0");
    click(&mut rt, &first);
    assert!(rt.state.filter.is_empty());
    assert!(!rt.state.overlay.visible());
    assert!(rt.state.fields[&key_name].focus < prefix.len());
    context(&mut rt, &first);
    assert_eq!(rt.state.overlay.tag.as_ref().unwrap().cap.raw_range.start, raw.find("#旧").unwrap());
    click(&mut rt, "tag-dismiss");
    assert_eq!(rt.state.doc.ws.tree.node(id).text, raw);
    assert!(rt.state.math.is_none());
}

#[test]
fn invalid_name_and_conflicting_sync_leave_the_draft_available_to_copy_or_cancel() {
    let (mut rt, id) = setup("中 #原文 后", 1040.);
    focus(&mut rt, id, false, 2, 2);
    rename(&mut rt, "分组//无效");
    key(&mut rt, Key::Enter);
    assert!(rt.find("tag-error").is_some());
    assert!(rt.state.overlay.query.focused);
    assert_eq!(rt.state.doc.ws.tree.node(id).text, "中 #原文 后");
    command(&mut rt, 'a');
    commit(&mut rt, "新值");
    rt.update(|s, _| {
        s.doc.set_text(&id.to_string(), "改 #原文 后").unwrap();
        s.refresh(true);
    });
    frame(&mut rt);
    key(&mut rt, Key::Enter);
    assert!(matches!(rt.state.overlay.tag.as_ref().unwrap().issue, Some(Issue::Stale)));
    assert_eq!(rt.state.overlay.query.text, "新值");
    assert_eq!(rt.state.doc.ws.tree.node(id).text, "改 #原文 后");
    command(&mut rt, 'a');
    command(&mut rt, 'c');
    assert_eq!(rt.take_copy_request().unwrap().content().text(), "新值");
    key(&mut rt, Key::Escape);
    assert!(!rt.state.overlay.visible());
    assert_eq!(rt.state.doc.ws.tree.node(id).text, "改 #原文 后");
}

#[test]
fn ime_and_draft_history_stay_local_and_close_defers_until_discard_or_apply() {
    let (mut rt, id) = setup("原 #one", 900.);
    let armed = |rt: &Window| rt.core().host.confirm_leave.current() == Some(&true);
    focus(&mut rt, id, false, 3, 3);
    key(&mut rt, Key::Function(2));
    assert!(!armed(&rt));
    command(&mut rt, 'a');
    rt.ime(Ime::Preedit("xiang".into(), None, vec![]));
    frame(&mut rt);
    assert!(armed(&rt));
    assert!(matches!(rt.state.close_request(), CloseResponse::Defer));
    rt.update(|s, tx| accept(s, false, tx));
    rt.update(dismiss);
    frame(&mut rt);
    assert!(rt.state.overlay.query.is_composing());
    assert_eq!(rt.state.doc.ws.tree.node(id).text, "原 #one");
    commit(&mut rt, "项目");
    assert!(matches!(rt.state.quit_request(), QuitResponse::Defer));
    command(&mut rt, 'z');
    assert_eq!(rt.state.overlay.query.text, "#one");
    assert!(!armed(&rt));
    assert_eq!(rt.state.doc.ws.tree.node(id).text, "原 #one");
    command(&mut rt, 'a');
    commit(&mut rt, "新名");
    key(&mut rt, Key::Escape);
    assert!(!armed(&rt));
    assert_eq!(rt.state.doc.ws.tree.node(id).text, "原 #one");
    caret(&rt, id, false, "原 #one".len());
    rename(&mut rt, "two");
    key(&mut rt, Key::Enter);
    assert!(!armed(&rt));
    assert!(matches!(rt.state.close_request(), CloseResponse::Close));
    assert_eq!(rt.state.doc.ws.tree.node(id).text, "原 #two");
}

#[test]
fn phone_actions_copy_filter_and_return_without_renaming() {
    let (mut rt, id) = setup("#活动", 355.);
    focus(&mut rt, id, false, 1, 1);
    key(&mut rt, Key::Function(2));
    for name in ["tag-copy", "tag-dismiss", "tag-find", "tag-apply"] {
        let rect = rt.elements().into_iter().find(|e| !e.exiting && e.key.as_deref() == Some(name)).unwrap().rect;
        assert!(rect[2] >= 44. && rect[3] >= 44., "{name} {rect:?}");
        assert!(rect[0] >= 0. && rect[0] + rect[2] <= 355.);
    }
    click(&mut rt, "tag-copy");
    assert_eq!(rt.take_copy_request().unwrap().content().text(), "#活动");
    caret(&rt, id, false, "#活动".len());
    key(&mut rt, Key::Function(2));
    click(&mut rt, "tag-find");
    assert_eq!(rt.state.filter, "#活动");
    assert_eq!(rt.state.doc.ws.tree.node(id).text, "#活动");
    assert!(!rt.state.overlay.visible());
}

#[test]
fn reading_mode_only_offers_safe_tag_actions() {
    let mut s = empty();
    let id = s.doc.ws.tree.create_at(ROOT, 0, "#工作");
    s.reading_mode = true;
    let mut rt = launch(s, 880.);
    context(&mut rt, &format!("{}-link-0", field(&id.to_string(), false)));
    assert!(rt.find("tag-count").is_some());
    assert!(rt.find(INPUT).is_none() && rt.find("tag-apply").is_none());
    click(&mut rt, "tag-find");
    assert_eq!(rt.state.filter, "#工作");
    assert!(rt.state.editing.is_none());
    assert_eq!(rt.state.doc.ws.tree.node(id).text, "#工作");
}

#[test]
fn partial_selection_code_mentions_and_inline_code_do_not_start_a_tag_rename() {
    let (mut rt, id) = setup("#hello @name \u{60}#opaque\u{60}", 880.);
    for (a, b) in [(0, 4), (7, 7), (16, 16)] {
        focus(&mut rt, id, false, a, b);
        key(&mut rt, Key::Function(2));
        assert!(!rt.state.overlay.visible());
    }
    rt.update(|s, _| {
        s.doc.ws.tree.set_kind(id, BlockKind::Code);
        s.doc.ws.commit_with_imports(None, None, None);
        s.refresh(true);
    });
    focus(&mut rt, id, false, 1, 1);
    key(&mut rt, Key::Function(2));
    assert!(!rt.state.overlay.visible());
}

#[test]
fn modified_enter_renames_then_filters_the_new_hierarchy() {
    let (mut rt, id) = setup("#活动", 900.);
    focus(&mut rt, id, false, 0, 0);
    rename(&mut rt, "#家庭/活动");
    stroke(&mut rt, Key::Enter, Mods::CMD | Mods::CTRL);
    assert_eq!(rt.state.filter, "#家庭/活动");
    assert_eq!(rt.state.doc.ws.tree.node(id).text, "#家庭/活动");
    assert!(!rt.state.overlay.visible());
    assert!(rt.state.rows.iter().any(|r| r.node == id));
}
