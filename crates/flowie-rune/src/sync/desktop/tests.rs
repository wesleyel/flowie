//! Real SQLite files are confined to fresh temporary directories. All server
//! traffic uses MemoryServer and all credential operations use a private vault.
use super::*;
use crate::{
    storage::Storage,
    sync::{open, stop as disconnect},
    tests::{click, empty, frame, window},
};
use flowie_core::store;
use flowie_doc::api::Outline;
use flowie_sync::{Engine, MemoryServer, RecordStore, sync_once};
use rune::{
    TextEdit,
    credentials::{CredentialError, Credentials},
};

const SERVER: &str = "https://private.example.org:8443/proxy/secret-path";
const TOKEN: &str = "private-device-token";

fn login() -> Login {
    Login { server: SERVER.into(), token: TOKEN.into() }
}

fn grant(mode: Mode) -> Grant {
    Grant { id: NodeId::random(), mode }
}

fn pending(s: &mut State, grant: Grant, op: Op) -> Weak<()> {
    let ticket = Arc::new(());
    let weak = Arc::downgrade(&ticket);
    s.prefs.saved_sync = Some(grant);
    s.sync.desktop.pending = Some(Pending { ticket, grant, op, document: s.doc.ws.tree.instance_id(), cancelled: false });
    weak
}

fn never_start(_: &mut State, _: &mut Tx, _: String, _: &str) {
    panic!("a rejected or stale connection must not start")
}

#[test]
fn preferences_and_status_never_contain_a_secret_or_reverse_proxy_path() {
    let mut s = empty();
    assert!(s.prefs.saved_sync.is_none());
    assert!(s.sync.token.is_secure() && s.sync.server.is_secure());
    assert!(!s.sync.desktop.remember && !s.sync.desktop.automatic);
    let ticket = pending(&mut s, grant(Mode::Saving), Op::Save { automatic: true });
    let mut starts = 0;
    finish(&mut s, &mut Tx::default(), &ticket, Ok(Some(login())), |_, _, server, token| {
        assert_eq!(server, SERVER);
        assert_eq!(token, TOKEN);
        starts += 1;
    });
    assert_eq!(starts, 1);
    assert!(s.prefs.saved_sync.is_some_and(|value| value.mode == Mode::Automatic));
    let serialized = serde_json::to_string(&s.prefs).unwrap();
    assert!(!serialized.contains("example.org") && !serialized.contains(TOKEN) && !serialized.contains("secret-path"));
    assert_eq!(host(SERVER).as_deref(), Some("private.example.org:8443"));
    assert!(host("https://user:secret@private.example.org/path").is_none());
    assert!(host("https://private.example.org/path?token=value").is_none());
    assert!(!book::remote(SERVER).contains("secret-path"));
    assert_ne!(book::remote(SERVER), book::remote("https://private.example.org:8443/proxy"));
}

#[test]
fn auto_connect_requires_the_same_notebook_server_and_explicit_vault_consent() {
    let vault = Credentials::memory();
    let manual = Op::Save { automatic: false };
    let auto = Op::Resume { automatic: true, startup: true };
    let expected = book::remote(SERVER);
    let other = book::remote("https://other.example.org");
    credentials::run(&vault, "a", manual, Some(login()), None).unwrap();
    assert_eq!(credentials::run(&vault, "a", auto, None, Some(&expected)).err(), Some(Fault::Changed));
    let enable = Op::Resume { automatic: true, startup: false };
    assert_eq!(credentials::run(&vault, "a", enable, None, Some(&other)).err(), Some(Fault::Changed));
    assert_eq!(credentials::run(&vault, "a", auto, None, Some(&expected)).err(), Some(Fault::Changed));
    credentials::run(&vault, "a", enable, None, Some(&expected)).unwrap();
    assert_eq!(credentials::run(&vault, "a", auto, None, Some(&other)).err(), Some(Fault::Changed));
    assert_eq!(credentials::run(&vault, "a", auto, None, None).err(), Some(Fault::Changed));
    let loaded = credentials::run(&vault, "a", auto, None, Some(&expected)).unwrap().unwrap();
    assert_eq!(loaded.server, SERVER);
    assert_eq!(loaded.token, TOKEN);
    assert_eq!(credentials::run(&vault, "b", auto, None, Some(&expected)).err(), Some(Fault::Missing));
    let copied = vault.read_account(credentials::SERVICE, "a").unwrap().unwrap();
    vault.write_account(credentials::SERVICE, "b", copied.secret()).unwrap();
    assert_eq!(credentials::run(&vault, "b", auto, None, Some(&expected)).err(), Some(Fault::Invalid));
    vault.write_account(credentials::SERVICE, "b", b"not a saved login").unwrap();
    assert_eq!(credentials::run(&vault, "b", auto, None, Some(&expected)).err(), Some(Fault::Invalid));
    credentials::run(&vault, "b", Op::Forget, None, None).unwrap();
    credentials::run(&vault, "b", Op::Forget, None, None).unwrap();
    assert!(vault.read_account(credentials::SERVICE, "a").unwrap().is_some());
    assert!(vault.read_account(credentials::SERVICE, "b").unwrap().is_none());
}

#[test]
fn failed_persistence_never_silently_connects_and_removes_the_unfinished_opt_in() {
    for fault in [Fault::Unsupported, Fault::Denied, Fault::Vault, Fault::Invalid] {
        let mut s = empty();
        open(&mut s, &mut Tx::default());
        s.sync.token = TextEdit::new(TOKEN).secure();
        s.sync.server = TextEdit::new(SERVER).secure();
        s.sync.desktop.remember = true;
        s.sync.desktop.automatic = true;
        let ticket = pending(&mut s, grant(Mode::Saving), Op::Save { automatic: true });
        finish(&mut s, &mut Tx::default(), &ticket, Err(fault), never_start);
        assert!(s.prefs.saved_sync.is_none());
        assert!(!s.sync.desktop.remember && !s.sync.desktop.automatic);
        assert_eq!(s.sync.desktop.fault, Some(fault));
        assert!(s.sync.session.is_none());
        assert!(s.sync.desktop.fallback());
        assert_eq!(s.sync.token.text, TOKEN);
        super::super::close(&mut s, &mut Tx::default());
        assert!(s.sync.token.text.is_empty() && s.sync.server.text.is_empty());
    }
    assert_eq!(Fault::from(CredentialError::Failed(format!("{TOKEN}: {SERVER}"))), Fault::Vault);
    assert_eq!(credentials::system().err(), Some(Fault::Unsupported));
}

#[test]
fn pausing_revokes_vault_auto_consent_even_if_previous_preferences_are_restored() {
    let vault = Credentials::memory();
    let remote = book::remote(SERVER);
    let expected = Some(remote.as_str());
    let automatic = Op::Resume { automatic: true, startup: true };
    credentials::run(&vault, "local", Op::Save { automatic: true }, Some(login()), None).unwrap();
    credentials::run(&vault, "local", automatic, None, expected).unwrap();
    credentials::run(&vault, "local", Op::Pause, None, expected).unwrap();
    assert_eq!(credentials::run(&vault, "local", automatic, None, expected).err(), Some(Fault::Changed));
    let manual = Op::Resume { automatic: false, startup: false };
    let saved = credentials::run(&vault, "local", manual, None, expected).unwrap().unwrap();
    assert_eq!(saved.token, TOKEN);
    credentials::run(&vault, "absent", Op::Pause, None, expected).unwrap();
}

#[test]
fn absent_or_invalid_identity_stops_before_requesting_a_credential() {
    let vault = Credentials::memory();
    let automatic = Op::Resume { automatic: true, startup: true };
    for value in [None, Some(""), Some("rune-server-v1:abc"), Some("https://invalid.example#outline")] {
        // A real read of this missing account would have yielded Missing.
        assert_eq!(credentials::run(&vault, "absent", automatic, None, value).err(), Some(Fault::Changed));
        assert_eq!(credentials::run(&vault, "absent", Op::Pause, None, value).err(), Some(Fault::Changed));
    }
    let mut s = empty();
    s.prefs.saved_sync = Some(grant(Mode::Automatic));
    s.store.sync_book.last = Some(book::remote(SERVER));
    startup(&mut s);
    assert_eq!(s.sync.desktop.fault, Some(Fault::Changed));
    assert!(!s.sync.desktop.busy());
    assert!(s.prefs.saved_sync.is_some_and(|g| g.mode == Mode::Manual));
}

#[test]
fn revocation_distinguishes_each_failure_and_rejects_a_late_reply() {
    let mut s = empty();
    let profile = grant(Mode::Manual);
    let first = pending(&mut s, profile, Op::Pause);
    finish(&mut s, &mut Tx::default(), &first, Err(Fault::Denied), never_start);
    assert_eq!(s.sync.desktop.fault, Some(Fault::PauseVault));
    assert!(can_close(&mut s));
    s.sync.desktop.unsafe_stop = true;
    let second = pending(&mut s, profile, Op::Pause);
    finish(&mut s, &mut Tx::default(), &first, Ok(None), never_start);
    assert!(s.sync.desktop.unsafe_stop && s.sync.desktop.busy());
    finish(&mut s, &mut Tx::default(), &second, Err(Fault::Denied), never_start);
    assert_eq!(s.sync.desktop.fault, Some(Fault::Pause));
    assert!(s.sync.desktop.unsafe_stop);
    let retry = pending(&mut s, profile, Op::Pause);
    finish(&mut s, &mut Tx::default(), &retry, Ok(None), never_start);
    assert_eq!(s.sync.desktop.fault, Some(Fault::PauseLocal));
    assert!(!s.sync.desktop.unsafe_stop && can_close(&mut s));
}

#[test]
fn stopping_a_pending_auto_connection_is_durable_and_late_credentials_are_ignored() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.sqlite");
    {
        let (store, doc) = Storage::at(&path).unwrap();
        let mut s = State::new(store, doc, false);
        let profile = grant(Mode::Automatic);
        assert!(marker(&mut s, Some(profile)));
        let ticket = pending(&mut s, profile, Op::Resume { automatic: true, startup: true });
        s.store.sync_book.last = Some(book::remote(SERVER));
        disconnect(&mut s, &mut Tx::default());
        finish(&mut s, &mut Tx::default(), &ticket, Ok(Some(login())), never_start);
        assert!(s.sync.session.is_none() && !s.sync.desktop.busy());
        assert!(s.prefs.saved_sync.is_some_and(|value| value.mode == Mode::Manual));
    }
    let (store, doc) = Storage::at(&path).unwrap();
    let mut s = State::new(store, doc, false);
    assert!(s.prefs.saved_sync.is_some_and(|value| value.mode == Mode::Manual));
    startup(&mut s);
    assert!(!s.sync.desktop.busy() && s.sync.desktop.fault.is_none());
    let ticket = pending(&mut s, grant(Mode::Removing), Op::Forget);
    finish(&mut s, &mut Tx::default(), &ticket, Err(Fault::Denied), never_start);
    assert_eq!(s.sync.desktop.fault, Some(Fault::Removal));
    let profile = s.prefs.saved_sync.unwrap();
    assert!(profile.mode == Mode::Removing);
    let ticket = pending(&mut s, profile, Op::Forget);
    finish(&mut s, &mut Tx::default(), &ticket, Ok(None), never_start);
    assert!(s.prefs.saved_sync.is_none());
    assert!(s.store.prefs().saved_sync.is_none());
}

#[test]
fn stale_replies_cannot_switch_servers_after_an_edit_a_new_request_or_shutdown() {
    let mut s = empty();
    let profile = grant(Mode::Automatic);
    let op = Op::Resume { automatic: true, startup: true };
    let stale = pending(&mut s, profile, op);
    let active = pending(&mut s, profile, op);
    finish(&mut s, &mut Tx::default(), &stale, Ok(Some(login())), never_start);
    assert!(s.sync.desktop.busy());
    s.store.sync_book.last = Some(book::remote("https://other.example.org"));
    finish(&mut s, &mut Tx::default(), &active, Ok(Some(login())), never_start);
    assert_eq!(s.sync.desktop.fault, Some(Fault::Changed));
    s.store.sync_book.last = Some(book::remote(SERVER));
    let reply = pending(&mut s, profile, op);
    s.doc = Outline::in_memory();
    finish(&mut s, &mut Tx::default(), &reply, Ok(Some(login())), never_start);
    let reply = pending(&mut s, profile, op);
    s.shutdown();
    finish(&mut s, &mut Tx::default(), &reply, Ok(Some(login())), never_start);
    startup(&mut s);
    assert!(!s.sync.desktop.busy() && s.sync.desktop.fault.is_none());
    assert!(s.sync.session.is_none());
}

#[test]
fn legacy_cursor_rename_keeps_the_exact_pull_position_and_does_not_requeue_saved_notes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("legacy.sqlite");
    let mut server = MemoryServer::new();
    let old = format!("{SERVER}#outline");
    let next = book::remote(SERVER);
    let cursor;
    {
        let mut old_doc = Outline::open(&path).unwrap();
        old_doc.ws.use_remote(&old);
        old_doc.create(None, 0, "已同步").unwrap();
        sync_once(&mut Engine::new(), &mut old_doc.ws, &mut server, 200).unwrap();
        old_doc.flush().unwrap();
        assert!(!old_doc.ws.sync.has_unsent());
        cursor = old_doc.ws.cursor().unwrap();
    }
    {
        let db = store::open(&path).unwrap();
        assert_eq!(db.execute("UPDATE sync_state SET account = 'test-account' WHERE remote = ?1", [&old]).unwrap(), 1);
    }
    for _ in 0..2 {
        let (store, mut doc) = Storage::at(&path).unwrap();
        assert!(!store.sync_book.blocked);
        assert_eq!(store.sync_book.last.as_deref(), Some(next.as_str()));
        assert!(!doc.ws.use_remote(&next));
        assert_eq!(doc.ws.cursor().as_deref(), Some(cursor.as_str()));
        assert!(!doc.ws.sync.has_unsent());
        assert!(Engine::new().next_saves(&doc.ws, 32).is_empty());
        doc.flush().unwrap();
    }
    let db = store::open(&path).unwrap();
    let account: String = db.query_row("SELECT account FROM sync_state WHERE remote = ?1", [&next], |row| row.get(0)).unwrap();
    assert_eq!(account, "test-account");
    let count: i64 = db.query_row("SELECT COUNT(*) FROM sync_state WHERE remote = ?1", [&old], |row| row.get(0)).unwrap();
    assert_eq!(count, 0);
}

#[test]
fn metadata_collision_rolls_back_changes_and_blocks_sync_without_hiding_the_outline() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("collision.sqlite");
    let legacy = format!("{SERVER}#outline");
    let opaque = book::remote(SERVER);
    {
        let mut doc = Outline::open(&path).unwrap();
        doc.create(None, 0, "可离线编辑").unwrap();
        doc.ws.use_remote(&legacy);
        doc.ws.set_cursor("old-position".into());
        doc.ws.set_sync_remote(&opaque);
        doc.ws.set_cursor("other-position".into());
        doc.flush().unwrap();
    }
    let (store, doc) = Storage::at(&path).unwrap();
    let mut s = State::new(store, doc, false);
    assert!(s.store.sync_book.blocked);
    assert!(!bind(&mut s, SERVER));
    assert_eq!(s.sync.desktop.fault, Some(Fault::Migration));
    assert_eq!(s.rows[0].text, "可离线编辑");
    s.doc.ws.set_sync_remote(&legacy);
    assert_eq!(s.doc.ws.cursor().as_deref(), Some("old-position"));
    s.doc.ws.set_sync_remote(&opaque);
    assert_eq!(s.doc.ws.cursor().as_deref(), Some("other-position"));
}

#[test]
fn a_credential_account_is_scoped_to_both_the_local_file_and_durable_actor() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("notes.sqlite");
    let id = NodeId::random();
    let account = {
        let (mut store, mut doc) = Storage::at(&path).unwrap();
        doc.flush().unwrap();
        store.sync_book.account(&path, id).unwrap()
    };
    assert_eq!(Book::prepare(&path).account(&path, id).unwrap(), account);
    assert_ne!(Book::prepare(&path).account(&path, NodeId::random()).unwrap(), account);
    let copy = dir.path().join("copy.sqlite");
    std::fs::copy(&path, &copy).unwrap();
    assert_ne!(Book::prepare(&copy).account(&copy, id).unwrap(), account);
    {
        let db = store::open(&path).unwrap();
        db.execute("UPDATE meta SET value = '42' WHERE key = 'actor.app'", []).unwrap();
    }
    assert_ne!(Book::prepare(&path).account(&path, id).unwrap(), account);
}

#[test]
fn the_dialog_separates_remembering_from_automatic_start_and_resets_on_cancel() {
    let mut rt = window(empty(), (1080., 940.));
    rt.update(open);
    frame(&mut rt);
    assert!(rt.find("sync-automatic").is_none());
    click(&mut rt, "sync-remember");
    assert!(rt.state.sync.desktop.remember);
    assert!(!rt.state.sync.desktop.automatic);
    click(&mut rt, "sync-automatic");
    assert!(rt.state.sync.desktop.automatic);
    click(&mut rt, "sync-close");
    assert!(!rt.state.sync.desktop.remember && !rt.state.sync.desktop.automatic);
    assert!(rt.state.prefs.saved_sync.is_none());
    assert!(rt.state.sync.session.is_none());
}
