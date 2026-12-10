//! Browser image access for `DocumentSession`: the in-memory image cache backs
//! the outline's image folder, if any. `native.rs` exposes the same functions.

use flowie_core::images::BlobInfo;
use flowie_doc::Workspace;
use gpui::ImageSource;

use crate::services::session::image_error;
use flowie_ui::platform::web::images;

pub fn store(ws: &Workspace, bytes: &[u8]) -> Result<BlobInfo, String> {
    match &ws.image_dir {
        Some(dir) => dir.put(bytes).map_err(image_error),
        None => images::store_bytes(bytes).map_err(image_error),
    }
}

pub fn has(ws: &Workspace, name: &str) -> bool {
    ws.image_dir.as_ref().is_some_and(|d| d.has(name)) || images::has_cached(name)
}

pub fn read(ws: &Workspace, name: &str) -> Option<Vec<u8>> {
    if let Some(dir) = &ws.image_dir {
        return dir.read(name).ok();
    }
    images::read_cached(name)
}

pub fn source(ws: &Workspace, name: &str) -> Option<ImageSource> {
    images::source(ws, name)
}
