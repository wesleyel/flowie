//! Desktop image access for `DocumentSession`: every image lives in the
//! outline's image folder. `web.rs` exposes the same functions.

use flowie_core::images::BlobInfo;
use flowie_doc::Workspace;
use gpui::ImageSource;

use crate::services::session::image_error;
use flowie_ui::i18n::t;

pub fn store(ws: &Workspace, bytes: &[u8]) -> Result<BlobInfo, String> {
    match &ws.image_dir {
        Some(dir) => dir.put(bytes).map_err(image_error),
        None => Err(t!("image.no_folder").to_string()),
    }
}

pub fn has(ws: &Workspace, name: &str) -> bool {
    ws.image_dir.as_ref().is_some_and(|d| d.has(name))
}

pub fn read(ws: &Workspace, name: &str) -> Option<Vec<u8>> {
    ws.image_dir.as_ref()?.read(name).ok()
}

pub fn source(ws: &Workspace, name: &str) -> Option<ImageSource> {
    Some(ImageSource::from(ws.image_dir.as_ref()?.path(name)?))
}
