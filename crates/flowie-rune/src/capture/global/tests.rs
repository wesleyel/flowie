//! No real AppHandle, global registrations or external applications.
use super::*;
use crate::{
    Prefs,
    overlays::Panel,
    tests::{Window, click, commit, empty, frame, key, window},
};
use registry::Job;
use rune::{ChordKey, Ime, Key, ShortcutError};

const ACTION: Action = Action::QuickCapture;
const TOGGLE: &str = "shortcut-quick-capture-global";

fn chord(value: &str) -> Chord {
    Chord::parse(value).unwrap()
}

fn keys(s: &State) -> Vec<Chord> {
    s.prefs.shortcuts.keys(ACTION, KeyPlatform::current())
}

fn job(s: &mut State) -> Job {
    let global = &mut s.capture_global;
    global.installing = true;
    Job { ticket: Arc::downgrade(&global.ticket), ids: global.ids.clone(), keys: global.desired.clone() }
}

fn installed(s: &mut State) -> Weak<()> {
    s.prefs.quick_capture_global = true;
    let desired = keys(s);
    s.capture_global.invalidate(Some(desired));
    let task = job(s);
    let ticket = task.ticket.clone();
    let result = task.run(|_, _, _| Ok(ShortcutId(7)), |_| Ok(()));
    registry::finish(s, result);
    assert!(s.capture_global.active());
    ticket
}

fn fire(rt: &mut Window, ticket: &Weak<()>) {
    rt.update(|s, tx| request(s, tx, ticket));
}

#[test]
fn preferences_are_opt_in_and_global_bindings_preserve_typing_on_each_platform() {
    let prefs: Prefs = serde_json::from_str("{}").unwrap();
    assert!(!prefs.quick_capture_global);
    for platform in [KeyPlatform::Mac, KeyPlatform::Windows, KeyPlatform::Linux] {
        let defaults = prefs.shortcuts.keys(ACTION, platform);
        assert_eq!(defaults.len(), 1);
        let shortcut = registry::accelerator(defaults[0], platform).unwrap();
        let mods = shortcut.modifiers();
        assert!(mods.shift);
        assert_eq!(mods.logo, platform == KeyPlatform::Mac);
        assert_eq!(mods.ctrl, platform != KeyPlatform::Mac);
        for key in [Chord::new(ChordKey::Char(' ')), chord("a"), chord("shift+a")] {
            assert_eq!(registry::accelerator(key, platform).err(), Some(Issue::Unsafe(key)));
        }
        let text = chord(if platform == KeyPlatform::Mac { "alt+e" } else { "ctrl+alt+q" });
        assert_eq!(registry::accelerator(text, platform).err(), Some(Issue::Unsafe(text)));
        assert!(registry::accelerator(chord("f8"), platform).is_ok());
    }
}

#[test]
fn two_aliases_are_atomic_and_undo_restores_the_last_working_binding() {
    let mut s = empty();
    let ticket = installed(&mut s);
    let original = keys(&s);
    let aliases = vec![chord("f8"), chord("f9")];
    s.prefs.shortcuts.replace(ACTION, KeyPlatform::current(), aliases.clone()).unwrap();
    s.capture_global.invalidate(Some(aliases.clone()));
    assert_eq!(ticket.strong_count(), 0);
    let mut released = Vec::new();
    let result = job(&mut s).run(
        |index, _, _| if index == 0 { Ok(ShortcutId(8)) } else { Err(ShortcutError::Conflict) },
        |id| {
            released.push(id);
            Ok(())
        },
    );
    registry::finish(&mut s, result);
    assert_eq!(released, [ShortcutId(7), ShortcutId(8)]);
    assert_eq!(s.capture_global.issue(), Some(Issue::Conflict(aliases[1])));
    assert!(!s.capture_global.active());
    assert!(s.capture_global.can_restore());
    assert_eq!(keys(&s), aliases);
    restore(&mut s);
    assert_eq!(keys(&s), original);
    // Headless: restoring preferences must never attempt real installation.
    assert_eq!(s.capture_global.issue(), Some(Issue::Unsupported));
    assert!(s.prefs.quick_capture_global);
}

#[test]
fn failed_unregistration_retains_the_id_for_retry_and_never_registers_twice() {
    let mut s = empty();
    installed(&mut s);
    let failed = job(&mut s).run(|_, _, _| panic!("previous key still owned"), |_| Err(ShortcutError::Backend("busy".into())));
    registry::finish(&mut s, failed);
    assert_eq!(s.capture_global.issue(), Some(Issue::Release));
    assert_eq!(s.capture_global.ids, [ShortcutId(7)]);
    let result = job(&mut s).run(
        |_, _, _| Ok(ShortcutId(8)),
        |id| {
            assert_eq!(id, ShortcutId(7));
            Err(ShortcutError::UnknownId)
        },
    );
    registry::finish(&mut s, result);
    assert_eq!(s.capture_global.ids, [ShortcutId(8)]);
    assert!(s.capture_global.active());
}

#[test]
fn cancelling_while_permission_is_pending_releases_late_results_even_on_shutdown() {
    for close in [false, true] {
        let mut s = empty();
        installed(&mut s);
        let mut released = Vec::new();
        let result = job(&mut s).run(
            |_, _, ticket| {
                if close {
                    shutdown(&mut s);
                } else {
                    s.prefs.quick_capture_global = false;
                    changed(&mut s);
                }
                assert_eq!(ticket.strong_count(), 0);
                Ok(ShortcutId(9))
            },
            |id| {
                released.push(id);
                Ok(())
            },
        );
        registry::finish(&mut s, result);
        assert_eq!(released, [ShortcutId(7), ShortcutId(9)]);
        assert!(!s.capture_global.active());
        assert!(!s.capture_global.pending());
        assert_eq!(s.capture_global.issue(), None);
        assert!(s.capture_global.ids.is_empty());
        assert_eq!(s.prefs.quick_capture_global, close);
    }
}

#[test]
fn redundant_preference_saves_and_denied_permission_do_not_prompt_again() {
    let mut s = empty();
    let ticket = installed(&mut s);
    let result = job(&mut s).run(|_, _, _| Err(ShortcutError::PermissionDenied), |_| Ok(()));
    registry::finish(&mut s, result);
    assert_eq!(s.capture_global.issue(), Some(Issue::Permission));
    s.prefs.dark = true;
    s.save_preferences();
    assert_eq!(ticket.strong_count(), 1);
    assert_eq!(s.capture_global.issue(), Some(Issue::Permission));
    retry(&mut s);
    assert_eq!(ticket.strong_count(), 0);
    assert_eq!(s.capture_global.issue(), Some(Issue::Unsupported));
}

#[test]
fn the_global_request_waits_for_same_frame_ime_and_preserves_the_selection() {
    let mut s = empty();
    let id = s.doc.create(None, 0, "甲乙丙").unwrap().focus.unwrap().id;
    s.refresh(true);
    let ticket = installed(&mut s);
    let mut rt = window(s, (850., 600.));
    rt.poll = Some(poll);
    rt.update(|s, tx| s.focus(&id, false, Some((1, 2)), tx));
    frame(&mut rt);
    let field = rt.state.field_key.clone().unwrap();
    let selection = rt.state.fields[&field].range();
    rt.ime(Ime::Preedit("ni".into(), Some((0, 2)), vec![]));
    fire(&mut rt, &ticket);
    assert!(rt.state.capture_global.pending.is_some());
    frame(&mut rt);
    assert!(rt.state.capture_global.pending.is_none());
    assert!(!rt.state.overlay.visible());
    assert!(rt.state.fields[&field].is_composing());
    assert_eq!(rt.state.fields[&field].range(), selection);
    assert_eq!(rt.state.rows[0].text, "甲乙丙");
    commit(&mut rt, "你");
    assert_eq!(rt.state.rows[0].text, "甲你丙");
}

#[test]
fn foreground_and_background_presses_reuse_one_draft_without_double_dispatch() {
    let mut s = empty();
    let ticket = installed(&mut s);
    let mut rt = window(s, (860., 690.));
    rt.poll = Some(poll);
    fire(&mut rt, &ticket);
    fire(&mut rt, &ticket);
    frame(&mut rt);
    assert!(rt.state.overlay.capture_open());
    let epoch = rt.state.capture.epoch;
    rt.state.capture_global.last_global = Some(Instant::now());
    rt.update(super::super::open);
    assert!(rt.state.overlay.capture_open());
    commit(&mut rt, "一份草稿");
    rt.state.capture_global.last_global = None;
    rt.state.capture_global.focus(false);
    fire(&mut rt, &ticket);
    rt.state.capture_global.focus(true);
    frame(&mut rt);
    assert!(rt.state.overlay.capture_open());
    assert_eq!(rt.state.capture.epoch, epoch);
    rt.state.capture_global.last_global = None;
    fire(&mut rt, &ticket);
    frame(&mut rt);
    assert!(!rt.state.overlay.visible());
    rt.state.capture_global.last_global = None;
    fire(&mut rt, &ticket);
    rt.update(super::super::open);
    frame(&mut rt);
    assert!(rt.state.overlay.capture_open());
    assert_eq!(rt.state.capture.draft.as_ref().unwrap().rows[0].text, "一份草稿");
    assert!(rt.state.doc.is_empty());
}

#[test]
fn close_reveals_an_unsaved_hidden_draft_and_preserves_ime_until_explicit_discard() {
    let mut s = empty();
    let ticket = installed(&mut s);
    let mut rt = window(s, (860., 690.));
    rt.poll = Some(poll);
    fire(&mut rt, &ticket);
    frame(&mut rt);
    rt.ime(Ime::Preedit("ni".into(), Some((0, 2)), vec![]));
    frame(&mut rt);
    rt.update(super::super::review_on_close);
    assert!(matches!(rt.state.quit_request(), rune::QuitResponse::Defer));
    assert!(rt.state.capture.composing());
    commit(&mut rt, "你");
    key(&mut rt, Key::Escape);
    assert!(!rt.state.overlay.visible());
    rt.state.capture_global.last_global = None;
    fire(&mut rt, &ticket);
    rt.update(super::super::review_on_close);
    assert!(matches!(rt.state.close_request(), rune::CloseResponse::Defer));
    frame(&mut rt);
    assert!(rt.state.overlay.capture_open());
    assert!(rt.state.capture.notice.is_some());
    assert!(rt.state.capture_global.pending.is_none());
    assert_eq!(rt.state.capture.draft.as_ref().unwrap().rows[0].text, "你");
    click(&mut rt, "capture-clear");
    assert!(matches!(rt.state.quit_request(), rune::QuitResponse::Defer));
    click(&mut rt, "capture-confirm-clear");
    assert!(matches!(rt.state.quit_request(), rune::QuitResponse::Quit));
    assert!(matches!(rt.state.close_request(), rune::CloseResponse::Close));
    assert!(rt.state.doc.is_empty());
}

#[test]
fn a_saved_opt_in_and_rebind_survive_reopening_without_grabbing_the_test_hosts_keyboard() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("notes.sqlite");
    {
        let (store, doc) = crate::storage::Storage::at(&path).unwrap();
        let mut s = State::new(store, doc, false);
        s.prefs.shortcuts.replace(ACTION, KeyPlatform::current(), vec![chord("f8")]).unwrap();
        s.prefs.quick_capture_global = true;
        s.save_preferences();
    }
    let (store, doc) = crate::storage::Storage::at(&path).unwrap();
    let mut rt = window(State::new(store, doc, false), (900., 660.));
    rt.poll = Some(poll);
    rt.update(|_, tx| tx.wake_after(Duration::ZERO));
    frame(&mut rt);
    assert!(rt.state.prefs.quick_capture_global);
    assert_eq!(keys(&rt.state), [chord("f8")]);
    assert_eq!(rt.state.capture_global.issue(), Some(Issue::Unsupported));
    key(&mut rt, Key::Function(8));
    assert!(rt.state.overlay.capture_open());
    key(&mut rt, Key::Function(8));
    assert!(!rt.state.overlay.visible());
}

#[test]
fn stale_requests_cannot_replace_modals_or_survive_a_document_change_or_shutdown() {
    let mut s = empty();
    let ticket = installed(&mut s);
    let mut rt = window(s, (900., 660.));
    rt.poll = Some(poll);
    fire(&mut rt, &ticket);
    rt.update(|s, tx| s.open(Panel::Help, tx));
    frame(&mut rt);
    assert!(!rt.state.overlay.capture_open());
    assert!(rt.state.overlay.visible());
    key(&mut rt, Key::Escape);
    fire(&mut rt, &ticket);
    rt.state.doc = flowie_doc::api::Outline::in_memory();
    frame(&mut rt);
    assert!(!rt.state.overlay.visible());
    fire(&mut rt, &ticket);
    shutdown(&mut rt.state);
    fire(&mut rt, &ticket);
    frame(&mut rt);
    assert!(!rt.state.overlay.visible());
    assert!(rt.state.capture_global.pending.is_none());
}

#[test]
fn the_desktop_help_sheet_supports_filter_cancel_disable_and_reset() {
    let mut rt = window(empty(), (350., 590.));
    rt.update(|s, tx| s.open(Panel::Help, tx));
    frame(&mut rt);
    click(&mut rt, "shortcut-filter");
    commit(&mut rt, "全局");
    click(&mut rt, TOGGLE);
    assert!(rt.state.prefs.quick_capture_global);
    assert_eq!(rt.state.capture_global.issue(), Some(Issue::Unsupported));
    assert!(rt.find("shortcut-global-status").is_some());
    let before = keys(&rt.state);
    click(&mut rt, "shortcut-quick-capture");
    key(&mut rt, Key::Escape);
    assert_eq!(keys(&rt.state), before);
    assert!(rt.state.prefs.quick_capture_global);
    click(&mut rt, TOGGLE);
    assert!(!rt.state.prefs.quick_capture_global);
    assert!(rt.state.capture_global.issue().is_none());
    click(&mut rt, TOGGLE);
    click(&mut rt, "shortcut-reset-all");
    assert!(!rt.state.prefs.quick_capture_global);
    assert_eq!(keys(&rt.state), before);
}
