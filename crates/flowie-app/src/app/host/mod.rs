//! Platform host adapters: startup, persistence, file dialogs, image storage,
//! clipboard, and browser extras. The rest of the app calls these modules
//! instead of scattering `#[cfg(target_family = "wasm")]` branches.

use std::path::PathBuf;

#[cfg(not(target_family = "wasm"))]
pub mod desktop;
#[cfg(target_family = "wasm")]
pub mod web;

#[cfg(not(target_family = "wasm"))]
use desktop as imp;
#[cfg(target_family = "wasm")]
use web as imp;

pub use imp::{clipboard, files, images, stars, storage};

/// A file chosen by the user through [`files::pick`].
pub enum PickedFile {
    #[cfg_attr(target_family = "wasm", allow(dead_code))]
    Path(PathBuf),
    #[cfg_attr(not(target_family = "wasm"), allow(dead_code))]
    Bytes { name: String, bytes: Vec<u8> },
}

impl PickedFile {
    pub fn name_path(&self) -> PathBuf {
        match self {
            PickedFile::Path(p) => p.clone(),
            PickedFile::Bytes { name, .. } => PathBuf::from(name),
        }
    }
}

/// Options for opening one or more user-selected files.
pub struct OpenSpec {
    #[cfg_attr(not(target_family = "wasm"), allow(dead_code))]
    pub accept: &'static str,
    #[cfg_attr(target_family = "wasm", allow(dead_code))]
    pub prompt: &'static str,
    pub multiple: bool,
}

/// Options for saving/downloading a file.
pub struct SaveSpec {
    pub file_name: String,
    #[cfg_attr(not(target_family = "wasm"), allow(dead_code))]
    pub mime: &'static str,
}

/// Why [`files::save`] failed after the user chose a destination.
pub enum SaveError {
    Write(String),
    #[cfg_attr(target_family = "wasm", allow(dead_code))]
    Assets(String),
}
