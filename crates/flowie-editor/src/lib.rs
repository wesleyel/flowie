//! Editing logic shared by Flowie's front ends. No GPUI: only the model crates.

pub mod heights;
pub mod reconcile;
pub mod state;

pub use state::{BlockSel, DropTarget, Inline, InlineKind, Target};
