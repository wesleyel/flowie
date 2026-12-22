use super::{
    super::{Write, cancel, commit, start},
    Issue, Origin, Snapshot, State,
};
use crate::{
    storage::Storage,
    tests::{click, command, frame, key, window},
};
use rune::{Ime, Key, Tx};
use std::{fs, path::Path, time::SystemTime};

const RAW: &str = "前文 😀 $x$ 之后";

fn open(path: &Path) -> State {
    let (store, doc) = Storage::at(path).unwrap();
    let mut s = State::new(store, doc, false);
    s.prefs.zh = true;
    s
}

fn begin(path: &Path, note: bool, text: &str) -> (State, String) {
    let mut s = open(path);
    let id = s.doc.create(None, u32::MAX, if note { "Title" } else { RAW }).unwrap().focus.unwrap().id;
    if note {
        s.doc.set_note(&id, RAW).unwrap();
    }
    s.refresh(true);
    s.flush();
    let at = RAW.find('$').unwrap();
    assert!(start(&mut s, &id, note, at..at + 3, Origin::Existing, false, &mut Tx::default()));
    let d = s.math.as_mut().unwrap();
    if !text.is_empty() {
        d.edit.insert(text);
        d.refresh();
    }
    (s, id)
}

#[test]
fn pause_then_reopen_preserves_reversed_selection_and_one_document_undo() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("note.sqlite");
    let source = "x+中文";
    let path = db.with_extension("rune.math.json");
    let (mut s, id) = begin(&db, false, source);
    let d = s.math.as_mut().unwrap();
    d.edit.set_selection(source.len(), 2);
    d.toggle();
    assert!(!path.exists(), "mobile edits must not write on every keystroke");
    s.flush();
    // Give the file a known timestamp to catch a second atomic replacement
    // even on filesystems where consecutive writes get the same mtime.
    fs::File::options().write(true).open(&path).unwrap().set_modified(SystemTime::UNIX_EPOCH).unwrap();
    let stamp = fs::metadata(&path).unwrap().modified().unwrap();
    s.shutdown();
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), stamp);
    drop(s);

    let mut rt = window(open(&db), (390., 640.));
    let d = rt.state.math.as_ref().unwrap();
    assert!(d.matches(&rt.state) && d.display);
    assert_eq!(d.edit.text, source);
    assert_eq!((d.edit.anchor, d.edit.focus), (source.len(), 2));
    assert_eq!(rt.state.raw(&id, false), Some(RAW));
    assert_eq!(rt.core().host.confirm_leave.current(), Some(&true));
    click(&mut rt, "math-apply");
    assert!(rt.state.math.is_none() && !path.exists());
    assert!(rt.state.raw(&id, false).unwrap().contains("$$x+中文$$"));
    command(&mut rt, 'z');
    assert_eq!(rt.state.raw(&id, false), Some(RAW));
    rt.state.shutdown();
    drop(rt);
    let s = open(&db);
    assert!(s.math.is_none());
    assert_eq!(s.raw(&id, false), Some(RAW));
}

#[test]
fn interrupted_note_preedit_is_selectable_undoable_and_never_becomes_document_text() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("note.sqlite");
    let (mut s, id) = begin(&db, true, "");
    s.flush();
    assert!(s.store.read_formula().unwrap().is_none(), "clean editor must not create a draft");
    let d = s.math.as_mut().unwrap();
    d.edit.ime(&Ime::Preedit("zhong".into(), None, vec![]));
    s.flush();
    assert!(s.math.as_ref().unwrap().is_composing());
    let saved = s.store.read_formula().unwrap().unwrap();
    drop(s);

    let mut rt = window(open(&db), (390., 640.));
    let d = rt.state.math.as_ref().unwrap();
    assert!(rt.state.note_mode && d.note && !d.is_composing());
    assert!(d.issue == Some(Issue::Interrupted));
    assert_eq!(d.edit.text, "zhong");
    assert_eq!(d.edit.range(), (0, 5));
    assert_eq!(rt.state.raw(&id, true), Some(RAW));
    rt.state.flush();
    assert_eq!(rt.state.store.read_formula().unwrap(), Some(saved));
    rt.update(|s, tx| s.restore_focus(tx));
    frame(&mut rt);
    command(&mut rt, 'z');
    assert_eq!(rt.state.math.as_ref().unwrap().edit.text, "x");
    assert!(rt.state.store.read_formula().unwrap().is_none());
    key(&mut rt, Key::Escape);
    assert!(rt.state.note_mode && rt.state.math.is_none());
    assert_eq!(rt.state.raw(&id, true), Some(RAW));
}

#[test]
fn changed_original_or_mirror_source_keeps_copy_only_draft() {
    for retarget in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("note.sqlite");
        let (mut s, id) = begin(&db, false, "x+1");
        s.flush();
        let expected = if retarget {
            let mut draft = Snapshot::capture(s.math.as_ref().unwrap());
            draft.source = flowie_core::NodeId::random();
            s.store.save_formula(Some(&serde_json::to_string(&draft).unwrap())).unwrap();
            RAW
        } else {
            s.doc.set_text(&id, "其他设备改过原文").unwrap();
            s.doc.flush().unwrap();
            "其他设备改过原文"
        };
        drop(s);
        let mut rt = window(open(&db), (390., 640.));
        assert!(rt.find("math-copy").is_some() && rt.find("math-warning").is_some());
        let d = rt.state.math.as_ref().unwrap();
        assert!(!d.matches(&rt.state));
        assert_eq!(d.edit.text, "x+1");
        rt.update(|s, tx| commit(s, Write::Formula, tx));
        assert!(rt.state.math.is_some());
        click(&mut rt, "math-cancel");
        assert!(rt.state.math.is_none());
        assert!(rt.state.store.read_formula().unwrap().is_none());
        assert_eq!(rt.state.raw(&id, false), Some(expected));
    }
}

#[test]
fn invalid_utf8_boundaries_and_unknown_versions_are_left_intact() {
    for corrupt in 0..3 {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("note.sqlite");
        let (s, _) = begin(&db, false, "中文");
        let mut draft = Snapshot::capture(s.math.as_ref().unwrap());
        match corrupt {
            0 => draft.range = 1..2,
            1 => draft.anchor = 2,
            _ => draft.version = 9,
        }
        let json = serde_json::to_string(&draft).unwrap();
        s.store.save_formula(Some(&json)).unwrap();
        drop(s);
        let mut s = open(&db);
        assert!(s.math.is_none() && s.error.is_some());
        s.flush();
        assert_eq!(s.store.read_formula().unwrap(), Some(json));
    }
}

#[test]
fn failed_atomic_save_and_cancel_are_visible_and_retryable() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("note.sqlite");
    let path = db.with_extension("rune.math.json");
    let backup = dir.path().join("unreadable");
    let (mut s, id) = begin(&db, false, "x+2");
    fs::create_dir(&path).unwrap();
    s.flush();
    assert!(s.error.is_some());
    assert_eq!(s.math.as_ref().unwrap().edit.text, "x+2");
    fs::remove_dir(&path).unwrap();
    s.flush();
    assert!(s.error.is_none() && path.is_file());
    fs::rename(&path, &backup).unwrap();
    fs::create_dir(&path).unwrap();
    cancel(&mut s, &mut Tx::default());
    assert!(s.error.is_some() && s.math.is_some());
    fs::remove_dir(&path).unwrap();
    fs::rename(backup, &path).unwrap();
    cancel(&mut s, &mut Tx::default());
    assert!(s.error.is_none() && s.math.is_none() && !path.exists());
    assert_eq!(s.raw(&id, false), Some(RAW));
}

#[test]
fn accepted_source_keeps_the_recovery_copy_until_sqlite_retries_successfully() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("note.sqlite");
    let (mut s, id) = begin(&db, false, "x+2");
    s.flush();
    let saved = s.store.read_formula().unwrap().unwrap();
    let conn = flowie_core::store::open(&db).unwrap();
    conn.execute_batch("CREATE TRIGGER stop_write BEFORE INSERT ON nodes BEGIN SELECT RAISE(ABORT, 'simulated write failure'); END;")
        .unwrap();
    commit(&mut s, Write::Formula, &mut Tx::default());
    assert!(s.error.as_deref().is_some_and(|msg| msg.contains("simulated write failure")));
    assert_eq!(s.store.read_formula().unwrap(), Some(saved));
    conn.execute_batch("DROP TRIGGER stop_write").unwrap();
    s.flush();
    assert!(s.error.is_none() && s.store.read_formula().unwrap().is_none());
    drop(s);
    let s = open(&db);
    assert!(s.math.is_none());
    assert_eq!(s.raw(&id, false).unwrap(), RAW.replace("$x$", "$x+2$"));
}
