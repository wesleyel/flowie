//! Exercise the main and draft journals through Rune events. No system
//! clipboard, global hotkey or real network is touched here.
use super::*;
use crate::tests::{Window, click, command, commit, empty, frame, key, stroke, window};
use rune::{Ime, Key, Mods};

fn editor(rt: &Window) -> &State {
    rt.state.capture.draft.as_deref().unwrap()
}

fn show(rt: &mut Window) {
    rt.update(open);
    frame(rt);
    assert!(rt.state.overlay.capture_open());
}

fn save(rt: &mut Window, open_after: bool) {
    stroke(rt, Key::Enter, Mods { cmd: true, ctrl: true, shift: open_after, ..Mods::default() });
}

fn home(rt: &mut Window) {
    click(rt, "capture-destination");
    click(rt, "capture-home");
}

#[test]
fn new_and_resumed_drafts_use_the_current_paragraph_return_setting() {
    use crate::overlays::Action;
    use flowie_doc::keys::ParagraphEnter::{Newline, Split};

    let mut s = empty();
    s.prefs.paragraph_enter = Split;
    let mut rt = window(s, (940., 740.));
    show(&mut rt);
    commit(&mut rt, "段落一");
    rt.update(|s, tx| {
        let epoch = s.capture.epoch;
        assert!(editor::run(s, epoch, Action::Kind("paragraph"), tx));
    });
    frame(&mut rt);
    key(&mut rt, Key::Enter);
    assert_eq!(editor(&rt).rows.len(), 2);
    assert_eq!(editor(&rt).rows[1].kind, "paragraph");
    commit(&mut rt, "段落二");
    key(&mut rt, Key::Escape);
    rt.update(|s, _| s.set_paragraph_enter(Newline));
    show(&mut rt);
    key(&mut rt, Key::Enter);
    assert_eq!(editor(&rt).rows.len(), 2);
    assert_eq!(editor(&rt).rows[1].text, "段落二\n");
    assert!(rt.state.doc.is_empty());
    assert!(!rt.state.doc.can_undo());
}

#[test]
fn menu_palette_and_custom_key_all_reopen_the_same_private_draft() {
    use crate::overlays::Action;
    use rune::{Chord, KeyPlatform};

    let mut rt = window(empty(), (1120., 820.));
    rt.update(|s, tx| s.open(Panel::More, tx));
    frame(&mut rt);
    click(&mut rt, "more-quick-capture");
    commit(&mut rt, "在途");
    key(&mut rt, Key::Escape);
    rt.update(|s, tx| s.open(Panel::Commands, tx));
    frame(&mut rt);
    commit(&mut rt, "快捷录入");
    click(&mut rt, "palette-cmd-quick-capture");
    assert_eq!(editor(&rt).rows[0].text, "在途");
    let mods = Mods { cmd: true, ctrl: true, shift: true, ..Mods::default() };
    stroke(&mut rt, Key::Command(' '), mods);
    assert!(!rt.state.overlay.visible());
    stroke(&mut rt, Key::Command(' '), mods);
    assert!(rt.state.overlay.capture_open());
    key(&mut rt, Key::Escape);
    rt.update(|s, _| {
        s.prefs.shortcuts.replace(Action::QuickCapture, KeyPlatform::current(), vec![Chord::parse("f8").unwrap()]).unwrap();
    });
    key(&mut rt, Key::Function(8));
    assert!(rt.state.overlay.capture_open());
    assert_eq!(editor(&rt).rows[0].text, "在途");
    key(&mut rt, Key::Function(8));
    assert!(!rt.state.overlay.visible());
    assert!(rt.state.doc.is_empty());
}

#[test]
fn cancelling_retains_the_private_outline_and_returns_to_the_original_caret() {
    let mut s = empty();
    let original = s.doc.create(None, 0, "原文").unwrap().focus.unwrap().id;
    s.refresh(true);
    let mut rt = window(s, (920., 630.));
    rt.update(|s, tx| s.focus(&original, false, Some((1, 1)), tx));
    frame(&mut rt);
    show(&mut rt);
    commit(&mut rt, "父项");
    key(&mut rt, Key::Enter);
    commit(&mut rt, "子项");
    key(&mut rt, Key::Tab);
    click(&mut rt, "capture-task");
    click(&mut rt, "capture-note");
    commit(&mut rt, "备注 🌳");
    assert_eq!(editor(&rt).rows[1].depth, 1);
    assert_eq!(editor(&rt).rows[1].kind, "todo");
    assert_eq!(editor(&rt).rows[1].note, "备注 🌳");
    let scratch = editor(&rt).rows[0].id.clone();
    home(&mut rt);
    key(&mut rt, Key::Escape);
    assert_eq!(rt.state.rows.len(), 1);
    assert_eq!(rt.state.current_focus().unwrap().start, 1);
    commit(&mut rt, "稿");
    assert_eq!(rt.state.rows[0].text, "原稿文");
    show(&mut rt);
    assert_eq!(rt.state.capture.target, CaptureTarget::Parent(ROOT));
    assert!(editor(&rt).note_mode);
    save(&mut rt, false);
    assert!(!rt.state.overlay.visible());
    assert_eq!(rt.state.rows.len(), 3);
    assert_eq!(rt.state.rows[1].text, "父项");
    assert_ne!(rt.state.rows[1].id, scratch);
    assert_eq!(rt.state.rows[2].kind, "todo");
    assert_eq!(rt.state.rows[2].note, "备注 🌳");
    assert_eq!(rt.state.current_focus().unwrap().start, 2);
    command(&mut rt, 'z');
    assert_eq!(rt.state.rows.len(), 1);
    assert_eq!(rt.state.rows[0].text, "原稿文");
    command(&mut rt, 'z');
    assert_eq!(rt.state.rows[0].text, "原文");
}

#[test]
fn today_is_resolved_on_submit_and_save_and_open_visits_the_inserted_item() {
    let mut rt = window(empty(), (375., 640.));
    show(&mut rt);
    save(&mut rt, false);
    assert!(rt.state.doc.is_empty());
    commit(&mut rt, "日记 {{date}}");
    let first = editor(&rt).rows[0].id.clone();
    save(&mut rt, true);
    let date = flowie_core::search::today();
    assert_eq!(rt.state.title(), date);
    assert_eq!(rt.state.rows[0].text, format!("日记 {date}"));
    assert_ne!(rt.state.rows[0].id, first);
    assert_eq!(rt.state.editing.as_ref(), Some(&rt.state.rows[0].id));
    show(&mut rt);
    assert!(editor(&rt).rows[0].text.is_empty());
    assert!(!editor(&rt).doc.can_undo());
    click(&mut rt, "capture-close");
    rt.update(|s, tx| s.undo(tx));
    assert!(rt.state.doc.is_empty());
}

#[test]
fn picker_keyboard_targets_by_identity_and_a_deleted_destination_requires_reselection() {
    let mut s = empty();
    let star = s.doc.create(None, 0, "项目甲").unwrap().focus.unwrap().id;
    let other = s.doc.create(None, 1, "项目乙").unwrap().focus.unwrap().id;
    s.doc.set_starred(&star, true).unwrap();
    s.refresh(true);
    let mut rt = window(s, (380., 660.));
    show(&mut rt);
    commit(&mut rt, "保留草稿");
    command(&mut rt, 'l');
    key(&mut rt, Key::End);
    key(&mut rt, Key::Enter);
    assert_eq!(rt.state.capture.target, CaptureTarget::Parent(star.parse().unwrap()));
    rt.update(|s, _| {
        s.doc.delete(&star).unwrap();
        s.doc.set_starred(&other, true).unwrap();
        s.refresh(true);
    });
    click(&mut rt, "capture-save");
    assert!(matches!(rt.state.capture.mode, Mode::Pick(_)));
    assert!(rt.state.capture.notice.is_some());
    assert_eq!(editor(&rt).rows[0].text, "保留草稿");
    assert_eq!(rt.state.rows.len(), 1);
    click(&mut rt, &format!("capture-star-{other}"));
    click(&mut rt, "capture-open");
    assert_eq!(rt.state.root.as_ref(), Some(&other));
    assert_eq!(rt.state.rows[0].text, "保留草稿");
}

#[test]
fn same_frame_preedit_then_capture_chord_keeps_the_original_text_and_selection() {
    let mut s = empty();
    let current = s.doc.create(None, 0, "甲乙丙").unwrap().focus.unwrap().id;
    s.refresh(true);
    let mut rt = window(s, (850., 640.));
    rt.update(|s, tx| s.focus(&current, false, Some((1, 2)), tx));
    frame(&mut rt);
    let field = rt.state.field_key.clone().unwrap();
    let selection = rt.state.fields[&field].range();
    assert_eq!(selection, ("甲".len(), "甲乙".len()));
    rt.ime(Ime::Preedit("ni".into(), Some((0, 2)), vec![]));
    rt.key(rune::KeyEvent { key: Key::Command(' '), mods: Mods { cmd: true, ctrl: true, shift: true, ..Mods::default() } });
    rt.frame(1. / 60.);
    assert!(!rt.state.overlay.visible());
    let edit = &rt.state.fields[&field];
    assert!(edit.is_composing());
    assert_eq!(edit.range(), selection);
    assert_eq!(edit.text, "甲乙丙");
    assert_eq!(rt.state.rows[0].text, "甲乙丙");
    commit(&mut rt, "你");
    assert_eq!(rt.state.rows[0].text, "甲你丙");
}

#[test]
fn ime_blocks_submit_clear_dismiss_and_interception_of_the_main_editor() {
    let mut s = empty();
    let current = s.doc.create(None, 0, "").unwrap().focus.unwrap().id;
    s.refresh(true);
    let mut rt = window(s, (380., 690.));
    rt.update(|s, tx| s.focus(&current, false, None, tx));
    frame(&mut rt);
    rt.ime(Ime::Preedit("ni".into(), None, vec![]));
    // ime() queues an input event; update() runs immediately. Deliver the
    // preedit before simulating an external request for the capture surface.
    frame(&mut rt);
    assert!(rt.state.fields.values().any(TextEdit::is_composing));
    rt.update(open);
    assert!(!rt.state.overlay.visible());
    assert!(rt.state.fields.values().any(TextEdit::is_composing));
    commit(&mut rt, "你");
    show(&mut rt);
    commit(&mut rt, "中文");
    rt.ime(Ime::Preedit("hao".into(), Some((0, 3)), vec![]));
    frame(&mut rt);
    rt.update(|s, tx| {
        let epoch = s.capture.epoch;
        submit(s, epoch, true, tx);
        clear(s, epoch, tx);
        pick(s, epoch, tx);
        dismiss(s, tx);
    });
    assert!(rt.state.overlay.capture_open() && rt.state.capture.composing());
    assert!(rt.state.capture.mode == Mode::Write);
    assert_eq!(rt.state.rows.len(), 1);
    commit(&mut rt, "好");
    assert_eq!(editor(&rt).rows[0].text, "中文好");
    click(&mut rt, "capture-clear");
    key(&mut rt, Key::Escape);
    assert_eq!(editor(&rt).rows[0].text, "中文好");
    click(&mut rt, "capture-clear");
    click(&mut rt, "capture-confirm-clear");
    assert!(editor(&rt).rows[0].text.is_empty());
    assert!(!editor(&rt).doc.can_undo());
    assert_eq!(rt.state.rows[0].text, "你");
}

#[test]
fn a_stale_button_or_workspace_cannot_replay_a_draft() {
    let mut s = empty();
    let mut tx = Tx::default();
    open(&mut s, &mut tx);
    let stale = s.capture.epoch;
    let draft = s.capture.draft.as_deref_mut().unwrap();
    let id = draft.rows[0].id.clone();
    draft.doc.set_text(&id, "private").unwrap();
    draft.refresh(true);
    dismiss(&mut s, &mut tx);
    open(&mut s, &mut tx);
    submit(&mut s, stale, false, &mut tx);
    assert!(s.doc.is_empty());
    let current = s.capture.epoch;
    s.doc = Outline::in_memory();
    submit(&mut s, current, true, &mut tx);
    assert!(s.doc.is_empty());
    dismiss(&mut s, &mut tx);
    open(&mut s, &mut tx);
    assert!(!s.capture.has_items());
    assert_eq!(s.capture.target, CaptureTarget::TodayJournal);
}

#[test]
fn retrying_an_already_recorded_capture_never_appends_a_duplicate() {
    let mut rt = window(empty(), (420., 650.));
    show(&mut rt);
    home(&mut rt);
    commit(&mut rt, "保存重试");
    rt.update(|s, _| {
        let items = items(s);
        s.capture.recorded = s.doc.ws.capture_into(s.capture.target, &items).unwrap();
        s.refresh(true);
    });
    frame(&mut rt);
    click(&mut rt, "capture-save");
    assert_eq!(rt.state.rows.len(), 1);
    assert_eq!(rt.state.rows[0].text, "保存重试");
    assert!(rt.state.capture.draft.is_none());
}

#[cfg(not(target_family = "wasm"))]
#[test]
fn pasted_screenshot_and_caption_belong_to_the_draft_until_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("capture.sqlite");
    let s = State::new(Default::default(), Outline::open(&path).unwrap(), false);
    let mut rt = window(s, (800., 690.));
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    show(&mut rt);
    let image = rune::ClipboardImage::from_rgba(1, 1, &[14, 92, 61, 255]).unwrap();
    clipboard.set_content(rune::ClipboardContent::new("").with_image(image.clone()));
    command(&mut rt, 'v');
    assert_eq!(editor(&rt).rows[0].kind, "image");
    commit(&mut rt, "说明");
    key(&mut rt, Key::Escape);
    assert!(rt.state.doc.ws.blobs.is_empty());
    assert!(rt.state.doc.is_empty());
    show(&mut rt);
    home(&mut rt);
    click(&mut rt, "capture-save");
    assert_eq!(rt.state.rows[0].text, "说明");
    let stored = rt.state.rows[0].image.as_ref().unwrap().path.as_ref().unwrap();
    assert_eq!(std::fs::read(stored).unwrap(), image.png());
    assert_eq!(rt.state.doc.ws.blobs.len(), 1);
    rt.update(|s, tx| s.undo(tx));
    assert!(rt.state.doc.is_empty());
    rt.update(|s, tx| s.redo(tx));
    assert_eq!(rt.state.rows[0].kind, "image");
    assert_eq!(rt.state.rows[0].text, "说明");
}

#[test]
fn scratch_undo_and_paste_are_isolated_and_a_live_empty_editor_survives_save() {
    let mut s = empty();
    let existing = s.doc.create(None, 0, "").unwrap().focus.unwrap().id;
    s.refresh(true);
    let mut rt = window(s, (850., 670.));
    rt.update(|s, tx| s.focus(&existing, false, None, tx));
    frame(&mut rt);
    show(&mut rt);
    let clipboard = rune::clipboard::memory();
    rt.use_clipboard(&clipboard);
    clipboard.set_content(rune::ClipboardContent::new("- 计划\n  - [ ] 任务"));
    command(&mut rt, 'v');
    assert_eq!(editor(&rt).rows.len(), 2);
    assert_eq!(editor(&rt).rows[1].kind, "todo");
    command(&mut rt, 'z');
    assert!(!rt.state.capture.has_items());
    assert_eq!(rt.state.rows.len(), 1);
    click(&mut rt, "capture-redo");
    home(&mut rt);
    click(&mut rt, "capture-save");
    assert_eq!(rt.state.rows[0].id, existing);
    assert_eq!(rt.state.rows[1].text, "计划");
    assert_eq!(rt.state.rows[2].text, "任务");
    assert_eq!(rt.state.rows[2].depth, 1);
    assert_eq!(rt.state.editing.as_ref(), Some(&existing));
}

#[test]
fn small_windows_keep_the_editor_and_both_commit_actions_above_the_keyboard() {
    for (w, h, inset, zh) in [(280., 410., 200., false), (320., 250., 54., true)] {
        let mut s = empty();
        s.prefs.zh = zh;
        let mut rt = window(s, (w, h));
        show(&mut rt);
        commit(&mut rt, "摘要");
        rt.set_keyboard_inset(inset);
        frame(&mut rt);
        rt.settle_all();
        frame(&mut rt);
        let rect = |key: &str| rt.elements().into_iter().find(|e| !e.exiting && e.key.as_deref() == Some(key)).unwrap().rect;
        let [_, y, _, height] = rect("capture-scroll");
        assert!(height >= 26., "{y} + {height}");
        let mut right = 0.;
        for key in ["capture-outdent", "capture-indent", "capture-task", "capture-note", "capture-open", "capture-save"] {
            let [x, top, width, size] = rect(key);
            assert!(x >= right - 1. && x + width <= w + 1. && width >= 28. && size >= 43., "{key} {x} {width} {size}");
            assert!(top >= y + height - 1. && top + size <= h - inset + 1., "{key} {top} + {size}");
            right = x + width;
        }
        click(&mut rt, "capture-save");
        assert!(!rt.state.overlay.visible());
    }
}
