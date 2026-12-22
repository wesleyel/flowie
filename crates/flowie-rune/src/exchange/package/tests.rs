//! Exercise real .flowie bytes, SQLite merge bases, and Rune modal events
//! against disposable workspaces.
use super::*;
use crate::tests::{click, commit, frame, key, window};
use flowie_doc::api::Outline;
use rune::{FileHandle, Key};
use std::path::Path;

fn receiver(dir: &Path) -> State {
    State::new(Default::default(), Outline::open(&dir.join("receiver.sqlite")).unwrap(), false)
}

fn add(doc: &mut Outline, parent: Option<&str>, title: &str) -> String {
    doc.create(parent, u32::MAX, title).unwrap().focus.unwrap().id
}

fn file(doc: &Outline, root: &str) -> FileHandle {
    let pkg = doc.export_package_with(Some(root), true, true, "Alice", |_| None).unwrap();
    FileHandle::from_bytes("shared.flowie", pkg.to_bytes())
}

fn review(s: &mut State, file: FileHandle, tx: &mut Tx) {
    s.receive_files(vec![file], tx);
    assert!(s.overlay.package.is_some(), "{:?}", s.error);
}

#[test]
fn inspection_and_escape_leave_the_page_and_its_undo_history_intact() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = receiver(dir.path());
    let existing = add(&mut s.doc, None, "原稿");
    s.refresh(true);
    let mut source = Outline::in_memory();
    let root = add(&mut source, None, "来稿");
    let mut rt = window(s, (390., 670.));
    rt.update(|s, tx| s.focus(&existing, false, Some((1, 1)), tx));
    frame(&mut rt);
    rt.update(|s, tx| review(s, file(&source, &root), tx));
    frame(&mut rt);
    assert!(rt.find("package-confirm").is_some());
    assert!(rt.find("package-copy").is_none());
    assert_eq!(rt.state.rows.len(), 1);
    key(&mut rt, Key::Escape);
    assert!(!rt.state.overlay.visible());
    assert!(rt.state.doc.ws.imports.is_empty());
    assert_eq!(rt.state.current_focus().unwrap().start, 1);
    rt.update(|s, tx| s.undo(tx));
    assert!(rt.state.rows.is_empty());
}

#[test]
fn narrow_sheet_chooses_parent_and_resets_completion_only_on_the_imported_rows() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = receiver(dir.path());
    let destination = add(&mut s.doc, None, "目标页面");
    s.refresh(true);
    let mut source = Outline::in_memory();
    let root = add(&mut source, None, "共享");
    let child = add(&mut source, Some(&root), "完成");
    source.set_completed(&child, true).unwrap();
    let mut rt = window(s, (375., 710.));
    rt.update(|s, tx| review(s, file(&source, &root), tx));
    frame(&mut rt);
    click(&mut rt, "package-parent");
    commit(&mut rt, "目标");
    key(&mut rt, Key::Enter);
    assert_eq!(rt.state.overlay.package.as_ref().unwrap().parent.as_ref(), Some(&destination));
    click(&mut rt, "package-completion");
    click(&mut rt, "package-confirm");
    assert!(!rt.state.overlay.visible());
    assert_eq!(rt.state.root.as_ref(), Some(&destination));
    assert_eq!(rt.state.rows.len(), 2);
    assert!(!rt.state.doc.bullet(&child).unwrap().completed);
    assert!(source.bullet(&child).unwrap().completed);
    rt.update(|s, tx| s.undo(tx));
    assert!(rt.state.doc.bullet(&root).is_err());
    assert!(rt.state.doc.bullet(&destination).is_ok());
}

#[test]
fn unchanged_package_requires_an_explicit_copy_and_undo_preserves_the_original() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = receiver(dir.path());
    let mut source = Outline::in_memory();
    let root = add(&mut source, None, "Notebook");
    add(&mut source, Some(&root), "Original");
    let input = file(&source, &root);
    let mut tx = Tx::default();
    review(&mut s, input.clone(), &mut tx);
    confirm(&mut s, Action::Import, &mut tx);
    let before = s.rows.clone();
    review(&mut s, input, &mut tx);
    let info = &s.overlay.package.as_ref().unwrap().inspection;
    assert!(info.already_imported && info.update.is_none());
    confirm(&mut s, Action::Import, &mut tx);
    confirm(&mut s, Action::Update, &mut tx);
    assert!(s.overlay.visible());
    assert_eq!(s.rows, before);
    confirm(&mut s, Action::Copy, &mut tx);
    assert_eq!(s.rows.len(), 4);
    assert_ne!(s.rows[0].id, s.rows[2].id);
    assert_ne!(s.rows[1].id, s.rows[3].id);
    assert_eq!(s.doc.ws.imports.len(), 2);
    s.undo(&mut tx);
    assert_eq!(s.rows, before);
    assert_eq!(s.doc.ws.imports.len(), 1);
}

#[test]
fn update_resolves_each_conflict_keeps_local_deletions_and_restores_the_baseline_on_undo() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = receiver(dir.path());
    let mut tx = Tx::default();
    let mut source = Outline::in_memory();
    let root = add(&mut source, None, "Notebook");
    let local = add(&mut source, Some(&root), "One");
    let incoming = add(&mut source, Some(&root), "Two");
    let clean = add(&mut source, Some(&root), "Three");
    let deleted = add(&mut source, Some(&root), "Four");
    let gone = add(&mut source, Some(&root), "Five");
    review(&mut s, file(&source, &root), &mut tx);
    confirm(&mut s, Action::Import, &mut tx);
    s.settle();
    s.doc.set_text(&local, "Local A").unwrap();
    s.doc.set_text(&incoming, "Local B").unwrap();
    s.doc.delete(&deleted).unwrap();
    s.refresh(true);
    let before = s.rows.clone();
    source.set_text(&local, "Remote A").unwrap();
    source.set_text(&incoming, "Remote B").unwrap();
    source.set_text(&clean, "Clean change").unwrap();
    source.delete(&gone).unwrap();
    let extra = add(&mut source, Some(&root), "Added");
    let input = file(&source, &root);
    let mut rt = window(s, (1080., 950.));
    rt.update(|s, tx| review(s, input.clone(), tx));
    frame(&mut rt);
    let info = rt.state.overlay.package.as_ref().unwrap().inspection.clone();
    let plan = info.update.as_ref().unwrap();
    assert_eq!((plan.changed, plan.added, plan.removed, plan.deleted_here, plan.conflicts.len()), (1, 1, 1, 1, 2));
    let index = plan.conflicts.iter().position(|item| item.id == incoming).unwrap();
    assert!(rt.find("package-copy").is_some());
    click(&mut rt, &format!("package-theirs-{index}"));
    click(&mut rt, "package-confirm");
    assert_eq!(rt.state.doc.bullet(&local).unwrap().text, "Local A");
    assert_eq!(rt.state.doc.bullet(&incoming).unwrap().text, "Remote B");
    assert_eq!(rt.state.doc.bullet(&clean).unwrap().text, "Clean change");
    assert!(rt.state.doc.bullet(&deleted).is_err());
    assert!(rt.state.doc.bullet(&gone).is_err());
    assert!(rt.state.doc.bullet(&extra).is_ok());
    assert_eq!(rt.state.doc.ws.imports.len(), 1);
    rt.update(|s, tx| s.undo(tx));
    assert_eq!(rt.state.rows, before);
    rt.update(|s, tx| review(s, input, tx));
    assert_eq!(rt.state.overlay.package.as_ref().unwrap().inspection, info);
}

#[test]
fn new_revision_invalidates_choices_before_and_during_an_update() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = receiver(dir.path());
    let mut tx = Tx::default();
    let mut source = Outline::in_memory();
    let root = add(&mut source, None, "Shared");
    review(&mut s, file(&source, &root), &mut tx);
    confirm(&mut s, Action::Import, &mut tx);
    s.settle();
    s.doc.set_text(&root, "Mine").unwrap();
    s.refresh(true);
    source.set_text(&root, "Incoming").unwrap();
    review(&mut s, file(&source, &root), &mut tx);
    s.overlay.package.as_mut().unwrap().take_theirs.insert(root.clone());
    s.doc.set_text(&root, "Later").unwrap();
    s.refresh(true);
    confirm(&mut s, Action::Update, &mut tx);
    let r = s.overlay.package.as_mut().unwrap();
    assert!(r.take_theirs.is_empty() && r.message.is_some());
    assert_eq!(r.inspection.update.as_ref().unwrap().conflicts[0].mine, "Later");
    r.take_theirs.insert(root.clone());
    let delayed = start(&mut s, Action::Update, &mut tx).unwrap();
    assert!(start(&mut s, Action::Copy, &mut tx).is_none());
    s.doc.set_text(&root, "Newest").unwrap();
    s.refresh(true);
    finish(&mut s, delayed, Ok(Vec::new()), &mut tx);
    let r = s.overlay.package.as_ref().unwrap();
    assert!(!r.busy() && r.take_theirs.is_empty() && r.message.is_some());
    assert_eq!(s.doc.bullet(&root).unwrap().text, "Newest");
    confirm(&mut s, Action::Update, &mut tx);
    assert!(!s.overlay.visible());
    assert_eq!(s.doc.bullet(&root).unwrap().text, "Newest");
    review(&mut s, file(&source, &root), &mut tx);
    assert!(s.overlay.package.as_ref().unwrap().inspection.update.is_none());
}

#[test]
fn a_cancelled_or_failed_write_never_commits_the_old_or_next_package() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = receiver(dir.path());
    let mut tx = Tx::default();
    let mut source = Outline::in_memory();
    let first = add(&mut source, None, "First");
    let second = add(&mut source, None, "Second");
    review(&mut s, file(&source, &first), &mut tx);
    let old = start(&mut s, Action::Import, &mut tx).unwrap();
    s.close_panel(&mut tx);
    review(&mut s, file(&source, &second), &mut tx);
    let current = start(&mut s, Action::Import, &mut tx).unwrap();
    finish(&mut s, old, Ok(Vec::new()), &mut tx);
    assert!(s.rows.is_empty() && s.overlay.package.as_ref().unwrap().busy());
    finish(&mut s, current, Err("storage full".into()), &mut tx);
    let review = s.overlay.package.as_ref().unwrap();
    assert!(s.rows.is_empty() && !review.busy());
    assert_eq!(review.message.as_deref(), Some("storage full"));
    confirm(&mut s, Action::Import, &mut tx);
    assert!(s.doc.bullet(&first).is_err());
    assert_eq!(s.rows[0].id, second);
    assert_eq!(s.doc.ws.imports.len(), 1);
}

#[test]
fn cancel_does_not_persist_attachments_and_verified_updates_survive_reload() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = receiver(dir.path());
    let mut tx = Tx::default();
    let mut source = Outline::in_memory();
    let root = add(&mut source, None, "Shared");
    review(&mut s, file(&source, &root), &mut tx);
    confirm(&mut s, Action::Import, &mut tx);
    let caption = add(&mut source, Some(&root), "Picture");
    let bytes = rune::encode_png_rgba8(1, 1, &[21, 42, 63, 255]).unwrap();
    let info = flowie_core::images::info(&bytes).unwrap();
    source.insert_stored_images(vec![info.clone()], Some(&caption), None).unwrap();
    let package = source.export_package_with(Some(&root), true, true, "Alice", |_| Some(bytes.clone())).unwrap();
    let file = FileHandle::from_bytes("v2.flowie", package.to_bytes());
    review(&mut s, file.clone(), &mut tx);
    s.close_panel(&mut tx);
    assert!(!s.doc.ws.image_dir.as_ref().unwrap().has(&info.name));
    assert!(s.doc.bullet(&caption).is_err());
    assert!(s.doc.update_stored_package(&package, &[], Vec::new()).is_err());
    let mut corrupt = info.clone();
    corrupt.width += 1;
    assert!(s.doc.update_stored_package(&package, &[], vec![corrupt]).is_err());
    assert!(s.doc.bullet(&caption).is_err());
    review(&mut s, file, &mut tx);
    confirm(&mut s, Action::Update, &mut tx);
    assert!(s.doc.ws.image_dir.as_ref().unwrap().has(&info.name));
    assert_eq!(s.rows[1].text, "Picture");
    s.doc.flush().unwrap();
    drop(s);
    let s = receiver(dir.path());
    assert_eq!(s.doc.bullet(&caption).unwrap().text, "Picture");
    let check = s.doc.inspect_package(&package).unwrap();
    assert!(check.already_imported && check.update.is_none());
}

#[test]
fn late_package_results_cannot_interrupt_a_new_composition_or_a_closed_workspace() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = receiver(dir.path());
    let mut tx = Tx::default();
    let existing = add(&mut s.doc, None, "当前");
    s.refresh(true);
    s.focus(&existing, false, None, &mut tx);
    let mut source = Outline::in_memory();
    let root = add(&mut source, None, "Shared");
    let input = file(&source, &root);
    review(&mut s, input.clone(), &mut tx);
    let pending = start(&mut s, Action::Import, &mut tx).unwrap();
    let key = s.field_key.clone().unwrap();
    s.fields.get_mut(&key).unwrap().ime(&rune::Ime::Preedit("ni".into(), None, vec![]));
    finish(&mut s, pending, Ok(Vec::new()), &mut tx);
    assert!(s.fields[&key].is_composing());
    assert_eq!(s.rows.len(), 1);
    assert!(!s.overlay.visible());
    s.fields.get_mut(&key).unwrap().ime(&rune::Ime::Preedit(String::new(), None, vec![]));
    review(&mut s, input, &mut tx);
    let pending = start(&mut s, Action::Import, &mut tx).unwrap();
    s.shutdown();
    assert!(!pending.active());
    finish(&mut s, pending, Ok(Vec::new()), &mut tx);
    assert!(s.doc.ws.imports.is_empty());
    assert_eq!(s.rows.len(), 1);
}

#[test]
fn archive_diagnostics_do_not_trust_image_counts_or_let_a_bad_update_replace_a_picture() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = receiver(dir.path());
    let mut tx = Tx::default();
    let mut source = Outline::in_memory();
    let root = add(&mut source, None, "Picture");
    let bytes = rune::encode_png_rgba8(1, 1, &[21, 42, 63, 255]).unwrap();
    let info = flowie_core::images::info(&bytes).unwrap();
    source.insert_stored_images(vec![info.clone()], Some(&root), None).unwrap();
    let mut package = source.export_package_with(Some(&root), true, true, "Alice", |_| Some(bytes.clone())).unwrap();
    package.manifest.stats.images = 99;
    review(&mut s, FileHandle::from_bytes("complete.flowie", package.to_bytes()), &mut tx);
    assert!(!s.overlay.package.as_ref().unwrap().missing_images);
    confirm(&mut s, Action::Import, &mut tx);
    let original = s.rows.clone();
    assert!(original[0].image.is_some());
    package.manifest.stats.images = 0;
    for replacement in [None, Some(rune::encode_png_rgba8(1, 1, &[99, 99, 99, 255]).unwrap())] {
        package.images.clear();
        if let Some(other) = replacement {
            package.images.insert(info.name.clone(), other);
        }
        let incoming = package.to_bytes();
        let legacy = Package::read(&incoming).unwrap();
        let (diagnosed, missing) = Package::read_with_image_status(&incoming).unwrap();
        assert!(missing && legacy.images.is_empty());
        assert_eq!(legacy, diagnosed);
        review(&mut s, FileHandle::from_bytes("incomplete.flowie", incoming), &mut tx);
        let review = s.overlay.package.as_ref().unwrap();
        assert!(review.inspection.update.is_some());
        assert!(review.missing_images && review.allows(Action::Copy));
        assert!(!review.allows(Action::Update));
        confirm(&mut s, Action::Update, &mut tx);
        assert!(s.overlay.visible());
        assert_eq!(s.rows, original);
        confirm(&mut s, Action::Copy, &mut tx);
        assert!(s.rows[0].image.is_some() && s.rows[1].image.is_none());
        s.undo(&mut tx);
        assert_eq!(s.rows, original);
    }
}

#[test]
fn original_history_and_merge_base_survive_import_undo_redo_copy_undo_and_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = receiver(dir.path());
    let mut tx = Tx::default();
    let existing = add(&mut s.doc, None, "Before import");
    s.refresh(true);
    let mut source = Outline::in_memory();
    let root = add(&mut source, None, "Version 1");
    let first = file(&source, &root);
    review(&mut s, first.clone(), &mut tx);
    confirm(&mut s, Action::Import, &mut tx);
    s.undo(&mut tx);
    assert!(s.doc.bullet(&root).is_err() && s.doc.bullet(&existing).is_ok());
    assert!(s.doc.ws.imports.is_empty());
    review(&mut s, first.clone(), &mut tx);
    assert!(s.overlay.package.as_ref().unwrap().allows(Action::Import));
    s.close_panel(&mut tx);
    s.undo(&mut tx);
    assert!(s.rows.is_empty());
    s.redo(&mut tx);
    assert_eq!(s.rows[0].id, existing);
    s.redo(&mut tx);
    assert_eq!(s.rows[1].id, root);
    review(&mut s, first, &mut tx);
    confirm(&mut s, Action::Copy, &mut tx);
    assert_eq!(s.doc.ws.imports.len(), 2);
    s.undo(&mut tx);
    s.doc.flush().unwrap();
    drop(s);

    let mut s = receiver(dir.path());
    assert_eq!(s.doc.ws.imports.len(), 1);
    assert_eq!(s.rows.len(), 2);
    s.doc.set_text(&root, "My revision").unwrap();
    s.refresh(true);
    source.set_text(&root, "Version 2").unwrap();
    let second = file(&source, &root);
    review(&mut s, second.clone(), &mut tx);
    let inspection = s.overlay.package.as_ref().unwrap().inspection.clone();
    assert_eq!(inspection.update.as_ref().unwrap().conflicts[0].id, root);
    // Keeping all local conflicts advances the merge base without changing
    // any visible rows. It must still be a distinct, reversible operation.
    confirm(&mut s, Action::Update, &mut tx);
    assert_eq!(s.doc.bullet(&root).unwrap().text, "My revision");
    review(&mut s, second.clone(), &mut tx);
    assert!(s.overlay.package.as_ref().unwrap().inspection.update.is_none());
    s.close_panel(&mut tx);
    s.undo(&mut tx);
    assert_eq!(s.doc.bullet(&root).unwrap().text, "My revision");
    review(&mut s, second, &mut tx);
    assert_eq!(s.overlay.package.as_ref().unwrap().inspection, inspection);
    s.overlay.package.as_mut().unwrap().take_theirs.insert(root.clone());
    confirm(&mut s, Action::Update, &mut tx);
    assert_eq!(s.doc.bullet(&root).unwrap().text, "Version 2");
    s.undo(&mut tx);
    assert_eq!(s.doc.bullet(&root).unwrap().text, "My revision");
    s.undo(&mut tx);
    assert_eq!(s.doc.bullet(&root).unwrap().text, "Version 1");
    assert_eq!(s.rows[0].id, existing);
}

fn rect(rt: &crate::tests::Window, key: &str) -> [f32; 4] {
    rt.elements().into_iter().find(|e| !e.exiting && e.key.as_deref() == Some(key)).unwrap_or_else(|| panic!("missing {key}")).rect
}

#[test]
fn short_and_narrow_windows_keep_the_actions_and_destination_list_usable() {
    for (w, h, inset, zh) in [(320., 240., 60., true), (280., 400., 220., false)] {
        let dir = tempfile::tempdir().unwrap();
        let mut s = receiver(dir.path());
        let mut tx = Tx::default();
        s.prefs.zh = zh;
        s.prefs.dark = !zh;
        let mut source = Outline::in_memory();
        let root = add(&mut source, None, "Folder");
        for i in 0..12 {
            add(&mut source, Some(&root), &format!("Item {i}"));
        }
        review(&mut s, file(&source, &root), &mut tx);
        confirm(&mut s, Action::Import, &mut tx);
        s.settle();
        source.set_text(&root, "Updated").unwrap();
        let mut rt = window(s, (w, h));
        rt.update(|s, tx| {
            review(s, file(&source, &root), tx);
            failed(s, "Storage unavailable. ".repeat(12), tx);
        });
        frame(&mut rt);
        rt.settle_all();
        frame(&mut rt);
        let mut right = 0.;
        for name in ["package-cancel", "package-copy", "package-confirm"] {
            let [x, y, width, height] = rect(&rt, name);
            assert!(
                x >= right - 1. && y >= 0. && x + width <= w + 1. && y + height <= h + 1.,
                "{name}: {x} {y} {width} {height} in {w} × {h}"
            );
            assert!(height >= 43. && width >= 42.);
            right = x + width;
        }
        assert!(rect(&rt, "package-scroll")[3] >= 75.);
        rt.update(|_, tx| tx.scroll_to_bottom_instant("package-scroll"));
        frame(&mut rt);
        click(&mut rt, "package-parent");
        rt.set_keyboard_inset(inset);
        frame(&mut rt);
        rt.settle_all();
        frame(&mut rt);
        let [_, y, _, height] = rect(&rt, "package-home");
        assert!(height >= 43. && y >= 0. && y + height <= h - inset + 1., "home {y} + {height}, available {}", h - inset);
        click(&mut rt, "package-home");
        rt.set_keyboard_inset(0.);
        frame(&mut rt);
        click(&mut rt, "package-confirm");
        assert!(!rt.state.overlay.visible());
        assert_eq!(rt.state.doc.bullet(&root).unwrap().text, "Updated");
    }
}
