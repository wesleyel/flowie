//! The sync engine: a state machine with no IO.
//!
//! Each platform drives it from its own transport: a desktop thread over HTTP, CloudKit's
//! sync engine callbacks on Apple platforms, `fetch` in the browser, or [`MemoryServer`] in
//! tests. The engine asks the [`RecordStore`] for what to send, merges what comes back, and
//! hands the store the merged records; the store saves them.
//!
//! [`MemoryServer`]: crate::memory::MemoryServer

use flowie_core::tree::NodeId;
pub use treeloom::engine::SyncReport;
use treeloom::engine::{EnvelopeCodec, SyncRecord};
use treeloom::merge::lost_reg;

use crate::merge::{merge, merge_prefs};
use crate::wire::{Envelope, Kind, NodeRecord, PrefsRecord, PREFS_ID};

/// What the engine needs from the local outline: its records, its outbox, and where pulling
/// left off. The workspace implements it over the tree and the database.
pub trait RecordStore {
    /// Records changed here and not saved to the backend yet, at most `limit` of them.
    fn unsent(&self, limit: usize) -> Vec<NodeId>;
    /// This device's version of a record: the node, its tombstone, or nothing.
    fn local(&self, id: NodeId) -> Option<NodeRecord>;
    /// Take records merged with this device's version.
    fn apply(&mut self, records: Vec<NodeRecord>);
    /// Nothing about `id` is left to send.
    fn clear_unsent(&mut self, id: NodeId);
    /// The backend's version of a record this device last saw, and its etag.
    fn base(&self, id: NodeId) -> Option<(String, NodeRecord)>;
    fn set_base(&mut self, id: NodeId, etag: String, record: NodeRecord);
    /// Where the last pull left off.
    fn cursor(&self) -> Option<String>;
    fn set_cursor(&mut self, cursor: String);
    /// Text in a field (`"text"` or `"note"`) that both this device and the backend changed
    /// since the version of it this device last saw: the version that lost the merge, to keep
    /// as a conflict copy. Noticed where the two meet, so one device keeps it.
    fn keep_lost(&mut self, _id: NodeId, _field: &str, _value: String) {}

    /// The synced preferences changed here and haven't been saved to the backend. A store
    /// without preferences keeps the defaults.
    fn prefs_unsent(&self) -> bool {
        false
    }
    /// This device's preferences, each with the clock of its last write.
    fn local_prefs(&self) -> PrefsRecord {
        PrefsRecord::default()
    }
    /// Take preferences merged with this device's.
    fn apply_prefs(&mut self, _merged: PrefsRecord) {}
    fn clear_prefs_unsent(&mut self) {}
    /// The backend's version of the preferences last seen, and its etag.
    fn prefs_base(&self) -> Option<(String, PrefsRecord)> {
        None
    }
    fn set_prefs_base(&mut self, _etag: String, _record: PrefsRecord) {}
}

impl SyncRecord for NodeRecord {
    fn merge(&self, other: &Self) -> Self {
        merge(self, other)
    }

    fn lost_values(&self, local: &Self, remote: &Self) -> Vec<(&'static str, String)> {
        [
            ("text", self.text.as_ref(), local.text.as_ref(), remote.text.as_ref()),
            ("note", self.note.as_ref(), local.note.as_ref(), remote.note.as_ref()),
        ]
        .into_iter()
        .filter_map(|(name, base, local, remote)| lost_reg(base, local, remote).map(|v| (name, v)))
        .collect()
    }
}

impl SyncRecord for PrefsRecord {
    fn merge(&self, other: &Self) -> Self {
        merge_prefs(self, other)
    }
}

struct FlowieCodec;

impl EnvelopeCodec<NodeId, NodeRecord, PrefsRecord, Envelope> for FlowieCodec {
    fn encode_record(&self, _id: &NodeId, record: &NodeRecord, etag: Option<String>) -> Envelope {
        Envelope::node(record, etag)
    }

    fn decode_record(&self, env: &Envelope) -> Option<(NodeId, NodeRecord)> {
        let rec = env.node_record()?;
        Some((rec.id, rec))
    }

    fn parse_id(&self, raw: &str) -> Option<NodeId> {
        raw.parse().ok()
    }

    fn is_aux_id(&self, raw: &str) -> bool {
        raw == PREFS_ID
    }

    fn is_aux_envelope(&self, env: &Envelope) -> bool {
        env.kind == Kind::Prefs
    }

    fn encode_aux(&self, aux: &PrefsRecord, etag: Option<String>) -> Option<Envelope> {
        Some(Envelope::prefs(aux, etag))
    }

    fn decode_aux(&self, env: &Envelope) -> Option<PrefsRecord> {
        env.prefs_record()
    }
}

struct StoreRef<'a>(&'a dyn RecordStore);

impl treeloom::engine::RecordStore<NodeId, NodeRecord, PrefsRecord> for StoreRef<'_> {
    fn unsent(&self, limit: usize) -> Vec<NodeId> {
        self.0.unsent(limit)
    }

    fn local(&self, id: &NodeId) -> Option<NodeRecord> {
        self.0.local(*id)
    }

    fn apply(&mut self, _records: Vec<NodeRecord>) {
        unreachable!("next_saves is read-only")
    }

    fn clear_unsent(&mut self, _id: &NodeId) {
        unreachable!("next_saves is read-only")
    }

    fn base(&self, id: &NodeId) -> Option<(String, NodeRecord)> {
        self.0.base(*id)
    }

    fn set_base(&mut self, _id: &NodeId, _etag: String, _record: NodeRecord) {
        unreachable!("next_saves is read-only")
    }

    fn cursor(&self) -> Option<String> {
        self.0.cursor()
    }

    fn set_cursor(&mut self, _cursor: String) {
        unreachable!("next_saves is read-only")
    }

    fn aux_unsent(&self) -> bool {
        self.0.prefs_unsent()
    }

    fn local_aux(&self) -> PrefsRecord {
        self.0.local_prefs()
    }

    fn aux_base(&self) -> Option<(String, PrefsRecord)> {
        self.0.prefs_base()
    }
}

struct StoreMut<'a>(&'a mut dyn RecordStore);

impl treeloom::engine::RecordStore<NodeId, NodeRecord, PrefsRecord> for StoreMut<'_> {
    fn unsent(&self, limit: usize) -> Vec<NodeId> {
        self.0.unsent(limit)
    }

    fn local(&self, id: &NodeId) -> Option<NodeRecord> {
        self.0.local(*id)
    }

    fn apply(&mut self, records: Vec<NodeRecord>) {
        self.0.apply(records);
    }

    fn clear_unsent(&mut self, id: &NodeId) {
        self.0.clear_unsent(*id);
    }

    fn base(&self, id: &NodeId) -> Option<(String, NodeRecord)> {
        self.0.base(*id)
    }

    fn set_base(&mut self, id: &NodeId, etag: String, record: NodeRecord) {
        self.0.set_base(*id, etag, record);
    }

    fn cursor(&self) -> Option<String> {
        self.0.cursor()
    }

    fn set_cursor(&mut self, cursor: String) {
        self.0.set_cursor(cursor);
    }

    fn keep_lost(&mut self, id: &NodeId, field: &str, value: String) {
        self.0.keep_lost(*id, field, value);
    }

    fn aux_unsent(&self) -> bool {
        self.0.prefs_unsent()
    }

    fn local_aux(&self) -> PrefsRecord {
        self.0.local_prefs()
    }

    fn apply_aux(&mut self, merged: PrefsRecord) {
        self.0.apply_prefs(merged);
    }

    fn clear_aux_unsent(&mut self) {
        self.0.clear_prefs_unsent();
    }

    fn aux_base(&self) -> Option<(String, PrefsRecord)> {
        self.0.prefs_base()
    }

    fn set_aux_base(&mut self, etag: String, record: PrefsRecord) {
        self.0.set_prefs_base(etag, record);
    }
}

/// How the backend answered one save.
pub type SaveResult = treeloom::wire::SaveResult<Envelope>;

/// Records fetched since a cursor.
pub type ChangeBatch = treeloom::wire::ChangeBatch<Envelope>;

/// The sync engine for one outline and one backend.
#[derive(Debug, Default)]
pub struct Engine(treeloom::engine::Engine<NodeId, NodeRecord, PrefsRecord>);

impl Engine {
    pub fn new() -> Self {
        Self::default()
    }

    /// The next records to save, at most `limit`, each with the version it was last seen at.
    pub fn next_saves(&mut self, store: &dyn RecordStore, limit: usize) -> Vec<Envelope> {
        let store_ref = StoreRef(store);
        self.0.next_saves(&store_ref, &FlowieCodec, limit)
    }

    /// The backend answered saves.
    pub fn on_saved(&mut self, store: &mut dyn RecordStore, results: Vec<SaveResult>) {
        let mut store_mut = StoreMut(store);
        self.0.on_saved(&mut store_mut, &FlowieCodec, results);
    }

    /// Records fetched from the backend: merge them in. Returns the ids that changed here: a
    /// version this device already has (its own save, coming back in the change feed) is
    /// skipped.
    pub fn on_fetched(&mut self, store: &mut dyn RecordStore, batch: ChangeBatch) -> Vec<NodeId> {
        let mut store_mut = StoreMut(store);
        self.0.on_fetched(&mut store_mut, &FlowieCodec, batch)
    }
}

/// A backend that the engine pulls from and pushes to on its own schedule: the self-hosted
/// server over HTTP, or [`crate::MemoryServer`]. (CloudKit drives the engine itself instead.)
pub trait Backend {
    /// Save records conditionally (each from the version it was last seen at).
    fn modify(&mut self, saves: Vec<Envelope>) -> Result<Vec<SaveResult>, String>;
    /// Records saved after `cursor`, oldest first.
    fn changes(&mut self, cursor: Option<&str>, limit: usize) -> Result<ChangeBatch, String>;
    /// How long `changes` may wait on the backend while nothing is new (long polling), for
    /// backends that can.
    fn set_wait(&mut self, _wait: std::time::Duration) {}
    /// Whether the backend has the image file `name` (`<sha256>.<ext>`).
    fn has_blob(&mut self, _name: &str) -> Result<bool, String> {
        Err("this backend keeps no image files".into())
    }
    /// Store an image file under its name, which the backend may check against the bytes.
    fn put_blob(&mut self, _name: &str, _bytes: Vec<u8>) -> Result<(), String> {
        Err("this backend keeps no image files".into())
    }
    /// The image file `name`; `None` if the backend doesn't have it.
    fn get_blob(&mut self, _name: &str) -> Result<Option<Vec<u8>>, String> {
        Err("this backend keeps no image files".into())
    }
}

struct BackendMut<'a>(&'a mut dyn Backend);

impl treeloom::engine::Backend<Envelope> for BackendMut<'_> {
    fn modify(&mut self, saves: Vec<Envelope>) -> Result<Vec<SaveResult>, String> {
        self.0.modify(saves)
    }

    fn changes(&mut self, cursor: Option<&str>, limit: usize) -> Result<ChangeBatch, String> {
        self.0.changes(cursor, limit)
    }

    fn set_wait(&mut self, wait: std::time::Duration) {
        self.0.set_wait(wait);
    }

    fn has_blob(&mut self, name: &str) -> Result<bool, String> {
        self.0.has_blob(name)
    }

    fn put_blob(&mut self, name: &str, bytes: Vec<u8>) -> Result<(), String> {
        self.0.put_blob(name, bytes)
    }

    fn get_blob(&mut self, name: &str) -> Result<Option<Vec<u8>>, String> {
        self.0.get_blob(name)
    }
}

/// One round with a pull-style backend: send everything waiting here, then fetch everything
/// new. A transport error ends the round; what was in flight is sent again next time.
pub fn sync_once(engine: &mut Engine, store: &mut dyn RecordStore, backend: &mut dyn Backend, batch: usize) -> Result<SyncReport, String> {
    let mut store_mut = StoreMut(store);
    let mut backend_mut = BackendMut(backend);
    treeloom::engine::sync_once(&mut engine.0, &mut store_mut, &FlowieCodec, &mut backend_mut, batch)
}

impl Backend for crate::MemoryServer {
    fn modify(&mut self, saves: Vec<Envelope>) -> Result<Vec<SaveResult>, String> {
        Ok(crate::MemoryServer::modify(self, saves))
    }

    fn changes(&mut self, cursor: Option<&str>, limit: usize) -> Result<ChangeBatch, String> {
        Ok(crate::MemoryServer::changes(self, cursor, limit))
    }

    fn has_blob(&mut self, name: &str) -> Result<bool, String> {
        Ok(self.blobs.contains_key(name))
    }

    fn put_blob(&mut self, name: &str, bytes: Vec<u8>) -> Result<(), String> {
        self.blobs.insert(name.to_string(), bytes);
        Ok(())
    }

    fn get_blob(&mut self, name: &str) -> Result<Option<Vec<u8>>, String> {
        Ok(self.blobs.get(name).cloned())
    }
}
