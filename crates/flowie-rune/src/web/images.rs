//! Browser attachments share the workspace's IndexedDB lease. Only verified
//! image bytes cross this boundary, and a blob is usable after transaction
//! completion, never merely after the first successful IndexedDB request.
use std::collections::HashSet;

use flowie_core::images::{self, BlobInfo};
use js_sys::{Promise, Uint8Array};
use wasm_bindgen::{JsCast, prelude::*};
use wasm_bindgen_futures::JsFuture;

use super::message;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(catch, js_namespace = ["globalThis", "__flowieRune"], js_name = readImage)]
    fn read_image(name: &str) -> Result<Promise, JsValue>;
    type ImageBatch;
    #[wasm_bindgen(catch, js_namespace = ["globalThis", "__flowieRune"], js_name = imageBatch)]
    fn image_batch() -> Result<ImageBatch, JsValue>;
    #[wasm_bindgen(method, structural)]
    fn put(this: &ImageBatch, name: &str, bytes: &[u8]);
    #[wasm_bindgen(method, structural)]
    fn done(this: &ImageBatch) -> Promise;
}

async fn checked(name: &str) -> Result<Option<(BlobInfo, Vec<u8>)>, String> {
    if !images::is_name(name) {
        return Err("Invalid image name".into());
    }
    let result = JsFuture::from(read_image(name).map_err(message)?).await.map_err(message)?;
    if result.is_undefined() {
        return Ok(None);
    }
    let data = result.dyn_into::<Uint8Array>().map_err(|_| "Invalid image record")?;
    if data.length() as usize > images::MAX_BYTES {
        return Err(images::ImageError::TooLarge.to_string());
    }
    let bytes = data.to_vec();
    // An interrupted or corrupt local copy must not be uploaded or prevent
    // downloading a fresh copy. An IndexedDB read failure is still an error.
    Ok(images::info(&bytes).ok().filter(|info| info.name == name).map(|info| (info, bytes)))
}

pub(crate) async fn read(name: &str) -> Result<Option<Vec<u8>>, String> {
    Ok(checked(name).await?.map(|(_, bytes)| bytes))
}

/// A previous pull may have written bytes before its batch failed or was
/// stopped. Reconstruct the dimensions for SQLite on the successful retry.
pub(crate) async fn stored(name: &str) -> Result<Option<BlobInfo>, String> {
    Ok(checked(name).await?.map(|(info, _)| info))
}

async fn persist<'name, 'bytes>(images: impl IntoIterator<Item = (&'name str, &'bytes [u8])>) -> Result<(), String> {
    let mut images = images.into_iter().peekable();
    if images.peek().is_none() {
        return Ok(());
    }
    // IndexedDB transactions cease to be active when execution yields. Verify
    // the whole batch first and enqueue every put before the first await.
    let batch = image_batch().map_err(message)?;
    let mut seen = HashSet::new();
    for (name, bytes) in images {
        if seen.insert(name) {
            batch.put(name, bytes);
        }
    }
    JsFuture::from(batch.done()).await.map_err(message)?;
    Ok(())
}

pub(crate) async fn keep_remote(bytes: &[u8], remote: &str) -> Result<Option<BlobInfo>, String> {
    // Match the native sync driver's treatment of unsupported or mismatched
    // downloads. Report storage failures so that sync can retry the write.
    let Ok(info) = images::info(bytes) else { return Ok(None) };
    if flowie_sync::blob_name(&info.name) != remote {
        return Ok(None);
    }
    persist([(info.name.as_str(), bytes)]).await?;
    Ok(Some(info))
}

/// A package supplies the expected name for each image. A picked file gets
/// its canonical name from the content. Keep duplicate rows in input order.
pub(crate) async fn keep<'a>(files: impl IntoIterator<Item = (Option<&'a str>, &'a [u8])>) -> Result<Vec<BlobInfo>, String> {
    let mut entries = Vec::new();
    let mut blobs = Vec::new();
    for (expected, bytes) in files {
        let info = images::info(bytes).map_err(|e| e.to_string())?;
        if expected.is_some_and(|name| info.name != name) {
            return Err("Image does not match its package name".into());
        }
        entries.push(bytes);
        blobs.push(info);
    }
    persist(blobs.iter().map(|b| b.name.as_str()).zip(entries)).await?;
    Ok(blobs)
}
