//! Synthetic undo-only heap measurement. Keep the counter in its own test executable.
//! cargo test -p flowie-core --test history_memory -- --ignored --nocapture

use std::time::Instant;

use flowie_bench_support::{live_bytes, CountingAllocator};
use flowie_core::{BlockKind, History, HistoryKind, Tree, ROOT};

#[global_allocator]
static ALLOC: CountingAllocator = CountingAllocator::new();

#[test]
#[ignore = "manual 2,000-step history measurement; no user data"]
fn retained_undo_heap() {
    for (width, seal) in [(80, false), (20_000, false), (20_000, true)] {
        let mut t = Tree::new();
        let prefix = "a".repeat(width - 4);
        let version = |n: usize| format!("{prefix}{n:04}");
        let id = t.create_at(ROOT, 0, &version(0));
        t.set_kind(id, BlockKind::Code);
        t.take_journal();
        let mut h = History::new();
        let start = Instant::now();
        for n in 1..=2000 {
            t.set_text(id, &version(n));
            h.commit(&mut t, HistoryKind::Typing(id), None, None);
            if seal {
                h.seal();
            }
        }
        let elapsed = start.elapsed();
        let with_history = live_bytes();
        drop(h);
        let retained = with_history - live_bytes();
        assert_eq!(t.node(id).text, version(2000));
        println!("{width} B, seal={seal}: {retained} live history bytes, {elapsed:?} for 2,000 edits");
    }
}
