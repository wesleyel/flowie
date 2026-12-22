//! Clipboard images use the host's granted bytes or file handles. The
//! notebook's immutable image store is shared, while image rows and blob
//! metadata stay in the draft until its single Save transaction.
use std::{
    path::Path,
    sync::{Arc, Weak},
};

use flowie_core::{
    Caret,
    images::{self, BlobInfo},
};
use flowie_doc::api::FocusView;
use rune::{ClipboardContent, ClipboardImage};

use super::{State, Tx, clean, writable};

const BATCH_LIMIT: usize = 256 << 20;
type Stored = Result<Vec<BlobInfo>, String>;

struct Ticket {
    live: Weak<()>,
    epoch: u64,
    tree: u64,
    revision: u64,
    caret: FocusView,
    before: Caret,
}

impl Ticket {
    fn new(s: &mut State, epoch: u64) -> Option<Self> {
        let d = s.capture.draft.as_deref()?;
        let tree = &d.doc.ws.tree;
        let caret = d.current_focus()?;
        let before = d.input_caret?;
        let live = Arc::downgrade(s.capture.image.insert(Arc::new(())));
        Some(Self { live, epoch, tree: tree.instance_id(), revision: tree.revision(), caret, before })
    }

    fn check(&self) -> Result<(), String> {
        if self.live.strong_count() == 0 { Err("Cancelled".into()) } else { Ok(()) }
    }

    fn finish(self, s: &mut State, result: Stored, tx: &mut Tx) {
        if self.check().is_err() || !writable(s, self.epoch) {
            return;
        }
        s.capture.image = None;
        let Some(d) = s.capture.draft.as_deref_mut() else { return };
        if !clean(d)
            || d.doc.ws.tree.instance_id() != self.tree
            || d.doc.ws.tree.revision() != self.revision
            || d.note_mode != self.before.in_note
            || d.current_focus().as_ref() != Some(&self.caret)
        {
            s.capture.notice = Some(s.tr("Draft changed. Paste the image again.", "草稿已变更，请重新粘贴图片。").into());
            return;
        }
        match result {
            Ok(blobs) => {
                let outcome = d.doc.insert_editor_images(blobs, Some(&self.caret.id), None, Some(self.before));
                d.finish_edit(outcome, tx);
            }
            Err(message) => s.capture.notice = Some(message),
        }
    }
}

fn supported(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|ext| ["jpg", "jpeg", "png"].iter().any(|s| ext.eq_ignore_ascii_case(s)))
}

enum Data {
    Image(ClipboardImage),
    #[cfg(not(target_family = "wasm"))]
    Files(Vec<std::path::PathBuf>),
    #[cfg(target_family = "wasm")]
    Files(Vec<rune::WebFile>),
}

fn data(content: &ClipboardContent) -> Option<Data> {
    #[cfg(not(target_family = "wasm"))]
    if !content.files().is_empty() && content.files().iter().all(|path| path.is_absolute() && supported(path)) {
        return Some(Data::Files(content.files().to_vec()));
    }
    #[cfg(target_family = "wasm")]
    if !content.web_files().is_empty()
        && content.web_files().iter().all(|file| matches!(file.mime(), "image/png" | "image/jpeg") || supported(Path::new(file.name())))
    {
        return Some(Data::Files(content.web_files().to_vec()));
    }
    content.image().cloned().map(Data::Image)
}

/// None leaves ordinary text and structured Markdown to the outline.
pub(super) fn paste(s: &mut State, epoch: u64, content: &ClipboardContent, tx: &mut Tx) -> Option<bool> {
    let data = data(content)?;
    if !writable(s, epoch) || s.capture.composing() {
        return Some(false);
    }
    let d = s.capture.draft.as_deref()?;
    let edit = d.fields.get(d.field_key.as_ref()?)?;
    let code = d.editing.as_ref().and_then(|id| d.row_by_id.get(id)).is_some_and(|&i| d.rows[i].kind == "code");
    let (a, b) = edit.range();
    if edit.has_extra_carets()
        || flowie_editor::clipboard::inside_math_span(&edit.text, &(a..b), false)
        || !content.text().is_empty() && (d.note_mode || code || crate::markup::link_source(edit))
    {
        return Some(false);
    }
    if s.capture.image.is_some() {
        return Some(true);
    }
    if !s.images_available() {
        if !content.text().is_empty() {
            return Some(false);
        }
        s.capture.notice = Some(s.tr("Image storage is unavailable.", "当前无法保存图片。").into());
        return Some(true);
    }
    let Some(ticket) = Ticket::new(s, epoch) else { return Some(false) };
    s.capture.notice = None;
    let invalid = s.tr("Use PNG or JPEG images of up to 50 MB each.", "请使用单张不超过 50 MB 的 PNG 或 JPEG 图片。");
    if matches!(&data, Data::Image(image) if image.png().len() > images::MAX_BYTES) {
        ticket.finish(s, Err(invalid.into()), tx);
    } else {
        stage(s, ticket, data, invalid, tx);
    }
    Some(true)
}

#[cfg(not(target_family = "wasm"))]
fn stage(s: &mut State, ticket: Ticket, data: Data, invalid: &'static str, tx: &mut Tx) {
    use std::{fs::File, io::Read};

    let Some(dir) = s.doc.ws.image_dir.clone() else {
        return ticket.finish(s, Err(invalid.into()), tx);
    };
    let store = move |request: &Ticket| -> Stored {
        let put = |bytes: &[u8]| {
            request.check()?;
            if !matches!(images::sniff(bytes), Some(("png" | "jpg", ..))) {
                return Err(invalid.to_owned());
            }
            dir.put(bytes).map_err(|e| e.to_string())
        };
        match data {
            Data::Image(image) => Ok(vec![put(image.png())?]),
            Data::Files(files) => {
                let mut remaining = BATCH_LIMIT;
                let mut blobs = Vec::new();
                for file in files {
                    request.check()?;
                    let limit = remaining.min(images::MAX_BYTES);
                    if !file.is_file() {
                        return Err(invalid.into());
                    }
                    let mut bytes = Vec::new();
                    File::open(file).and_then(|f| f.take(limit as u64 + 1).read_to_end(&mut bytes)).map_err(|e| e.to_string())?;
                    if bytes.len() > limit {
                        return Err(invalid.into());
                    }
                    blobs.push(put(&bytes)?);
                    remaining -= bytes.len();
                }
                Ok(blobs)
            }
        }
    };
    if let Some(handle) = s.app_handle.clone() {
        if let Err(error) = rune::task::spawn("Flowie capture image", move || {
            let result = store(&ticket);
            handle.update(move |s, tx| ticket.finish(s, result, tx));
        }) {
            s.capture.image = None;
            s.capture.notice = Some(error.to_string());
        }
    } else {
        // Headless runtimes have no task queue.
        let result = store(&ticket);
        ticket.finish(s, result, tx);
    }
}

#[cfg(target_family = "wasm")]
fn stage(s: &mut State, ticket: Ticket, data: Data, invalid: &'static str, tx: &mut Tx) {
    let Some(handle) = s.app_handle.clone() else {
        return ticket.finish(s, Err(invalid.into()), tx);
    };
    wasm_bindgen_futures::spawn_local(async move {
        let result = store(&ticket, data, invalid).await;
        if ticket.check().is_ok() {
            handle.update(move |s, tx| ticket.finish(s, result, tx));
        }
    });
}

#[cfg(target_family = "wasm")]
async fn store(request: &Ticket, data: Data, invalid: &'static str) -> Stored {
    use crate::web::images::keep;
    request.check()?;
    match data {
        Data::Image(image) => keep([(None, image.png())]).await,
        Data::Files(files) => {
            let mut remaining = BATCH_LIMIT;
            let mut entries = Vec::new();
            for file in files {
                let limit = remaining.min(images::MAX_BYTES);
                let bytes = file.read(limit).await.ok_or(invalid)?;
                request.check()?;
                if bytes.len() > limit || !matches!(images::sniff(&bytes), Some(("png" | "jpg", ..))) {
                    return Err(invalid.into());
                }
                remaining -= bytes.len();
                entries.push(bytes);
            }
            keep(entries.iter().map(|bytes| (None, bytes.as_slice()))).await
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{capture, tests::empty};

    #[test]
    fn a_late_paste_does_not_change_a_new_session_or_a_moved_caret() {
        let mut s = empty();
        let mut tx = Tx::default();
        capture::open(&mut s, &mut tx);
        let image = ClipboardImage::from_rgba(1, 1, &[90, 19, 22, 255]).unwrap();
        let info = images::info(image.png()).unwrap();
        let start = |s: &mut State| {
            let epoch = s.capture.epoch;
            Ticket::new(s, epoch).unwrap()
        };
        let first = start(&mut s);
        capture::dismiss(&mut s, &mut tx);
        capture::open(&mut s, &mut tx);
        let second = start(&mut s);
        first.finish(&mut s, Ok(vec![info.clone()]), &mut tx);
        assert!(s.capture.busy() && !s.capture.has_items());
        let draft = s.capture.draft.as_deref_mut().unwrap();
        let id = draft.rows[0].id.clone();
        draft.focus(&id, true, None, &mut tx);
        second.finish(&mut s, Ok(vec![info]), &mut tx);
        assert!(!s.capture.busy() && !s.capture.has_items());
        assert!(s.capture.notice.is_some());
        assert!(s.doc.is_empty());
    }
}
