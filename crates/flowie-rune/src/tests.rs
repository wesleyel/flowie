//! Real Rune layout, pointer and keyboard events. No desktop process, personal
//! files, clipboard provider or network access is needed by these tests.
use super::*;
use flowie_doc::api::Outline;
use rune::{Env, Ime, Key, KeyEvent, Mods, Runtime, runtime::api::RuntimeConfig};
use storage::Storage;

pub(crate) type Window = Runtime<State>;

pub(crate) fn empty() -> State {
    let mut s = State::new(Storage::default(), Outline::in_memory(), false);
    s.prefs.zh = true;
    s
}
pub(crate) fn frame(rt: &mut Window) {
    rt.frame(1. / 60.);
    rt.frame(1. / 60.);
}
pub(crate) fn window(state: State, size: (f32, f32)) -> Window {
    let mut rt = Runtime::new(state, view, size, Env::new(true, 1.));
    rt.configure(RuntimeConfig { on_key_capture: Some(State::keys), ..Default::default() });
    rt.set_strict_keys(true);
    rt.window_focus(true);
    frame(&mut rt);
    rt
}
pub(crate) fn click(rt: &mut Window, key: &str) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("missing control {key}"));
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    frame(rt);
    rt.pointer_up(x, y);
    frame(rt);
}
pub(crate) fn stroke(rt: &mut Window, key: Key, mods: Mods) {
    rt.key(KeyEvent { key, mods });
    frame(rt);
}
pub(crate) fn key(rt: &mut Window, k: Key) {
    stroke(rt, k, Mods::default());
}
pub(crate) fn command(rt: &mut Window, c: char) {
    stroke(rt, Key::Command(c), Mods { cmd: true, ctrl: true, ..Mods::default() });
}
pub(crate) fn commit(rt: &mut Window, t: &str) {
    rt.ime(Ime::Commit(t.into()));
    frame(rt);
}
#[test]
fn empty_page_keyboard_and_ime_round_trip() {
    let mut rt = window(empty(), (1110., 720.));
    click(&mut rt, "nav-new");
    commit(&mut rt, "新的研究 😀");
    assert_eq!(rt.state.title(), "新的研究 😀");
    key(&mut rt, Key::Enter);
    assert_eq!(rt.state.rows.len(), 1);
    rt.ime(Ime::Preedit("fan".into(), None, vec![]));
    frame(&mut rt);
    commit(&mut rt, "方案甲");
    assert_eq!(rt.state.rows[0].text, "方案甲");
    key(&mut rt, Key::Enter);
    commit(&mut rt, "想法 🌲");
    key(&mut rt, Key::Tab);
    assert_eq!(rt.state.rows[1].depth, 1);
    assert_eq!(rt.state.rows[1].text, "想法 🌲");
    stroke(&mut rt, Key::Tab, Mods { shift: true, ..Default::default() });
    assert_eq!(rt.state.rows[1].depth, 0);
    command(&mut rt, 'z');
    assert_eq!(rt.state.rows[1].depth, 1);
    command(&mut rt, 'y');
    assert_eq!(rt.state.rows[1].depth, 0);
    assert!(rt.state.error.is_none());
}
#[test]
fn editor_joins_at_start_and_splits_on_utf16_boundaries() {
    let mut rt = window(empty(), (960., 670.));
    click(&mut rt, "add-item");
    commit(&mut rt, "A😀文");
    key(&mut rt, Key::Left);
    key(&mut rt, Key::Enter);
    assert_eq!(rt.state.rows.len(), 2);
    assert_eq!(rt.state.rows[0].text, "A😀");
    assert_eq!(rt.state.rows[1].text, "文");
    key(&mut rt, Key::Backspace);
    assert_eq!(rt.state.rows[0].text, "A😀文");
    assert_eq!(rt.state.rows.len(), 1);
    assert_eq!(rt.state.fields[rt.state.field_key.as_ref().unwrap()].focus, "A😀".len());
}

#[test]
fn the_keyboard_palette_uses_layout_not_just_search_api() {
    let mut rt = window(empty(), (1190., 700.));
    click(&mut rt, "add-item");
    commit(&mut rt, "海风");
    key(&mut rt, Key::Enter);
    commit(&mut rt, "去看日出");
    let id = rt.state.rows[0].id.clone();
    command(&mut rt, 'k');
    assert!(rt.find("palette-query").is_some());
    commit(&mut rt, "海风");
    key(&mut rt, Key::Enter);
    assert!(!rt.state.overlay.visible());
    assert_eq!(rt.state.root.as_deref(), Some(id.as_str()));
    click(&mut rt, "back");
    assert_eq!(rt.state.root, None);
    assert_eq!(rt.state.rows.len(), 2);
    click(&mut rt, "nav-calendar");
    assert!(rt.find("journal-calendar").is_some());
    key(&mut rt, Key::Escape);
    assert!(rt.state.sidebar.calendar.is_none());
}
#[test]
fn phone_has_no_extra_input_and_keeps_the_outline_editable() {
    let mut rt = window(empty(), (360., 660.));
    assert!(rt.find("sidebar").is_none());
    click(&mut rt, "show-navigation");
    click(&mut rt, "nav-new");
    commit(&mut rt, "早晨");
    key(&mut rt, Key::Enter);
    commit(&mut rt, "散步");
    assert!(rt.find("quick-entry").is_none());
    assert!(rt.find("editing-tools").is_some());
    click(&mut rt, "toolbar-complete");
    assert!(rt.state.rows[0].completed);
    click(&mut rt, "toolbar-done");
    assert!(rt.state.editing.is_none());
    assert!(rt.find("show-navigation").is_some());
}
#[test]
fn drag_moves_a_whole_branch_and_undo_restores_the_order() {
    let mut s = empty();
    s.doc.import_text("- A\n  - A1\n- B\n- C", None).unwrap();
    s.refresh(true);
    let mut rt = window(s, (1050., 660.));
    let a = rt.state.rows[0].id.clone();
    let c = rt.state.rows[3].id.clone();
    let (x, y) = rt.find(&format!("marker-{a}")).unwrap();
    let (end_x, end_y) = rt.find(&format!("marker-{c}")).unwrap();
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    frame(&mut rt);
    for k in 1..=10 {
        let t = k as f32 / 10.;
        rt.pointer_move(x + (end_x - x) * t, y + (end_y + 9. - y) * t);
        frame(&mut rt);
    }
    assert!(rt.state.guide.is_some(), "drag must show placement before committing");
    assert_eq!(rt.state.rows[0].text, "A");
    rt.pointer_up(end_x, end_y + 9.);
    frame(&mut rt);
    assert_eq!(rt.state.rows.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), ["B", "C", "A", "A1"]);
    assert_eq!(rt.state.rows[3].depth, 1);
    assert!(rt.state.guide.is_none());
    command(&mut rt, 'z');
    assert_eq!(rt.state.rows[0].text, "A");
    assert_eq!(rt.state.rows[1].text, "A1");
    assert!(rt.state.error.is_none());
}

#[test]
fn completions_float_without_moving_siblings_and_restore_focus() {
    for w in [360., 1180.] {
        let mut s = empty();
        s.doc.import_text("- one\n- two\n- three", None).unwrap();
        s.refresh(true);
        let a = s.rows[0].id.clone();
        let b = s.rows[1].id.clone();
        let mut rt = window(s, (w, 643.));
        click(&mut rt, &edit::field(&a, false));
        command(&mut rt, 'a');
        let before = rt.find(&edit::field(&b, false)).unwrap().1;
        commit(&mut rt, "/");
        frame(&mut rt);
        let after = rt.find(&edit::field(&b, false)).unwrap().1;
        assert!((before - after).abs() < 1., "opening suggestions moved the text {before} -> {after}");
        assert!(rt.find("suggestions").is_some());
        key(&mut rt, Key::Down);
        assert_eq!(rt.state.slash, Some(1));
        key(&mut rt, Key::Escape);
        assert!(rt.state.slash.is_none());
        assert_eq!(rt.state.editing.as_deref(), Some(a.as_str()));
        key(&mut rt, Key::Backspace);
        commit(&mut rt, "/");
        click(&mut rt, "suggest-0");
        commit(&mut rt, "现在写");
        assert_eq!(rt.state.rows[0].kind, "todo");
        assert_eq!(rt.state.rows[0].text, "现在写");
        assert_eq!(rt.state.rows[1].text, "two");
    }
}

#[test]
fn virtualized_outline_reveals_an_offscreen_new_row() {
    let mut s = empty();
    let data = (0..1000).map(|i| format!("- 事项 {i}")).collect::<Vec<_>>().join("\n");
    s.doc.import_text(&data, None).unwrap();
    s.refresh(true);
    let mut rt = window(s, (1040., 650.));
    assert!(rt.state.virtualized());
    assert_eq!(rt.state.rows.len(), 1000);
    command(&mut rt, 'n');
    let key = rt.state.field_key.clone().unwrap();
    for _ in 0..40 {
        frame(&mut rt)
    }
    let (_, y) = rt.find(&key).expect("offscreen input did not mount");
    assert!((53.0..650.).contains(&y), "missing reveal, y={y}");
    commit(&mut rt, "第 1001 项");
    assert_eq!(rt.state.rows.last().unwrap().text, "第 1001 项");
    assert_eq!(rt.state.rows[0].text, "事项 0");
}

#[test]
fn arrows_follow_visual_lines_and_cross_row_edges() {
    let mut rt = window(empty(), (415., 720.));
    click(&mut rt, "add-item");
    commit(&mut rt, "上周看过的电影");
    key(&mut rt, Key::Enter);
    commit(&mut rt, &"Every creative idea begins with an observation. ".repeat(4));
    let id = rt.state.rows[1].id.clone();
    let k = edit::field(&id, false);
    let end = rt.state.fields[&k].focus;
    key(&mut rt, Key::Up);
    assert_eq!(rt.state.editing.as_ref(), Some(&id), "Up in wrapped text jumped to previous bullet");
    assert!(rt.state.fields[&k].focus < end);
    for _ in 0..14 {
        if rt.state.editing.as_ref() != Some(&id) {
            break;
        }
        key(&mut rt, Key::Up);
    }
    assert_eq!(rt.state.editing.as_ref(), Some(&rt.state.rows[0].id));
    key(&mut rt, Key::Down);
    assert_eq!(rt.state.editing.as_ref(), Some(&id));
    let n = rt.state.fields[&k].focus;
    for _ in 0..n {
        key(&mut rt, Key::Left)
    }
    assert_eq!(rt.state.fields[&k].focus, 0);
    key(&mut rt, Key::Left);
    let first = edit::field(&rt.state.rows[0].id, false);
    assert_eq!(rt.state.fields[&first].focus, "上周看过的电影".len());
    key(&mut rt, Key::Right);
    assert_eq!(rt.state.fields[&k].focus, 0);
    command(&mut rt, 'n');
    commit(&mut rt, "结尾");
    assert_eq!(rt.state.rows[2].text, "结尾");
}

#[test]
fn native_workspaces_survive_reopen_and_block_parallel_writers() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("独立空间").join("新大纲.sqlite");
    let initial;
    {
        let (store, doc) = Storage::at(&db).unwrap();
        let mut rt = window(State::new(store, doc, true), (1200., 800.));
        assert!(Storage::at(&db).is_err(), "parallel writer must not open");
        initial = rt.state.tree.len();
        click(&mut rt, "nav-new");
        commit(&mut rt, "工作 🚲");
        key(&mut rt, Key::Enter);
        commit(&mut rt, "子项");
        stroke(&mut rt, Key::Command('l'), Mods { cmd: true, ctrl: true, shift: true, ..Default::default() });
        rt.state.prefs.hide_completed = true;
        rt.state.save_preferences();
        rt.state.flush();
        assert!(rt.state.error.is_none(), "{:?}", rt.state.error);
    }
    let (store, doc) = Storage::at(&db).unwrap();
    let s = State::new(store, doc, true);
    assert_eq!(s.tree.len(), initial + 2);
    assert_eq!(s.title(), "工作 🚲");
    assert_eq!(s.rows[0].text, "子项");
    assert!(s.prefs.dark && s.prefs.hide_completed);
}

#[test]
fn typing_into_a_mirror_updates_the_original_and_preserves_the_field() {
    let mut s = empty();
    s.doc.import_text("- 内容\n- 另外一项", None).unwrap();
    s.refresh(true);
    let original = s.rows[0].id.clone();
    s.doc.mirror_to(std::slice::from_ref(&original), None).unwrap();
    s.refresh(true);
    let mirror = s.rows.last().unwrap().id.clone();
    let mut rt = window(s, (1110., 720.));
    click(&mut rt, &edit::field(&mirror, false));
    command(&mut rt, 'a');
    commit(&mut rt, "同步编辑");
    let epoch = rt.state.layout_revision;
    commit(&mut rt, " ✓");
    for id in [&original, &mirror] {
        assert_eq!(rt.state.raw(id, false), Some("同步编辑 ✓"));
        assert_eq!(rt.state.tree[rt.state.nav_by_id[id]].title, "同步编辑 ✓");
    }
    assert_eq!(rt.state.layout_revision, epoch, "a text-only change invalidated the entire page");
    assert_eq!(rt.state.editing.as_ref(), Some(&mirror));
}

#[test]
fn folded_selection_keeps_notes_tasks_and_subtrees_in_clipboard_markdown() {
    let mut s = empty();
    s.doc.import_text("- 章节\n  - [x] 完成的事\n  - 待办\n    - 更小的步骤\n- 不选", None).unwrap();
    s.refresh(true);
    let top = s.rows[0].id.clone();
    let child = s.rows[1].id.clone();
    s.doc.set_note(&child, "保留备注").unwrap();
    let data = s.copy_branches(&[top.clone(), child]).unwrap();
    assert_eq!(data.matches("完成的事").count(), 1);
    assert!(data.contains("保留备注") && data.contains("[x]") && !data.contains("不选"), "{data}");
    s.doc.set_collapsed(&top, true).unwrap();
    s.refresh(true);
    let folded = s.copy_branches(&[top]).unwrap();
    assert!(folded.contains("更小的步骤"), "{folded}");
}

#[test]
fn returning_from_a_zoom_restores_scroll_and_level_commands_are_undoable() {
    let mut s = empty();
    let text = (0..72).map(|i| format!("- 分支 {i}\n  - 资料")).collect::<Vec<_>>().join("\n");
    s.doc.import_text(&text, None).unwrap();
    s.refresh(true);
    let mut rt = window(s, (1100., 668.));
    rt.wheel(600., 412., -418.);
    for _ in 0..30 {
        frame(&mut rt)
    }
    let scroll = rt.state.page_scroll;
    assert!(scroll > 50., "expected a scrolled page, got {scroll}");
    let row = rt
        .state
        .rows
        .iter()
        .find(|r| r.depth == 0 && rt.find(&format!("marker-{}", r.id)).is_some_and(|(_, y)| (140.0..540.).contains(&y)))
        .unwrap()
        .id
        .clone();
    click(&mut rt, &format!("marker-{row}"));
    assert_eq!(rt.state.root.as_ref(), Some(&row));
    click(&mut rt, "back");
    for _ in 0..20 {
        frame(&mut rt)
    }
    assert!((rt.state.page_scroll - scroll).abs() < 2., "old scroll {scroll}, new {}", rt.state.page_scroll);
    click(&mut rt, "show-levels");
    assert_eq!(rt.state.rows.len(), 72);
    command(&mut rt, 'z');
    assert_eq!(rt.state.rows.len(), 144);
}

#[test]
fn keyboard_zoom_keeps_the_utf16_caret_and_soft_returns_are_literal() {
    let mut rt = window(empty(), (1020., 660.));
    click(&mut rt, "add-item");
    commit(&mut rt, "第一行🗺中文");
    key(&mut rt, Key::Left);
    key(&mut rt, Key::Left);
    let row = rt.state.rows[0].id.clone();
    let active = edit::field(&row, false);
    let at = rt.state.fields[&active].focus;
    command(&mut rt, ']');
    assert_eq!(rt.state.root.as_ref(), Some(&row));
    assert_eq!(rt.state.fields[&active].focus, at);
    command(&mut rt, '[');
    assert!(rt.state.root.is_none());
    assert_eq!(rt.state.fields[&active].focus, at);
    stroke(&mut rt, Key::Enter, Mods { shift: true, ..Default::default() });
    assert_eq!(rt.state.rows.len(), 1);
    assert_eq!(rt.state.rows[0].text, "第一行🗺\n中文");
}

#[test]
fn deleting_a_mirror_leaves_the_original_and_children_intact() {
    let mut s = empty();
    s.doc.import_text("- 收集\n  - 录音\n- 另一页", None).unwrap();
    s.refresh(true);
    let original = s.rows[0].id.clone();
    let child = s.rows[1].id.clone();
    s.doc.mirror_to(std::slice::from_ref(&original), None).unwrap();
    s.refresh(true);
    let mirror = s.rows.iter().find(|r| r.is_mirror).unwrap().id.clone();
    let mut rt = window(s, (1100., 760.));
    click(&mut rt, &edit::field(&mirror, false));
    stroke(&mut rt, Key::Backspace, Mods { cmd: true, ctrl: true, shift: true, ..Default::default() });
    assert!(rt.state.doc.bullet(&mirror).is_err());
    assert_eq!(rt.state.raw(&original, false), Some("收集"));
    assert_eq!(rt.state.raw(&child, false), Some("录音"));
    assert_eq!(rt.state.rows.len(), 3);
    assert_eq!(rt.state.editing.as_deref(), Some(rt.state.rows[2].id.as_str()));
    command(&mut rt, 'z');
    assert!(rt.state.doc.bullet(&mirror).is_ok());
    assert_eq!(rt.state.raw(&child, false), Some("录音"));
    assert!(rt.state.doc.trashed().is_empty());
}

#[test]
fn enter_inside_a_mirror_keeps_the_caret_in_that_copy() {
    let mut s = empty();
    s.doc.import_text("- 笔记\n  - 原文\n- 其他", None).unwrap();
    s.refresh(true);
    let original = s.rows[0].id.clone();
    s.doc.mirror_to(std::slice::from_ref(&original), None).unwrap();
    s.refresh(true);
    let mirror = s.rows.iter().find(|r| r.is_mirror).unwrap().id.clone();
    s.doc.set_collapsed(&mirror, false).unwrap();
    s.refresh(true);
    let child = s.rows.last().unwrap().id.clone();
    assert!(child.parse::<flowie_core::NodeId>().unwrap().is_virtual());
    let mut rt = window(s, (1110., 760.));
    click(&mut rt, &edit::field(&child, false));
    key(&mut rt, Key::End);
    key(&mut rt, Key::Enter);
    assert_eq!(rt.state.editing.as_ref(), Some(&rt.state.rows.last().unwrap().id));
    commit(&mut rt, "继续写");
    assert_eq!(rt.state.rows.iter().filter(|r| r.text == "继续写").count(), 2);
    let mut s = rt.state;
    s.root = Some(mirror);
    s.settle();
    s.refresh(true);
    let mut rt = window(s, (1110., 760.));
    click(&mut rt, "add-item");
    commit(&mut rt, "在镜像页追加");
    assert_eq!(rt.state.rows.last().unwrap().text, "在镜像页追加");
}

#[test]
fn filtered_edits_cannot_join_a_hidden_row_or_lose_the_new_item() {
    let mut s = empty();
    s.doc.import_text("- 隐藏文字\n- 周末清单\n- 其他", None).unwrap();
    s.refresh(true);
    let hidden = s.rows[0].id.clone();
    let first = s.rows[1].id.clone();
    s.filter = "周末".into();
    s.refresh(true);
    let mut rt = window(s, (1100., 740.));
    click(&mut rt, &edit::field(&first, false));
    key(&mut rt, Key::Home);
    key(&mut rt, Key::Backspace);
    assert_eq!(rt.state.doc.bullet(&hidden).unwrap().text, "隐藏文字");
    assert_eq!(rt.state.raw(&first, false), Some("周末清单"));
    key(&mut rt, Key::End);
    key(&mut rt, Key::Enter);
    assert_eq!(rt.state.rows.len(), 2);
    assert_eq!(rt.state.editing.as_ref(), Some(&rt.state.rows[1].id));
    commit(&mut rt, "明早出发");
    assert_eq!(rt.state.rows[1].text, "明早出发");
    assert_eq!(rt.state.filter, "周末");
    click(&mut rt, "clear-filter");
    assert_eq!(rt.state.rows.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), ["隐藏文字", "周末清单", "明早出发", "其他"]);
}

#[test]
fn feedback_floats_expires_and_never_undoes_a_later_edit() {
    use rune::time::UNIX_EPOCH;
    for size in [(320., 510.), (1150., 780.)] {
        let mut s = empty();
        s.doc.import_text("- 记下来\n- 背景声音", None).unwrap();
        s.refresh(true);
        let first = edit::field(&s.rows[0].id, false);
        let second = edit::field(&s.rows[1].id, false);
        let mut rt = window(s, size);
        rt.set_wall_time(UNIX_EPOCH);
        click(&mut rt, &second);
        let before = rt.find(&first).unwrap();
        let shortcut = Mods { cmd: true, ctrl: true, shift: true, ..Default::default() };
        stroke(&mut rt, Key::Backspace, shortcut);
        assert_eq!(rt.find(&first), Some(before));
        let (x, y) = rt.find("undo-notice").unwrap();
        assert!(x > 0. && x < size.0 && y > 0. && y < size.1);
        click(&mut rt, "undo-notice");
        assert_eq!(rt.state.rows.len(), 2);
        click(&mut rt, &second);
        stroke(&mut rt, Key::Backspace, shortcut);
        commit(&mut rt, "新的");
        assert!(rt.find("undo-notice").is_none());
        assert!(rt.state.rows[0].text.contains("新的"));
        rt.set_wall_time(UNIX_EPOCH + std::time::Duration::from_secs(6));
        frame(&mut rt);
        assert!(rt.find("status-notice").is_none());
    }
}

#[test]
fn inline_find_previews_only_this_page_and_cancel_returns_to_the_caret() {
    let mut s = empty();
    s.doc.import_text("- 计划\n  - 早晨\n  - 沿江散步\n- 沿江骑行", None).unwrap();
    s.refresh(true);
    s.root = Some(s.rows[0].id.clone());
    s.refresh(true);
    let first = s.rows[0].id.clone();
    let mut rt = window(s, (1050., 665.));
    click(&mut rt, &edit::field(&first, false));
    key(&mut rt, Key::End);
    key(&mut rt, Key::Left);
    command(&mut rt, 'f');
    assert!(rt.find("find-query").is_some());
    commit(&mut rt, "沿江");
    assert_eq!(rt.state.rows.len(), 1);
    assert_eq!(rt.state.rows[0].text, "沿江散步");
    assert!(rt.state.back.is_empty());
    key(&mut rt, Key::Escape);
    commit(&mut rt, "上");
    assert_eq!(rt.state.raw(&first, false), Some("早上晨"));
    assert!(rt.state.filter.is_empty());
    command(&mut rt, 'f');
    commit(&mut rt, "沿江");
    key(&mut rt, Key::Enter);
    assert!(rt.state.find.is_none());
    assert_eq!(rt.state.filter, "沿江");
    assert_eq!(rt.state.back.len(), 1);
    click(&mut rt, "change-filter");
    assert!(rt.state.find.is_some(), "filter editing did not open");
    command(&mut rt, 'a');
    commit(&mut rt, "月光");
    assert_eq!(rt.state.find.as_ref().unwrap().input.text, "月光");
    assert_eq!(rt.state.filter, "月光");
    assert!(rt.state.rows.is_empty());
    click(&mut rt, "find-cancel");
    assert_eq!(rt.state.filter, "沿江");
    assert_eq!(rt.state.rows.len(), 1);
    click(&mut rt, "back");
    assert_eq!(rt.state.rows.len(), 2);
    command(&mut rt, 'k');
    assert!(rt.find("palette-query").is_some());
}
