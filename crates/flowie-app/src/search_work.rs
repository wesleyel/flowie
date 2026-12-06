//! Cooperative outline searches. The tree stays owned by the session and the input handler
//! only creates a cursor. Dropping the returned task cancels work for superseded input.

use std::time::Duration;

use crate::platform::Instant;
use gpui::{Context, Task};

pub(crate) const LARGE_OUTLINE: usize = 4096;

/// Share the foreground executor with typing, composition and paint between batches.
pub(crate) fn schedule<T: 'static>(cx: &Context<T>, mut step: impl FnMut(&mut T, &mut Context<T>) -> bool + 'static) -> Task<()> {
    let this = cx.weak_entity();
    let mut app = cx.to_async();
    cx.foreground_executor().spawn_when_idle(Some(Duration::from_millis(16)), async move {
        while !this.update(&mut app, &mut step).unwrap_or(true) {
            // Poll the next slice in a fresh idle callback, so input and paint can run first.
            let mut yielded = false;
            std::future::poll_fn(|cx| {
                if yielded {
                    return std::task::Poll::Ready(());
                }
                yielded = true;
                cx.waker().wake_by_ref();
                std::task::Poll::Pending
            })
            .await;
        }
    })
}

#[cfg(test)]
pub(crate) fn large_test_tree() -> flowie_core::Tree {
    use flowie_core::{Node, NodeId, Tree, ROOT};
    Tree::from_nodes((1..=LARGE_OUTLINE).map(|index| {
        let mut n = Node::new(NodeId(index as u128), ROOT, format!("{index:04}"));
        n.text = format!("item {index}");
        n
    }))
}

pub(crate) fn run_slice(mut advance: impl FnMut(usize) -> bool) -> bool {
    let start = Instant::now();
    loop {
        if advance(512) {
            return true;
        }
        if start.elapsed() >= Duration::from_millis(4) {
            return false;
        }
    }
}
