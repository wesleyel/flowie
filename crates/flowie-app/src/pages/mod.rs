//! The Settings, Trash and What's New pages. The outline page (`node_page`) and the page
//! abstraction (`Page`, `PageEvent`, `PageRoute`, shared metrics) live in `flowie-outline` and are
//! re-exported here, so `crate::pages::…` paths keep working.

pub mod settings;
pub mod trash;
pub mod whats_new;

pub use flowie_outline::*;
