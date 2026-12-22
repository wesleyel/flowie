//! Real Rune paste dispatch and app-private image storage. No system clipboard.
use super::*;
use crate::tests::{Window, command, frame, key, stroke, window};
use rune::{ClipboardContent, ClipboardImage, Ime, Key, Mods};

fn shot(red: u8) -> ClipboardImage {
    ClipboardImage::from_rgba(1, 1, &[red, 21, 54, 255]).unwrap()
}

fn notebook(dir: &Path, text: &str) -> State {
    let mut doc = flowie_doc::api::Outline::open(&dir.join("photos.sqlite")).unwrap();
    doc.create(None, 0, "前").unwrap();
    let middle = doc.create(None, 1, text).unwrap().focus.unwrap().id;
    doc.set_note(&middle, "原备注").unwrap();
    doc.create(Some(&middle), 0, "子项").unwrap();
    doc.create(None, 2, "后").unwrap();
    State::new(Default::default(), doc, false)
}

fn focus(rt: &mut Window, id: &str, note: bool, at: u32) {
    rt.update(|s, tx| s.focus(id, note, Some((at, at)), tx));
    frame(rt);
}

fn check_image(s: &State, index: usize, image: &ClipboardImage) {
    let stored = s.rows[index].image.as_ref().unwrap().path.as_ref().unwrap();
    assert_eq!(std::fs::read(stored).unwrap(), image.png());
}

#[test]
fn command_v_in_a_nonempty_row_preserves_its_branch_and_undo_caret() {
    let dir = tempfile::tempdir().unwrap();
    let mut rt = window(notebook(dir.path(), "甲🌲乙"), (920., 650.));
    let before = rt.state.rows.clone();
    let id = &before[1].id;
    focus(&mut rt, id, false, 3);
    let image = shot(30);
    let clip = rune::clipboard::memory();
    rt.use_clipboard(&clip);
    clip.set_content(ClipboardContent::new("alt text").with_image(image.clone()));
    command(&mut rt, 'v');
    assert_eq!(rt.state.rows.len(), 5, "{:?}", rt.state.error);
    assert_eq!(&rt.state.rows[1].id, id);
    assert_eq!(rt.state.rows[1].text, "甲🌲乙");
    assert_eq!(rt.state.rows[1].note, "原备注");
    assert_eq!(rt.state.rows[2].id, before[2].id);
    assert_eq!(rt.state.rows[2].depth, 1);
    check_image(&rt.state, 3, &image);
    assert_eq!(rt.state.rows[4].text, "后");
    assert_eq!(rt.state.editing.as_ref(), Some(&rt.state.rows[3].id));
    command(&mut rt, 'z');
    assert_eq!(rt.state.rows, before);
    let at = rt.state.current_focus().unwrap();
    assert_eq!((&at.id, at.start, at.end), (id, 3, 3));
    command(&mut rt, 'y');
    check_image(&rt.state, 3, &image);
}

#[test]
fn pasted_files_reuse_an_empty_bullet_and_keep_one_undo_step_for_the_batch() {
    let dir = tempfile::tempdir().unwrap();
    let mut rt = window(notebook(dir.path(), ""), (420., 710.));
    let before = rt.state.rows.clone();
    let id = &before[1].id;
    focus(&mut rt, id, false, 0);
    let a = shot(100);
    let b = shot(201);
    let one = dir.path().join("z 第一.PNG");
    let two = dir.path().join("a 第二.png");
    std::fs::write(&one, a.png()).unwrap();
    std::fs::write(&two, b.png()).unwrap();
    rt.paste_content(ClipboardContent::default().with_files([one, two]).with_image(a.clone()));
    frame(&mut rt);
    assert_eq!(rt.state.rows.len(), 5, "{:?}", rt.state.error);
    assert_eq!(&rt.state.rows[1].id, id);
    assert_eq!(rt.state.rows[1].note, "原备注");
    check_image(&rt.state, 1, &a);
    assert_eq!(rt.state.rows[2].id, before[2].id);
    check_image(&rt.state, 3, &b);
    assert_eq!(rt.state.rows[4].id, before[3].id);
    command(&mut rt, 'z');
    assert_eq!(rt.state.rows, before);
    assert_eq!(rt.state.editing.as_ref(), Some(id));
}

#[test]
fn picker_keeps_an_existing_picture_caption_and_nonstandard_blank_rows() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = notebook(dir.path(), "");
    let mut tx = Tx::default();
    let id = s.rows[1].id.clone();
    let incoming = |color| vec![FileHandle::from_bytes("photo.png", shot(color).png())];
    for kind in ["code", "todo", "h2", "bullet"] {
        s.doc.set_kind(&id, kind).unwrap();
        s.doc.set_template(&id, kind == "bullet").unwrap();
        s.refresh(true);
        s.focus(&id, false, None, &mut tx);
        s.receive_files(incoming(30), &mut tx);
        assert!(s.rows[1].image.is_none(), "{kind}");
        check_image(&s, 3, &shot(30));
        s.undo(&mut tx);
        assert_eq!(s.rows.len(), 4);
    }
    s.doc.set_template(&id, false).unwrap();
    s.focus(&id, false, None, &mut tx);
    s.receive_files(incoming(40), &mut tx);
    check_image(&s, 1, &shot(40));
    s.doc.set_text(&id, "图注").unwrap();
    s.refresh(true);
    s.focus(&id, false, None, &mut tx);
    s.receive_files(incoming(50), &mut tx);
    check_image(&s, 1, &shot(40));
    assert_eq!(s.rows[1].text, "图注");
    assert_eq!(s.rows[1].note, "原备注");
    check_image(&s, 3, &shot(50));
    s.undo(&mut tx);
    assert_eq!(s.rows.len(), 4);
    check_image(&s, 1, &shot(40));
}

#[test]
fn reversed_selection_inserts_after_its_bottom_row_and_late_pastes_are_ignored() {
    let dir = tempfile::tempdir().unwrap();
    let mut rt = window(notebook(dir.path(), "中"), (950., 700.));
    let before = rt.state.rows.clone();
    focus(&mut rt, &before[3].id, false, 0);
    stroke(&mut rt, Key::Up, Mods::SHIFT);
    assert_eq!(rt.state.selected.len(), 2);
    let content = ClipboardContent::default().with_image(shot(102));
    command(&mut rt, 'v');
    let request = rt.take_clipboard_read_requests();
    assert_eq!(request.len(), 1);
    key(&mut rt, Key::Up);
    assert!(rt.complete_clipboard_read(request[0].id, content.clone()));
    frame(&mut rt);
    assert_eq!(rt.state.rows, before);
    focus(&mut rt, &before[3].id, false, 0);
    stroke(&mut rt, Key::Up, Mods::SHIFT);
    command(&mut rt, 'v');
    let request = rt.take_clipboard_read_requests();
    assert_eq!(request.len(), 1);
    assert!(rt.complete_clipboard_read(request[0].id, content));
    frame(&mut rt);
    assert_eq!(rt.state.rows.len(), 5);
    check_image(&rt.state, 4, &shot(102));
    assert!(rt.state.selected.is_empty());
    command(&mut rt, 'z');
    assert_eq!(rt.state.rows, before);
}

#[test]
fn image_paste_does_not_steal_notes_text_or_composition() {
    let dir = tempfile::tempdir().unwrap();
    let mut rt = window(notebook(dir.path(), "标题"), (900., 650.));
    let id = rt.state.rows[1].id.clone();
    focus(&mut rt, &id, true, 3);
    rt.paste_content(ClipboardContent::new("注").with_image(shot(3)));
    frame(&mut rt);
    assert_eq!(rt.state.rows[1].note, "原备注注");
    rt.paste_content(ClipboardContent::default().with_image(shot(5)));
    frame(&mut rt);
    assert_eq!(rt.state.rows[1].note, "原备注注");
    check_image(&rt.state, 3, &shot(5));
    command(&mut rt, 'z');
    assert!(rt.state.note_mode);
    assert_eq!(rt.state.current_focus().unwrap().start, 4);
    focus(&mut rt, &id, false, 2);
    rt.paste_content(ClipboardContent::new("photo.png"));
    frame(&mut rt);
    assert_eq!(rt.state.rows[1].text, "标题photo.png");
    let target = Target::new(&mut rt.state, false);
    key(&mut rt, Key::Left);
    assert!(!target.still_current(&mut rt.state));
    rt.ime(Ime::Preedit("ni".into(), None, vec![]));
    frame(&mut rt);
    let content = ClipboardContent::default().with_image(shot(21));
    rt.update(|s, tx| assert!(!s.paste_field(&content, tx)));
    assert!(rt.state.fields[rt.state.field_key.as_ref().unwrap()].is_composing());
    assert_eq!(rt.state.rows.len(), 4);
    assert!(rt.state.rows.iter().all(|r| r.image.is_none()));
}

#[test]
fn cancelled_or_moved_picker_never_attaches_to_a_later_editor() {
    let dir = tempfile::tempdir().unwrap();
    let mut rt = window(notebook(dir.path(), "正文"), (920., 650.));
    let before = rt.state.rows.clone();
    focus(&mut rt, &before[1].id, false, 1);
    rt.update(|s, tx| s.pick_images(tx));
    rt.resolve_file_dialog_handles(None).unwrap();
    frame(&mut rt);
    assert_eq!(rt.state.rows, before);
    rt.update(|s, tx| s.pick_images(tx));
    focus(&mut rt, &before[3].id, false, 1);
    rt.resolve_file_dialog_handles(Some(vec![FileHandle::from_bytes("image.png", shot(99).png())])).unwrap();
    frame(&mut rt);
    assert_eq!(rt.state.rows, before);
    assert_eq!(rt.state.editing.as_ref(), Some(&before[3].id));
    rt.update(|s, tx| s.pick_images(tx));
    let image = FileHandle::from_bytes("camera", shot(55).png()).with_mime("image/png");
    rt.resolve_file_dialog_handles(Some(vec![image])).unwrap();
    frame(&mut rt);
    check_image(&rt.state, 4, &shot(55));
    command(&mut rt, 'z');
    assert_eq!(rt.state.rows, before);
    rt.update(|s, tx| s.pick_images(tx));
    rt.resolve_file_dialog_handles(Some(vec![FileHandle::from_bytes("not-an-image.md", b"- unrelated")])).unwrap();
    frame(&mut rt);
    assert!(rt.state.error.is_some());
    assert_eq!(rt.state.rows, before);
}

#[test]
fn paste_menu_without_an_editor_handles_images_and_selected_text_once() {
    let dir = tempfile::tempdir().unwrap();
    let mut rt = window(notebook(dir.path(), "正文"), (920., 650.));
    let before = rt.state.rows.clone();
    rt.paste_content(ClipboardContent::default().with_image(shot(42)));
    frame(&mut rt);
    assert_eq!(rt.state.rows.len(), 5);
    check_image(&rt.state, 4, &shot(42));
    command(&mut rt, 'z');
    focus(&mut rt, &before[0].id, false, 0);
    stroke(&mut rt, Key::Down, Mods::SHIFT);
    rt.paste_content(ClipboardContent::new("- 粘贴一\n- 粘贴二"));
    frame(&mut rt);
    assert_eq!(rt.state.rows.len(), 6);
    assert_eq!(rt.state.rows.iter().filter(|r| r.text.starts_with("粘贴")).count(), 2);
    command(&mut rt, 'z');
    assert_eq!(rt.state.rows, before);
}
