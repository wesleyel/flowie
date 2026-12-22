//! Browser picks are capabilities. Keep the file handle through every await,
//! and recheck the initiating page before storing or attaching any files.
use std::collections::{BTreeMap, BTreeSet};

use super::{bundle::Bundle, *};
use crate::web::images;
use flowie_core::package::Package;
use wasm_bindgen_futures::spawn_local;

enum Incoming {
    Text(String),
    Store(Attachments),
}

enum Attachments {
    Images(Vec<Vec<u8>>),
    Screenshot(rune::ClipboardImage),
    Package(Package),
}

enum Source {
    Picked(FileHandle),
    Pasted(rune::WebFile),
}

async fn limited(file: &Source, limit: u64, zh: bool) -> Result<Vec<u8>, String> {
    match file {
        Source::Picked(file) if file.size().is_none_or(|size| size <= limit) => {
            // Blob.slice bounds the allocation even when a provider reports no size.
            let bytes = file.read_range(0, limit as usize + 1).await.map_err(|e| e.to_string())?;
            if bytes.len() as u64 <= limit {
                return Ok(bytes);
            }
        }
        Source::Pasted(file) if file.size() <= limit => {
            return file
                .read(limit as usize)
                .await
                .ok_or_else(|| if zh { "无法读取粘贴的图片。" } else { "Couldn't read the pasted image." }.into());
        }
        _ => {}
    }
    Err(if zh { "文件超过导入大小限制" } else { "File exceeds the import size limit" }.into())
}

async fn stage(target: &Target, files: Vec<Source>, images: bool, zh: bool) -> Result<Incoming, String> {
    target.check()?;
    if images {
        let mut entries = Vec::with_capacity(files.len());
        let mut remaining = PACKAGE_LIMIT;
        for file in files {
            let bytes = limited(&file, remaining.min(flowie_core::images::MAX_BYTES as u64), zh).await?;
            target.check()?;
            remaining -= bytes.len() as u64;
            if !matches!(flowie_core::images::sniff(&bytes), Some(("jpg" | "png", ..))) {
                return Err(if zh { "请使用 PNG 或 JPEG 图片。" } else { "Choose a PNG or JPEG image." }.into());
            }
            entries.push(bytes);
        }
        Ok(Incoming::Store(Attachments::Images(entries)))
    } else if matches!(&files[0], Source::Picked(f) if extension_in(Path::new(f.name()), &["flowie"])) {
        let bytes = limited(&files[0], PACKAGE_LIMIT, zh).await?;
        target.check()?;
        Package::read(&bytes).map(Attachments::Package).map(Incoming::Store).map_err(|e| e.to_string())
    } else {
        let bytes = limited(&files[0], TEXT_LIMIT, zh).await?;
        String::from_utf8(bytes).map(Incoming::Text).map_err(|_| if zh { "请选择 UTF-8 文本。" } else { "Choose UTF-8 text." }.into())
    }
}

pub(super) fn read(s: &mut State, files: Vec<FileHandle>, target: Target, images: bool) {
    read_files(s, files.into_iter().map(Source::Picked).collect(), target, images);
}

pub(super) fn paste_files(s: &State, files: Vec<rune::WebFile>, target: Target) {
    read_files(s, files.into_iter().map(Source::Pasted).collect(), target, true);
}

pub(super) fn paste_image(s: &mut State, image: &rune::ClipboardImage, target: Target) {
    if image.png().len() > flowie_core::images::MAX_BYTES {
        s.error = Some(s.tr("Image exceeds the import size limit", "图片超过导入大小限制").into());
        return;
    }
    // ClipboardImage is an Arc-backed PNG. Keep it alive through the
    // IndexedDB write without duplicating its full payload in wasm memory.
    store(s, target, Attachments::Screenshot(image.clone()));
}

fn read_files(s: &State, files: Vec<Source>, target: Target, images: bool) {
    let Some(handle) = s.app_handle.clone() else { return };
    let zh = s.prefs.zh;
    spawn_local(async move {
        let result = stage(&target, files, images, zh).await;
        if target.check().is_err() {
            return;
        }
        handle.update(move |s, tx| {
            if !target.still_current(s) {
                return;
            }
            match result {
                Ok(Incoming::Text(text)) => s.import_outline_text(&text, tx),
                Ok(Incoming::Store(files)) => store(s, target, files),
                Err(e) => s.error = Some(e),
            }
        });
    });
}

fn store(s: &State, target: Target, files: Attachments) {
    let Some(handle) = s.app_handle.clone() else { return };
    spawn_local(async move {
        if target.check().is_err() {
            return;
        }
        let (result, package) = match files {
            Attachments::Package(p) => {
                let result = images::keep(p.images.iter().map(|(name, bytes)| (Some(name.as_str()), bytes.as_slice()))).await;
                (result, Some(p))
            }
            Attachments::Images(files) => (images::keep(files.iter().map(|bytes| (None, bytes.as_slice()))).await, None),
            Attachments::Screenshot(image) => (images::keep([(None, image.png())]).await, None),
        };
        if target.check().is_err() {
            return;
        }
        handle.update(move |s, tx| {
            if !target.still_current(s) {
                return;
            }
            let blobs = match result {
                Ok(blobs) => blobs,
                Err(e) => {
                    s.error = Some(e);
                    return;
                }
            };
            if let Some(package) = package {
                let result = s.doc.import_stored_package(&package, target.root.as_deref(), true, blobs);
                s.import_result(result, tx);
            } else {
                s.insert_images(&target, blobs, tx);
            }
        });
    });
}

pub(super) fn save(s: &mut State, file: FileHandle, bytes: Vec<u8>) {
    let Some(handle) = s.app_handle.clone() else { return };
    let ticket = Arc::downgrade(&s.transfers.export);
    spawn_local(async move {
        if ticket.strong_count() == 0 {
            return;
        }
        let result = file.write(&bytes).await;
        handle.update(move |s, _| {
            if ticket.ptr_eq(&Arc::downgrade(&s.transfers.export)) {
                match result {
                    Ok(()) => s.exported(),
                    Err(e) => s.error = Some(e.to_string()),
                }
            }
        });
    });
}

async fn attachments(target: &Target, names: BTreeSet<String>, zh: bool) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let mut files = BTreeMap::new();
    let mut remaining = PACKAGE_LIMIT;
    for name in names {
        target.check()?;
        let Some(bytes) = images::read(&name).await? else {
            return Err(if zh { "缺少图片，未导出图片包。" } else { "An image is missing. No package was exported." }.into());
        };
        remaining =
            remaining.checked_sub(bytes.len() as u64).ok_or(if zh { "图片包超过 256 MiB。" } else { "Package exceeds 256 MiB." })?;
        files.insert(name, bytes);
    }
    Ok(files)
}

pub(super) fn save_package(s: &mut State, file: FileHandle, target: Target) {
    let names = match bundle::build(s, BTreeMap::new()) {
        Ok(Bundle::Ready(bytes)) => return save(s, file, bytes),
        Ok(Bundle::Need(names)) => names,
        Err(e) => {
            s.error = Some(e);
            return;
        }
    };
    let Some(handle) = s.app_handle.clone() else { return };
    let zh = s.prefs.zh;
    spawn_local(async move {
        let result = attachments(&target, names, zh).await;
        if target.check().is_err() {
            return;
        }
        handle.update(move |s, _| {
            if !target.still_current(s) {
                return;
            }
            match result.and_then(|files| bundle::build(s, files)) {
                Ok(Bundle::Ready(bytes)) => save(s, file, bytes),
                Ok(Bundle::Need(_)) => s.error = Some(s.tr("The page changed. Please try again.", "页面已更改，请重试。").into()),
                Err(e) => s.error = Some(e),
            }
        });
    });
}
