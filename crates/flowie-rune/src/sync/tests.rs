//! All driver tests use a fresh, in-memory outline and an in-memory transport.
use super::*;
use crate::storage::Storage;
use flowie_doc::api::Outline;
use flowie_sync::{Backend, ChangeBatch, Engine, Envelope, MemoryServer, SaveResult, sync_once};
use std::sync::{Mutex, mpsc};
use std::time::Duration;

fn state(seed: bool) -> State {
    State::new(Storage::default(), Outline::in_memory(), seed)
}

#[test]
fn validate_endpoints_before_contacting_a_server() {
    assert_eq!(endpoint(" https://EXAMPLE.org:443/flowie/ ").as_deref(), Some("https://example.org/flowie"));
    for value in ["http://localhost:7979", "http://127.0.0.1", "http://[::1]:8000/base"] {
        assert_eq!(endpoint(value).as_deref(), Some(value));
    }
    for value in [
        "",
        "ftp://example.org",
        "https:example.org",
        "http://sync.example.org",
        "http://localhost.example.org",
        "http://127.1",
        "http://2130706433",
        "http://0.0.0.0",
        "http://localhost@evil.invalid",
        "https://a:b@example.org",
        "https://@example.org",
        "https://example.org?token=x",
        "https://example.org/#a",
        "https://example.org:0",
        "https://example.org\r\nInjected: yes",
        "https://example.org\\other",
        "https:///example.org",
    ] {
        assert!(endpoint(value).is_none());
    }
    assert!(valid_token("test.AB-6789_+="));
    for value in ["", "not a token", "x\r\nanother", "a\tb", "x\0y"] {
        assert!(!valid_token(value));
    }
}

#[test]
fn opening_and_dismissing_never_starts_a_session_or_retains_a_token() {
    let mut s = state(false);
    let mut tx = Tx::default();
    assert!(!s.sync.visible());
    assert!(s.sync.token.is_secure());
    open(&mut s, &mut tx);
    s.sync.server = TextEdit::new("http://invalid.example");
    s.sync.token = TextEdit::new("unit-test-token").secure();
    start(&mut s, &mut tx);
    assert!(s.sync.issue == Some(Issue::Address));
    assert!(s.sync.session.is_none());
    assert!(!serde_json::to_string(&s.prefs).unwrap().contains("unit-test-token"));
    close(&mut s, &mut tx);
    pump(&mut s);
    assert!(s.sync.token.text.is_empty() && s.sync.token.is_secure());
    assert!(!s.sync.visible() && s.sync.session.is_none());
}

#[test]
fn unrelated_updates_preserve_the_caret_and_ime() {
    let mut s = state(false);
    let id = s.doc.create(None, 0, "你好👋").unwrap().focus.unwrap().id;
    s.refresh(true);
    s.activate(&id, false);
    let key = s.field_key.clone().unwrap();
    let edit = s.fields.get_mut(&key).unwrap();
    edit.set_selection(3, 6);
    edit.ime(&rune::Ime::Preedit("ni".into(), Some((0, 2)), Vec::new()));
    let before = (edit.anchor, edit.focus);
    s.doc.create(None, 1, "Another row").unwrap();
    refresh(&mut s);
    let edit = s.fields.get(&key).unwrap();
    assert_eq!((edit.anchor, edit.focus), before);
    assert!(edit.is_composing());
    assert_eq!(s.rows.len(), 2);
}

#[test]
fn stopped_workers_cannot_send_queued_writes() {
    let live = Arc::new(AtomicBool::new(true));
    let mut backend = backend::Guarded::new(MemoryServer::new(), live.clone());
    backend.put_blob("local", vec![1, 2]).unwrap();
    assert!(backend.has_blob("local").unwrap());
    live.store(false, Ordering::Release);
    assert!(backend.put_blob("late", vec![3]).is_err());
    assert!(backend.modify(Vec::new()).is_err());
    assert!(backend.changes(None, 10).is_err());
}

struct Peer(Arc<Mutex<MemoryServer>>);
impl Backend for Peer {
    fn changes(&mut self, cursor: Option<&str>, limit: usize) -> Result<ChangeBatch, String> {
        Ok(self.0.lock().unwrap().changes(cursor, limit))
    }
    fn modify(&mut self, saves: Vec<Envelope>) -> Result<Vec<SaveResult>, String> {
        Ok(self.0.lock().unwrap().modify(saves))
    }
}

#[test]
fn immediate_tutorial_edit_is_never_discarded_during_the_seeding_window() {
    let mut s = state(true);
    let id = s.doc.untouched_tutorial().unwrap();
    assert!(tutorial::matches_seed(&s.doc, s.prefs.zh, &id));
    s.doc.set_text(&id, "My first note").unwrap();
    assert!(!tutorial::matches_seed(&s.doc, s.prefs.zh, &id));
}

#[test]
fn first_pull_keeps_the_remote_outline_and_skips_a_fresh_tutorial() {
    let mut peer = Outline::in_memory();
    let remote = peer.create(None, 0, "Remote note").unwrap().focus.unwrap().id;
    let mut server = MemoryServer::new();
    sync_once(&mut Engine::new(), &mut peer.ws, &mut server, 200).unwrap();
    let server = Arc::new(Mutex::new(server));

    let mut s = state(true);
    let tutorial = s.doc.untouched_tutorial().unwrap();
    s.doc.ws.use_remote("memory#outline");
    let (send, receive) = mpsc::channel();
    let driver = SyncDriver::start(
        &s.doc.ws,
        || Box::new(Peer(server.clone())),
        move || {
            let _ = send.send(());
        },
    );
    let live = Arc::new(AtomicBool::new(true));
    attach(&mut s, driver, live.clone());
    receive.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(!server.lock().unwrap().changes(None, 200).records.iter().any(|r| r.id == tutorial));
    pump(&mut s);
    assert!(s.doc.bullet(&tutorial).is_err());
    assert!(s.doc.bullet(&remote).is_ok());
    assert!(s.rows.iter().any(|row| row.id == remote));
    stop(&mut s, &mut Tx::default());
    assert!(s.sync.session.is_none() && !live.load(Ordering::Acquire));
}
