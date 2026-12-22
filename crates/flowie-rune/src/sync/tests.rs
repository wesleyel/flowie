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
fn browser_fetch_keeps_an_opaque_cursor_in_one_query_parameter() {
    let cursor = "A &b=2/+日本語?#%";
    let path = changes_path(Some(cursor), 200, Duration::from_secs(30));
    let url = Url::parse(&format!("https://example.org/prefix{path}")).unwrap();
    assert_eq!(url.path(), "/prefix/v1/zones/outline/changes");
    assert_eq!(
        url.query_pairs().into_owned().collect::<Vec<_>>(),
        [("limit".into(), "200".into()), ("wait".into(), "30".into()), ("since".into(), cursor.into())]
    );
    assert_eq!(changes_path(None, 200, Duration::ZERO), "/v1/zones/outline/changes?limit=200&wait=0");
}

#[test]
fn browser_acknowledgements_cover_every_id_and_do_not_expose_server_diagnostics() {
    let mut doc = Outline::in_memory();
    doc.create(None, 0, "first").unwrap();
    doc.create(None, 1, "second").unwrap();
    let mut engine = Engine::new();
    let saves = engine.next_saves(&doc.ws, 200);
    assert!(saves.len() >= 2);
    let mut results = MemoryServer::new().modify(saves.clone());
    check_results(&saves, &mut results).unwrap();
    assert!(check_results(&saves, &mut results[1..]).is_err());
    results.swap(0, 1);
    assert!(check_results(&saves, &mut results).is_err());
    results[0] = SaveResult::Conflict { server: saves[0].clone() };
    results[1] = SaveResult::Failed { id: saves[1].id.clone(), error: "sensitive response body".to_string() };
    check_results(&saves, &mut results).unwrap();
    assert!(matches!(&results[1], SaveResult::Failed { error, .. } if error == "Sync request failed"));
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
fn shutdown_drops_the_session_and_temporary_credentials_before_returning() {
    let mut s = state(false);
    let live = Arc::new(AtomicBool::new(true));
    let driver = SyncDriver::start(&s.doc.ws, || Box::new(MemoryServer::new()), || {});
    attach(&mut s, driver, live.clone());
    s.sync.token = TextEdit::new("temporary").secure();
    s.shutdown();
    assert!(!live.load(Ordering::Acquire));
    assert!(s.sync.session.is_none() && s.sync.token.text.is_empty());
    assert!(s.sync.token.is_secure());
    s.shutdown();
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
fn remote_batch_waits_for_ime_cancel_then_holds_only_the_edited_record() {
    let mut s = state(false);
    let mut tx = Tx::default();
    let mut server = MemoryServer::new();
    let mut peer = Outline::in_memory();
    let current = peer.create(None, 0, "文字").unwrap().focus.unwrap().id;
    let other = peer.create(None, 1, "第二条").unwrap().focus.unwrap().id;
    let mut engine = Engine::new();
    sync_once(&mut engine, &mut peer.ws, &mut server, 200).unwrap();
    s.doc.ws.use_remote("memory#outline");
    sync_once(&mut Engine::new(), &mut s.doc.ws, &mut server, 200).unwrap();
    s.refresh(true);
    s.activate(&current, false);
    peer.set_note(&current, "另一台设备的备注").unwrap();
    peer.set_text(&other, "已修改").unwrap();
    sync_once(&mut engine, &mut peer.ws, &mut server, 200).unwrap();
    let server = Arc::new(Mutex::new(server));
    let (wake, wakes) = mpsc::channel();
    let driver = SyncDriver::start(
        &s.doc.ws,
        || Box::new(Peer(server.clone())),
        move || {
            let _ = wake.send(());
        },
    );
    let live = Arc::new(AtomicBool::new(true));
    attach(&mut s, driver, live);
    let k = s.field_key.clone().unwrap();
    let edit = s.fields.get_mut(&k).unwrap();
    edit.set_caret("文".len());
    edit.ime(&rune::Ime::Preedit("zi".into(), None, vec![]));
    wakes.recv_timeout(Duration::from_secs(5)).unwrap();
    pump(&mut s);
    assert!(!resume(&mut s, 0., &mut tx));
    assert!(s.fields[&k].is_composing());
    assert_eq!(s.raw(&other, false), Some("第二条"));
    s.fields.get_mut(&k).unwrap().cancel_composition();
    assert!(resume(&mut s, 0., &mut tx));
    assert!(!resume(&mut s, 0., &mut tx));
    assert_eq!(s.fields[&k].focus, "文".len());
    assert_eq!(s.raw(&other, false), Some("已修改"));
    assert_eq!(s.raw(&current, true), Some(""));
    s.settle();
    assert_eq!(s.raw(&current, true), Some("另一台设备的备注"));
    stop(&mut s, &mut tx);
}

#[test]
fn stopped_fetch_cannot_deliver_blob_bytes_to_a_closed_document() {
    struct Late(Arc<AtomicBool>);
    impl Backend for Late {
        fn changes(&mut self, _: Option<&str>, _: usize) -> Result<ChangeBatch, String> {
            unreachable!()
        }
        fn modify(&mut self, _: Vec<Envelope>) -> Result<Vec<SaveResult>, String> {
            unreachable!()
        }
        fn get_blob(&mut self, _: &str) -> Result<Option<Vec<u8>>, String> {
            self.0.store(false, Ordering::Release);
            Ok(Some(vec![1, 2, 3]))
        }
    }
    let live = Arc::new(AtomicBool::new(true));
    let mut transport = backend::Guarded::new(Late(live.clone()), live);
    assert!(transport.get_blob("late").is_err());
}

#[test]
fn offline_first_pull_keeps_writes_local_and_redacts_transport_details() {
    struct Offline(Arc<AtomicBool>);
    impl Backend for Offline {
        fn changes(&mut self, _: Option<&str>, _: usize) -> Result<ChangeBatch, String> {
            Err("private transport details".to_owned())
        }
        fn modify(&mut self, _: Vec<Envelope>) -> Result<Vec<SaveResult>, String> {
            self.0.store(true, Ordering::Release);
            Err("unexpected write".to_owned())
        }
    }
    let mut s = state(false);
    let current = s.doc.create(None, 0, "local").unwrap().focus.unwrap().id;
    s.doc.ws.use_remote("memory#outline");
    let live = Arc::new(AtomicBool::new(true));
    let sent = Arc::new(AtomicBool::new(false));
    let (wake, wakes) = mpsc::channel();
    let driver = SyncDriver::start(
        &s.doc.ws,
        || Box::new(backend::Guarded::new(Offline(sent.clone()), live.clone())),
        move || {
            let _ = wake.send(());
        },
    );
    attach(&mut s, driver, live);
    wakes.recv_timeout(Duration::from_secs(5)).unwrap();
    pump(&mut s);
    let session = s.sync.session.as_ref().unwrap();
    assert_eq!(session.driver.phase(&s.doc.ws), flowie_doc::SyncPhase::Offline("Sync request failed".into()));
    assert!(session.initial_pull && s.doc.ws.sync.has_unsent());
    let mut tx = Tx::default();
    stop(&mut s, &mut tx);
    s.persist();
    assert!(!sent.load(Ordering::Acquire) && s.sync.session.is_none());
    assert!(!resume(&mut s, 0., &mut tx));
    let mut server = MemoryServer::new();
    sync_once(&mut Engine::new(), &mut s.doc.ws, &mut server, 200).unwrap();
    assert!(server.changes(None, 200).records.iter().any(|r| r.id == current));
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
