//! Standalone sync engine, LWW merge laws, 3-way conflict preservation, and convergence tests.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use proptest::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use treeloom::{
    later, lost_reg, merge_extra, merge_reg, merge_reg_map, sync_once, Engine, Hlc, HlcClock, JsonRecordCodec, MemoryServer, RecordStore,
    Reg, SyncRecord,
};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct DocRecord {
    id: u64,
    text: Option<Reg<String>>,
    tags: BTreeMap<String, Reg<String>>,
    removed: Option<Hlc>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

impl DocRecord {
    fn tombstone(id: u64, at: Hlc) -> Self {
        Self { id, text: None, tags: BTreeMap::new(), removed: Some(at), extra: Map::new() }
    }

    fn latest_write(&self) -> Option<Hlc> {
        self.text.as_ref().map(|r| r.at).into_iter().chain(self.tags.values().map(|r| r.at)).max()
    }

    fn exists(&self) -> bool {
        match (self.latest_write(), self.removed) {
            (None, _) => false,
            (Some(_), None) => true,
            (Some(w), Some(r)) => w > r,
        }
    }
}

impl SyncRecord for DocRecord {
    fn merge(&self, other: &Self) -> Self {
        Self {
            id: self.id,
            text: later(&self.text, &other.text),
            tags: merge_reg_map(&self.tags, &other.tags),
            removed: self.removed.max(other.removed),
            extra: merge_extra(&self.extra, &other.extra),
        }
    }

    fn lost_values(&self, local: &Self, remote: &Self) -> Vec<(&'static str, String)> {
        lost_reg(self.text.as_ref(), local.text.as_ref(), remote.text.as_ref()).into_iter().map(|v| ("text", v)).collect()
    }
}

#[derive(Default)]
struct MemDocStore {
    records: HashMap<u64, DocRecord>,
    purged: HashMap<u64, Hlc>,
    outbox: BTreeSet<u64>,
    bases: HashMap<u64, (String, DocRecord)>,
    cursor: Option<String>,
    lost: Vec<(u64, String, String)>,
    clock: HlcClock,
}

impl MemDocStore {
    fn new(actor: u64) -> Self {
        Self { clock: HlcClock::new(actor), ..Self::default() }
    }

    fn write_text(&mut self, id: u64, millis: i64, text: &str) {
        let at = self.clock.tick(millis);
        self.purged.remove(&id);
        let rec =
            self.records.entry(id).or_insert_with(|| DocRecord { id, text: None, tags: BTreeMap::new(), removed: None, extra: Map::new() });
        rec.text = Some(Reg::new(text.to_string(), at));
        self.outbox.insert(id);
    }

    fn remove(&mut self, id: u64, millis: i64) {
        let at = self.clock.tick(millis);
        self.records.remove(&id);
        self.purged.insert(id, at);
        self.outbox.insert(id);
    }
}

impl RecordStore<u64, DocRecord> for MemDocStore {
    fn unsent(&self, limit: usize) -> Vec<u64> {
        self.outbox.iter().copied().take(limit).collect()
    }

    fn local(&self, id: &u64) -> Option<DocRecord> {
        self.records.get(id).cloned().or_else(|| self.purged.get(id).map(|&at| DocRecord::tombstone(*id, at)))
    }

    fn apply(&mut self, records: Vec<DocRecord>) {
        for rec in records {
            if let Some(r) = &rec.text {
                self.clock.observe(r.at);
            }
            if let Some(r) = rec.removed {
                self.clock.observe(r);
            }
            if rec.exists() {
                self.purged.remove(&rec.id);
                self.records.insert(rec.id, rec);
            } else if let Some(at) = rec.removed {
                self.records.remove(&rec.id);
                let merged = self.purged.get(&rec.id).map_or(at, |p| (*p).max(at));
                self.purged.insert(rec.id, merged);
            }
        }
    }

    fn clear_unsent(&mut self, id: &u64) {
        self.outbox.remove(id);
    }

    fn base(&self, id: &u64) -> Option<(String, DocRecord)> {
        self.bases.get(id).cloned()
    }

    fn set_base(&mut self, id: &u64, etag: String, record: DocRecord) {
        self.bases.insert(*id, (etag, record));
    }

    fn cursor(&self) -> Option<String> {
        self.cursor.clone()
    }

    fn set_cursor(&mut self, cursor: String) {
        self.cursor = Some(cursor);
    }

    fn keep_lost(&mut self, id: &u64, field: &str, value: String) {
        self.lost.push((*id, field.to_string(), value));
    }
}

#[test]
fn engine_sync_once_preserves_lost_text_on_conflict() {
    let codec = JsonRecordCodec::<u64>::new("doc");
    let mut server = MemoryServer::new();
    let (mut a, mut ea) = (MemDocStore::new(1), Engine::new());
    let (mut b, mut eb) = (MemDocStore::new(2), Engine::new());

    a.write_text(1, 1000, "v0");
    let rep = sync_once(&mut ea, &mut a, &codec, &mut server, 50).unwrap();
    assert!(rep.settled);
    sync_once(&mut eb, &mut b, &codec, &mut server, 50).unwrap();

    // Concurrent edits: b writes later, so a's text is preserved as lost when b saves and conflicts.
    a.write_text(1, 2000, "from a");
    b.write_text(1, 3000, "from b");

    sync_once(&mut ea, &mut a, &codec, &mut server, 50).unwrap();
    sync_once(&mut eb, &mut b, &codec, &mut server, 50).unwrap();
    sync_once(&mut ea, &mut a, &codec, &mut server, 50).unwrap();

    assert_eq!(a.records[&1].text.as_ref().unwrap().v, "from b");
    assert_eq!(b.records[&1].text.as_ref().unwrap().v, "from b");
    assert_eq!(b.lost, [(1, "text".to_string(), "from a".to_string())]);
    assert!(a.lost.is_empty());

    // Remove and confirm tombstone converges while keeping base fields for a later write.
    a.remove(1, 4000);
    sync_once(&mut ea, &mut a, &codec, &mut server, 50).unwrap();
    sync_once(&mut eb, &mut b, &codec, &mut server, 50).unwrap();
    assert!(!a.records.contains_key(&1) && !b.records.contains_key(&1));
    assert_eq!(a.purged, b.purged);
    assert_eq!(a.bases[&1].1.text.as_ref().unwrap().v, "from b");
}

fn arb_hlc() -> impl Strategy<Value = Hlc> {
    (0u64..3, 0u16..2, 0u64..2).prop_map(|(wall, counter, actor)| Hlc { wall, counter, actor })
}

fn arb_reg() -> impl Strategy<Value = Reg<String>> {
    ("[abc]{0,2}", arb_hlc()).prop_map(|(v, at)| Reg { v, at })
}

fn arb_doc() -> impl Strategy<Value = DocRecord> {
    (
        proptest::option::of(arb_reg()),
        proptest::collection::btree_map("[xy]", arb_reg(), 0..3),
        proptest::option::of(arb_hlc()),
        proptest::collection::btree_map("[pq]", 0u8..3, 0..2),
    )
        .prop_map(|(text, tags, removed, extra)| DocRecord {
            id: 42,
            text,
            tags,
            removed,
            extra: extra.into_iter().map(|(k, v)| (k, Value::from(v))).collect(),
        })
}

proptest! {
    #[test]
    fn reg_and_record_merges_are_semilattice_even_with_equal_clocks(
        a in arb_doc(),
        b in arb_doc(),
        c in arb_doc(),
        r1 in arb_reg(),
        r2 in arb_reg(),
        r3 in arb_reg(),
    ) {
        prop_assert_eq!(merge_reg(&r1, &r2), merge_reg(&r2, &r1));
        prop_assert_eq!(merge_reg(&merge_reg(&r1, &r2), &r3), merge_reg(&r1, &merge_reg(&r2, &r3)));
        prop_assert_eq!(merge_reg(&r1, &r1), r1.clone());

        prop_assert_eq!(a.merge(&b), b.merge(&a));
        prop_assert_eq!(a.merge(&b).merge(&c), a.merge(&b.merge(&c)));
        prop_assert_eq!(a.merge(&a), a.clone());

        // Check lost_reg complements merge_reg when clocks tie.
        if let Some(lost) = lost_reg(None, Some(&r1), Some(&r2)) {
            let winner = merge_reg(&r1, &r2);
            prop_assert_ne!(&lost, &winner.v);
            prop_assert_eq!(lost_reg(None, Some(&r2), Some(&r1)), Some(lost));
        }
    }
}
