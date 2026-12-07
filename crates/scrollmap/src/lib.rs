//! Variable-height virtual list mapping and optional GPUI overlay scrollbar.
//!
//! `scrollmap` splits virtualized scrolling into two layers:
//!
//! - **Pure math (always available, zero dependencies, `wasm32`-ready)**:
//!   - [`Fenwick`]: `f64` Fenwick tree (binary indexed tree) for $O(\log n)$ prefix sums, point
//!     height updates, and pixel-to-item binary search without `f32` precision loss on tall
//!     documents.
//!   - [`HeightMap`] & [`ScrollTarget`]: virtual-list height map with drag-freeze anti-jitter
//!     buffering and range [`splice`](HeightMap::splice) support.
//!   - [`wrap_lines`]: word- and CJK-aware line-wrap counter for fast height prediction.
//!   - [`ScrollModel`]: framework-agnostic scroll model trait for custom scroll containers.
//! - **GPUI integration (`feature = "gpui"`)**:
//!   - [`gpui`] module providing macOS-style overlay [`gpui::scrollbar`] and [`gpui::ScrollArea`],
//!     [`gpui::ScrollbarStyle`], [`gpui::Source`], and `ListState` ↔ [`HeightMap`] helpers.

mod heights;

#[cfg(feature = "gpui")]
pub mod gpui;

pub use heights::{wrap_lines, Fenwick, HeightMap, ScrollTarget};

/// A scroll position managed by the caller (such as a [`HeightMap`]-backed virtual list) for
/// content whose full height the scrolling widget cannot know on its own.
pub trait ScrollModel {
    /// How far the content is scrolled from the top, in document pixels (`>= 0`).
    fn top(&self) -> f64;

    /// Maximum scrollable offset (`total_height - viewport_height`, clamped `>= 0`).
    ///
    /// Uses `f64` because document-space offsets on large virtual lists can exceed `f32` precision.
    fn max(&self) -> f64;

    /// Scroll to `top` (the caller clamps to `0.0..=max`).
    fn set_top(&self, top: f64);

    /// Called when a scrollbar thumb drag starts (`true`) or ends (`false`).
    ///
    /// Implementations backed by a [`HeightMap`] typically forward this to
    /// [`HeightMap::freeze`] so background measurements do not shift the thumb mid-drag.
    fn drag(&self, _on: bool) {}

    /// Optional monotonic `(scroll_epoch, reset_epoch)` for callers whose `top`/`max` can shift
    /// during background height refinement.
    ///
    /// - Bumping `scroll_epoch` wakes the overlay scrollbar and updates its displayed metrics.
    /// - Bumping `reset_epoch` refreshes displayed metrics silently without waking a hidden bar.
    /// - Background drift while the thumb is lingering keeps the displayed thumb steady.
    fn activity(&self) -> Option<(u64, u64)> {
        None
    }
}
