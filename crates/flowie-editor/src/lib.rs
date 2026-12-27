//! Editing logic shared by Flowie's front ends. No GPUI: only the model crates.

pub mod backlinks;
pub mod capsule;
pub mod clipboard;
pub mod display_pos;
pub mod heights;
pub mod math_context;
pub mod page_model;
pub mod page_refresh;
pub mod reconcile;
pub mod rich_edit;
pub mod row_find;
pub mod selection_format;
pub mod slash;
pub mod state;

pub use state::{BlockSel, DropTarget, Inline, InlineKind, Target};
