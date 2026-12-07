# treeloom

IO-free **Hybrid Logical Clocks**, **movable-tree CRDT topology settlement**, and a **base-aware field-level LWW sync engine** in Rust.

`treeloom` has no IO, thread, or async-runtime dependencies (`serde` + `serde_json` only), making it suitable for desktop apps, sync servers, mobile FFI cores, and `wasm32-unknown-unknown` browser clients.

> **Note:** Extracted from [Flowie](https://github.com/wesleyel/flowie).

## Architecture

1. **Hybrid Logical Clocks (`treeloom::hlc`)**
   - `Hlc { wall, counter, actor }`: 48-bit millisecond wall clock, 16-bit counter, and 64-bit actor id.
   - Lexicographically order-preserving **16-byte big-endian binary encoding** (`to_bytes` / `from_bytes`) and **fixed-width hex wire format** (`wall12-counter4-actor16` via `to_wire` / `from_wire`), keeping 64-bit actor ids exact in JSON/JavaScript.
   - `HlcClock`: monotonic clock issuing ticks and catching up on `observe`.
   - `Clocks<const N: usize>`: compact per-field clock table (shares one `base` inline until a field diverges, with sparse binary encoding `created[16] + (idx_u8, hlc[16])*`).

2. **Movable-Tree CRDT Topology (`treeloom::topology`)**
   - Parameterized over `Id: Copy + Eq + Ord + Hash` and `S: BuildHasher` so callers can plug in custom hashers without extra allocations.
   - **Deterministic cycle breaking (`undo_cycles`)**: walks ids in `Ord` order, detects parent cycles, and undoes the move with maximum `(pos_at, id)` back to `moved_from` on its first undo (when `moved_from` is live and `!= id`), else to `root`, repeating until acyclic.
   - **Waiting vs. purged parent resolution (`view_parent`)**: records whose parent has not arrived yet wait hidden (`None`); records whose parent is in the purged tombstone set surface at `root` (`Some(root)`).
   - **Bottom-up HLC revival (`revivals`)**: computes subtree `newest_live` `created_at` bottom-up; a soft-deleted node (`Some(del_hlc)`) is revived iff an unhidden non-deleted descendant has `created_at > del_hlc`.
   - **Sibling order & Trash boundaries**: deterministic `(rank, id)` sibling sorting, outermost standing deletions (`trashed`), and `trashed_subtree` (stopping at nested standing deletions).
   - Includes a ready-to-use `MovableTree<Id, V, S>` and `TopologyIndex<Id, S>`.

3. **Base-Aware LWW Sync Engine (`treeloom::merge`, `treeloom::wire`, `treeloom::engine`, `treeloom::memory`)**
   - `Reg<T>` and `Position<Id>` registers with deterministic JSON tie-breaking in `later` / `merge_reg` / `merge_reg_map` / `merge_extra` so merges are commutative, associative, and idempotent.
   - `lost_reg`: 3-way conflict preservation returning the losing value when both local and remote wrote distinct values after `base`.
   - `Envelope<K>`, `SaveResult<E>`, `ChangeBatch<E>`: opaque JSON envelopes with optimistic-concurrency `etag`s and forward-compatible `extra` fields.
   - `Engine`, `RecordStore`, `Backend`, `sync_once`, and `MemoryServer`: IO-free push/pull state machine that merges outgoing writes with the last-seen `base` so conditional saves never overwrite unseen remote writes or drop tombstones.

## Quickstart

### Movable-Tree Topology Settlement

```rust
use treeloom::{HlcClock, MovableTree, TreeRecord};

let mut clock = HlcClock::new(1);
let t1 = clock.tick(1_000);
let t2 = clock.tick(1_000);

let mut tree = MovableTree::<u64, &str>::new(0);
tree.insert(TreeRecord {
    id: 1,
    parent: 2,
    moved_from: 0,
    rank: "a0".into(),
    pos_at: t1,
    created_at: t1,
    deleted_at: None,
    value: "A",
});
tree.insert(TreeRecord {
    id: 2,
    parent: 1,
    moved_from: 0,
    rank: "a1".into(),
    pos_at: t2,
    created_at: t1,
    deleted_at: None,
    value: "B",
});

// Concurrent cycle broken deterministically: B's later move (t2) is undone to root (0).
assert_eq!(tree.parent(2), Some(0));
assert_eq!(tree.parent(1), Some(2));
assert_eq!(tree.descendants(0), vec![2, 1]);
```

### Headless Sync Engine

Implement `SyncRecord` and `RecordStore` for your local state and drive `sync_once` (or `Engine::next_saves` / `on_saved` / `on_fetched` directly) against any `Backend` or `MemoryServer`:

```rust
use serde::{Deserialize, Serialize};
use treeloom::{later, Engine, Hlc, JsonRecordCodec, MemoryServer, Reg, SyncRecord};

#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Note {
    id: u64,
    body: Option<Reg<String>>,
    removed: Option<Hlc>,
}

impl SyncRecord for Note {
    fn merge(&self, other: &Self) -> Self {
        Self {
            id: self.id,
            body: later(&self.body, &other.body),
            removed: self.removed.max(other.removed),
        }
    }
}

let _codec = JsonRecordCodec::<u64>::new("note");
let _engine = Engine::<u64, Note>::new();
let _server = MemoryServer::new();
```

## Targets

- Native (`std`)
- `wasm32-unknown-unknown` (no default OS threads or clocks required)

## License

Dual-licensed under `MIT OR Apache-2.0`. See [LICENSE-MIT](LICENSE-MIT) and [LICENSE-APACHE](LICENSE-APACHE).
