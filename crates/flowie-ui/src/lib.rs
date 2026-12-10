//! Flowie's UI foundation, the bottom layers of the app (see `docs/dev/workspace.md`, "Module
//! layering"): localization (`t!`), the platform seam, command schema data, image decoding,
//! visual tokens and controls, text editing helpers, components and typed config. Nothing here
//! can import the app's pages, services or shell: the crate graph enforces it.

pub mod build_info;
pub mod command_schema;
pub mod components;
pub mod config;
pub mod i18n;
pub mod image;
pub mod platform;
pub mod text;
pub mod ui;
