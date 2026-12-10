//! Canonical user-facing action catalog, structured icons, target argument builders,
//! and keymap engine shared across `flowie-commands`, `flowie-outline`, `flowie-settings`,
//! `flowie-overlays`, and `flowie-shell`.

#[allow(clippy::module_inception)]
pub mod actions;
pub mod icons;
pub mod keymap;
pub mod targets;

pub use actions::{ActionGroup, ActionId, ActionSpec};
pub use targets::{block_kind_arg, block_kinds, color_target, expand_level_target, kind_target, parse_block_kind, wrap_target, COLORS};
