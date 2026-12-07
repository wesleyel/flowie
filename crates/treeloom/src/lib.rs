//! IO-free Hybrid Logical Clocks, movable-tree CRDT topology settlement, and a
//! base-aware field-level LWW sync engine.
//!
//! `treeloom` provides three composable layers with zero IO or async runtime dependencies
//! (compatible with native, headless, and `wasm32-unknown-unknown` targets):
//!
//! 1. **Hybrid Logical Clocks ([`hlc`])**: [`Hlc`] (48-bit wall ms, 16-bit counter, 64-bit
//!    actor) with lexicographically ordered 16-byte binary and `wall12-counter4-actor16`
//!    hex wire encodings, monotonic [`HlcClock`], and compact per-field [`Clocks<N>`].
//! 2. **Movable-tree CRDT topology ([`topology`])**: deterministic cycle breaking
//!    ([`topology::undo_cycles`]), waiting-vs-purged parent resolution
//!    ([`topology::view_parent`]), bottom-up HLC revival ([`topology::revivals`]),
//!    trash boundary queries, and a ready-to-use [`MovableTree`].
//! 3. **Field-level LWW sync ([`merge`], [`wire`], [`engine`], [`memory`])**: deterministic
//!    [`Reg<T>`] merging with 3-way conflict preservation ([`lost_reg`]), opaque
//!    [`Envelope`]s, an IO-free [`Engine`], and an in-memory [`MemoryServer`].
//!
//! # Quickstart
//!
//! ```
//! use treeloom::{HlcClock, MovableTree, TreeRecord};
//!
//! let mut clock = HlcClock::new(1);
//! let t1 = clock.tick(1000);
//! let t2 = clock.tick(1000);
//! assert!(t2 > t1);
//!
//! // Concurrent moves forming a cycle (A under B, B under A):
//! // `t2 > t1`, so B's move is undone back to its `moved_from` (root = 0).
//! let mut tree = MovableTree::<u64, &str>::new(0);
//! tree.insert(TreeRecord {
//!     id: 1,
//!     parent: 2,
//!     moved_from: 0,
//!     rank: "a0".into(),
//!     pos_at: t1,
//!     created_at: t1,
//!     deleted_at: None,
//!     value: "A",
//! });
//! tree.insert(TreeRecord {
//!     id: 2,
//!     parent: 1,
//!     moved_from: 0,
//!     rank: "a1".into(),
//!     pos_at: t2,
//!     created_at: t1,
//!     deleted_at: None,
//!     value: "B",
//! });
//! assert_eq!(tree.parent(2), Some(0));
//! assert_eq!(tree.parent(1), Some(2));
//! assert_eq!(tree.descendants(0), vec![2, 1]);
//! ```

pub mod engine;
pub mod hlc;
pub mod memory;
pub mod merge;
pub mod topology;
pub mod wire;

pub use engine::{sync_once, Backend, Engine, EnvelopeCodec, JsonRecordCodec, RecordStore, SyncRecord, SyncReport};
pub use hlc::{Clocks, Hlc, HlcClock, REMOVED, WALL_MASK};
pub use memory::MemoryServer;
pub use merge::{later, lost_reg, merge_extra, merge_reg, merge_reg_map, Position, Reg};
pub use topology::{MovableTree, PurgedSet, RecordMap, TopologyIndex, TopologyNode, TreeRecord};
pub use wire::{ChangeBatch, Envelope, ModifyRequest, ModifyResponse, SaveResult, WireEnvelope, VERSION};
