//! Browser picks are capabilities. Keep the file handle through every await,
//! and recheck the initiating page before storing or attaching any files.
use std::collections::{BTreeMap, BTreeSet};

use super::{bundle::Bundle, *};
use crate::web::images;
use flowie_core::package::Package;
use wasm_bindgen_futures::spawn_local;

enum Incoming {
    Text(String),
    Images(Vec<Vec<u8>>),
    Package(Package),
}

async fn limited(file: &FileHandle, limit: u64, zh: bool) -> Result<Vec<u8>, String> {
    if file.size().is_none_or(|size| size <= limit) {
        // Blob.slice bounds the allocation even when a provider reports no size.
        let bytes = file.read_range(0, limit as usize + 1).await.map_err(|e| e.to_string())?;
        if bytes.len() as u64 <= limit {
            return Ok(bytes);
        }
    }
    Err(if zh { "文件超过导入大小限制" } else { "File exceeds the import size limit" }.into())
}

async fn stage(target: &Target, files: Vec<FileHandle>, images: bool, zh: bool) -> Result<Incoming, String> {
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
        Ok(Incoming::Images(entries))
    } else if extension_in(Path::new(files[0].name()), &["flowie"]) {
        let bytes = limited(&files[0], PACKAGE_LIMIT, zh).await?;
        target.check()?;
        Package::read(&bytes).map(Incoming::Package).map_err(|e| e.to_string())
    } else {
        let bytes = limited(&files[0], TEXT_LIMIT, zh).await?;
        String::from_utf8(bytes).map(Incoming::Text).map_err(|_| if zh { "请选择 UTF-8 文本。" } else { "Choose UTF-8 text." }.into())
    }
}

pub(super) fn read(s: &mut State, files: Vec<FileHandle>, target: Target, images: bool) {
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
                Ok(Incoming::Images(files)) => store(s, target, files, None),
                Ok(Incoming::Package(package)) => store(s, target, Vec::new(), Some(package)),
                Err(e) => s.error = Some(e),
            }
        });
    });
}

fn store(s: &State, target: Target, files: Vec<Vec<u8>>, package: Option<Package>) {
    let Some(handle) = s.app_handle.clone() else { return };
    spawn_local(async move {
        if target.check().is_err() {
            return;
        }
        let result = match &package {
            Some(p) => images::keep(p.images.iter().map(|(name, bytes)| (Some(name.as_str()), bytes.as_slice()))).await,
            None => images::keep(files.iter().map(|bytes| (None, bytes.as_slice()))).await,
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
            let result = if let Some(package) = package {
                s.doc.import_stored_package(&package, target.root.as_deref(), true, blobs)
            } else {
                let count = blobs.len() as u32;
                s.doc.insert_stored_images(blobs, None, target.root.as_deref()).map(|outcome| ImportOutcome { count, outcome })
            };
            s.import_result(result, tx);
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
