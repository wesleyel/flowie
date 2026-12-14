//! Browser image access for `DocumentSession`: an in-memory image cache backed
//! by OPFS storage when the outline has no local image folder. `native.rs`
//! exposes the same `store`, `has`, `read`, and `source` functions.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use flowie_core::images::{self, BlobInfo, ImageError};
use flowie_doc::Workspace;
use flowie_sync::blob_name;
use gpui::{ImageFormat, ImageSource};

use crate::services::session::image_error;
use crate::services::web_opfs as opfs;

thread_local! {
    static IMAGES: RefCell<HashMap<String, (Vec<u8>, Arc<gpui::Image>)>> = RefCell::new(HashMap::new());
}

fn image_format(mime: &str) -> ImageFormat {
    match mime {
        "image/jpeg" => ImageFormat::Jpeg,
        "image/gif" => ImageFormat::Gif,
        "image/webp" => ImageFormat::Webp,
        "image/svg+xml" => ImageFormat::Svg,
        _ => ImageFormat::Png,
    }
}

fn insert_image_cache(info: &BlobInfo, bytes: Vec<u8>) {
    let gpui_img = Arc::new(gpui::Image::from_bytes(image_format(&info.mime), bytes.clone()));
    IMAGES.with(|map| {
        map.borrow_mut().entry(info.name.clone()).or_insert((bytes, gpui_img));
    });
}

pub fn clear_cache() {
    IMAGES.with(|map| map.borrow_mut().clear());
}

pub fn preload() {
    let entries = opfs::js_take_images();
    for entry in entries.iter() {
        let Ok(name_val) = js_sys::Reflect::get(&entry, &"name".into()) else { continue };
        let Some(name) = name_val.as_string() else { continue };
        let Ok(bytes_val) = js_sys::Reflect::get(&entry, &"bytes".into()) else { continue };
        let bytes = js_sys::Uint8Array::new(&bytes_val).to_vec();
        if let Ok(info) = images::info(&bytes) {
            if info.name == name {
                insert_image_cache(&info, bytes);
            }
        }
    }
}

/// Validate and store an image in memory and persist it asynchronously via OPFS.
fn store_bytes(bytes: &[u8]) -> Result<BlobInfo, ImageError> {
    let info = images::info(bytes)?;
    let is_new = IMAGES.with(|map| !map.borrow().contains_key(&info.name));
    if is_new {
        insert_image_cache(&info, bytes.to_vec());
        opfs::js_save_image(&info.name, bytes);
    }
    Ok(info)
}

pub fn has_cached(name: &str) -> bool {
    IMAGES.with(|map| map.borrow().contains_key(name))
}

pub fn read_cached(name: &str) -> Option<Vec<u8>> {
    IMAGES.with(|map| map.borrow().get(name).map(|(b, _)| b.clone()))
}

pub fn keep_remote(bytes: &[u8], remote: &str) -> Option<BlobInfo> {
    match images::info(bytes) {
        Ok(info) if blob_name(&info.name) == remote => store_bytes(bytes).ok(),
        _ => None,
    }
}

pub fn store(ws: &Workspace, bytes: &[u8]) -> Result<BlobInfo, String> {
    match &ws.image_dir {
        Some(dir) => dir.put(bytes).map_err(image_error),
        None => store_bytes(bytes).map_err(image_error),
    }
}

pub fn has(ws: &Workspace, name: &str) -> bool {
    ws.image_dir.as_ref().is_some_and(|d| d.has(name)) || has_cached(name)
}

pub fn read(ws: &Workspace, name: &str) -> Option<Vec<u8>> {
    if let Some(dir) = &ws.image_dir {
        return dir.read(name).ok();
    }
    read_cached(name)
}

pub fn source(ws: &Workspace, name: &str) -> Option<ImageSource> {
    if let Some(dir) = &ws.image_dir {
        return Some(ImageSource::from(dir.path(name)?));
    }
    if let Some(img) = IMAGES.with(|map| map.borrow().get(name).map(|(_, img)| Arc::clone(img))) {
        return Some(ImageSource::Image(img));
    }
    if images::is_name(name) {
        // Let `img(...).with_fallback(...)` render the missing-image placeholder.
        return Some(ImageSource::from(PathBuf::from(format!("missing:{name}"))));
    }
    None
}
