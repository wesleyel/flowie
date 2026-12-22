//! Rune grants access to files the user picked or dropped. A shared package
//! needs an explicit decision before its attachments or updates are applied.
use std::path::Path;
use std::sync::Arc;

use flowie_core::{Caret, images::BlobInfo};
use flowie_doc::api::{ExportFormat, ImportOutcome};
use rune::{El, FileDialogOptions, FileHandle, Tx};

use crate::State;

const TEXT: &[&str] = &["md", "markdown", "txt", "opml"];
const IMAGES: &[&str] = &["jpg", "jpeg", "png"];
const TEXT_LIMIT: u64 = 32 << 20;
// Match the archive reader's unpacked budget for imports and batches.
const PACKAGE_LIMIT: u64 = 256 << 20;

fn extension_in(path: &Path, extensions: &[&str]) -> bool {
    path.extension().and_then(|ext| ext.to_str()).is_some_and(|ext| extensions.iter().any(|e| ext.eq_ignore_ascii_case(e)))
}

fn accepted(path: &Path) -> bool {
    extension_in(path, TEXT) || extension_in(path, IMAGES) || extension_in(path, &["flowie"])
}

fn image_file(file: &FileHandle) -> bool {
    extension_in(Path::new(file.name()), IMAGES) || matches!(file.mime(), Some("image/png" | "image/jpeg"))
}

pub(crate) fn drop_target(el: El) -> El {
    el.accepts_files(accepted)
        .on_drop_file_handles(|s: &mut State, files, tx| {
            if available(s) {
                s.receive_files(files.to_vec(), tx);
            }
        })
        .on_paste_content(|s: &mut State, content, tx| {
            // Focused inputs own their paste. A paste from the system menu
            // can also reach the outline without an active text field.
            if s.editing.is_none() && !tx.text_focused() && available(s) {
                s.paste_outline_content(content, tx);
            }
        })
}

fn filename(title: &str, extension: &str) -> String {
    // Keep page titles out of path components and avoid reserved Windows names.
    let name: String = title.chars().take(56).map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { ' ' } else { c }).collect();
    let name = name.trim_matches(|c: char| c == '.' || c.is_whitespace());
    if name.is_empty() { format!("Flowie.{extension}") } else { format!("Flowie - {name}.{extension}") }
}

/// The most recent picker owns its callback, even if it was cancelled. Two
/// different notebooks can have the very same root, revision and field key.
#[derive(Default)]
pub(crate) struct Transfers {
    import: Arc<()>,
    export: Arc<()>,
}

impl Transfers {
    // Invalidate late imports even if the user exits reading mode before
    // the OS picker or a provider's network read returns. Exports may finish.
    pub(crate) fn cancel_import(&mut self) {
        self.import = Arc::new(());
    }
}

fn available(s: &State) -> bool {
    !s.overlay.visible() && idle(s)
}

fn idle(s: &State) -> bool {
    if s.sync.visible() {
        return false;
    }
    !s.blocked
        && !s.trash
        && s.sidebar.calendar.is_none()
        && !s.drawer
        && s.math.is_none()
        && s.lifting.is_none()
        && s.find.is_none()
        && !s.fields.values().any(rune::TextEdit::is_composing)
}

#[derive(PartialEq)]
struct Destination {
    anchor: Option<String>,
    before: Option<Caret>,
    range: Option<(usize, usize)>,
    selected: std::collections::HashSet<String>,
    filter: String,
    revision: u64,
}

impl Destination {
    fn capture(s: &State) -> Self {
        let edit = s.field_key.as_ref().and_then(|key| s.fields.get(key));
        let before = s.editing.as_ref().and_then(|id| Some(Caret { node: id.parse().ok()?, offset: edit?.focus, in_note: s.note_mode }));
        // A reversed selection still inserts after its bottommost visible
        // row. The zoomed page title is never a sibling insertion point.
        let anchor = s
            .selected
            .iter()
            .filter_map(|id| Some((s.row_by_id.get(id)?, id)))
            .max_by_key(|(index, _)| *index)
            .map(|(_, id)| id)
            .or_else(|| s.editing.as_ref().filter(|id| s.root.as_ref() != Some(id) && s.row_by_id.contains_key(id)));
        Self {
            anchor: anchor.cloned(),
            before,
            range: edit.map(rune::TextEdit::range),
            selected: s.selected.clone(),
            filter: s.filter.clone(),
            revision: s.doc.ws.tree.revision(),
        }
    }
}

struct Target {
    root: Option<String>,
    revision: u64,
    field: Option<String>,
    ticket: std::sync::Weak<()>,
    export: bool,
    destination: Option<Destination>,
}

impl Target {
    fn new(s: &mut State, export: bool) -> Self {
        let latest = if export { &mut s.transfers.export } else { &mut s.transfers.import };
        *latest = Arc::new(());
        let ticket = Arc::downgrade(latest);
        let destination = (!export).then(|| Destination::capture(s));
        Self { root: s.root.clone(), revision: s.revision, field: s.field_key.clone(), ticket, export, destination }
    }

    fn begin(s: &mut State, export: bool) -> Option<Self> {
        if !available(s) || (!export && s.reading_mode) {
            s.hint(s.tr("Finish editing before transferring files.", "请先完成当前编辑，再导入或导出文件。"));
            return None;
        }
        Some(Self::new(s, export))
    }

    // Replacing this picker or dropping the workspace also tells an ongoing
    // browser batch to stop between reads, without reaching into Rune state.
    #[cfg(any(target_arch = "wasm32", test))]
    fn check(&self) -> Result<(), String> {
        if self.ticket.strong_count() == 0 { Err("File request cancelled".into()) } else { Ok(()) }
    }

    // An async picker or read can finish after the user navigates to a new
    // page, starts editing, or opens another dialog. Never redirect the import.
    fn still_current(&self, s: &mut State) -> bool {
        let latest = if self.export { &s.transfers.export } else { &s.transfers.import };
        if !self.ticket.ptr_eq(&Arc::downgrade(latest)) {
            return false;
        }
        if !available(s)
            || (!self.export && s.reading_mode)
            || s.root != self.root
            || s.revision != self.revision
            || s.field_key != self.field
            || self.destination.as_ref().is_some_and(|d| *d != Destination::capture(s))
        {
            s.hint(s.tr("The page changed. Please try again.", "页面已更改，请重试。"));
            false
        } else {
            true
        }
    }
}

impl State {
    pub(crate) fn images_available(&self) -> bool {
        if cfg!(target_arch = "wasm32") { self.app_handle.is_some() && !self.blocked } else { self.doc.ws.image_dir.is_some() }
    }

    pub(crate) fn pick_outline(&mut self, tx: &mut Tx) {
        let Some(target) = Target::begin(self, false) else { return };
        let mut options = FileDialogOptions::new().add_to_recent(false);
        options.title = self.tr("Import outline", "导入大纲").into();
        let mut extensions = TEXT.to_vec();
        extensions.push("flowie");
        options = options.filter(self.tr("Outlines", "大纲文件"), &extensions);
        tx.pick_file(options, move |s: &mut State, chosen, tx| match chosen {
            Ok(Some(file)) if target.still_current(s) => s.receive_files(vec![file], tx),
            Err(e) if target.still_current(s) => s.error = Some(e.to_string()),
            _ => {}
        });
    }

    pub(crate) fn pick_images(&mut self, tx: &mut Tx) {
        if !self.images_available() {
            return;
        }
        let Some(target) = Target::begin(self, false) else { return };
        let mut options = FileDialogOptions::new().add_to_recent(false).filter("PNG / JPEG", IMAGES);
        options.title = self.tr("Insert images", "插入图片").into();
        tx.pick_files(options, move |s: &mut State, chosen, tx| match chosen {
            Ok(Some(files)) if target.still_current(s) => {
                // A provider may ignore the extension filter. Never let a
                // non-image result become an unintended outline import.
                if files.iter().all(image_file) {
                    s.receive_files(files, tx);
                } else {
                    s.error = Some(s.tr("Choose a PNG or JPEG image.", "请使用 PNG 或 JPEG 图片。").into());
                }
            }
            Err(e) if target.still_current(s) => s.error = Some(e.to_string()),
            _ => {}
        });
    }

    /// Only use image data and file capabilities supplied by Rune in this
    /// paste event. Text resembling a path or a URL is never opened.
    pub(crate) fn paste_images(&mut self, content: &rune::ClipboardContent, tx: &mut Tx) -> bool {
        if self.reading_mode || !self.images_available() || !available(self) {
            return false;
        }
        #[cfg(not(target_arch = "wasm32"))]
        if !content.files().is_empty() && content.files().iter().all(|p| p.is_absolute() && extension_in(p, IMAGES)) {
            let files = content.files().iter().map(FileHandle::from_path).collect();
            self.receive_files(files, tx);
            return true;
        }
        #[cfg(target_arch = "wasm32")]
        if !content.web_files().is_empty()
            && content
                .web_files()
                .iter()
                .all(|f| matches!(f.mime(), "image/png" | "image/jpeg") || extension_in(Path::new(f.name()), IMAGES))
        {
            // The browser may additionally provide the first file's PNG.
            // Taking the original handles preserves ordering and avoids duplicates.
            let target = Target::new(self, false);
            web::paste_files(self, content.web_files().to_vec(), target);
            return true;
        }
        let Some(image) = content.image() else { return false };
        let target = Target::new(self, false);
        #[cfg(not(target_arch = "wasm32"))]
        native::store(self, target, native::Images::Clipboard(image.clone()), tx);
        #[cfg(target_arch = "wasm32")]
        {
            let _ = tx;
            web::paste_image(self, image, target);
        }
        true
    }

    fn insert_images(&mut self, target: &Target, blobs: Vec<BlobInfo>, tx: &mut Tx) {
        let Some(destination) = &target.destination else { return };
        let count = blobs.len() as u32;
        let result = self
            .doc
            .insert_editor_images(blobs, destination.anchor.as_deref(), target.root.as_deref(), destination.before)
            .map(|outcome| ImportOutcome { count, outcome });
        self.import_result(result, tx);
    }

    pub(crate) fn paste_outline(&mut self, tx: &mut Tx) {
        let Some(target) = Target::begin(self, false) else { return };
        tx.read_clipboard(move |s: &mut State, clipboard, tx| {
            if target.still_current(s) {
                s.import_outline_text(clipboard.text(), tx);
            }
        });
    }

    fn import_outline_text(&mut self, text: &str, tx: &mut Tx) {
        let text = text.trim_start_matches('\u{feff}');
        if text.len() as u64 > TEXT_LIMIT || text.contains('\0') {
            self.error = Some(self.tr("Choose a UTF-8 text file up to 32 MiB.", "请选择不超过 32 MiB 的 UTF-8 文本文件。").into());
            return;
        }
        let result = self.doc.import_text(text, self.root.as_deref());
        self.import_result(result, tx);
    }

    fn import_result(&mut self, result: Result<ImportOutcome, flowie_doc::api::Error>, tx: &mut Tx) {
        match result {
            Ok(imported) if imported.count > 0 => {
                self.clear_selection();
                self.filter.clear();
                self.finish_edit(Ok(imported.outcome), tx);
                let n = imported.count;
                self.undo_notice(if self.prefs.zh {
                    format!("已导入 {n} 个条目")
                } else if n == 1 {
                    "Imported 1 bullet".into()
                } else {
                    format!("Imported {n} bullets")
                });
            }
            Ok(_) => self.hint(self.tr("No outline text to import", "没有可导入的大纲内容")),
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    fn receive_files(&mut self, files: Vec<FileHandle>, tx: &mut Tx) {
        if self.reading_mode || files.is_empty() || !available(self) {
            return;
        }
        let images = self.images_available() && files.iter().all(image_file);
        if !images && (files.len() != 1 || !accepted(Path::new(files[0].name())) || extension_in(Path::new(files[0].name()), IMAGES)) {
            self.error = Some(
                if self.images_available() {
                    self.tr("Choose one outline, or PNG/JPEG images only.", "请选择单个大纲文件，或一组 PNG / JPEG 图片。")
                } else {
                    self.tr("Choose one supported outline file.", "请选择单个支持的大纲文件。")
                }
                .into(),
            );
            return;
        }
        let target = Target::new(self, false);
        #[cfg(not(target_arch = "wasm32"))]
        native::read(self, files, target, images, tx);
        #[cfg(target_arch = "wasm32")]
        {
            let _ = tx;
            web::read(self, files, target, images);
        }
    }

    /// None requests the native .flowie package, including notes and images.
    pub(crate) fn save_exchange(&mut self, format: Option<ExportFormat>, tx: &mut Tx) {
        let (name, ext) = match format {
            Some(ExportFormat::Markdown) => ("Markdown", "md"),
            Some(ExportFormat::PlainText) => (self.tr("Plain text", "纯文本"), "txt"),
            Some(ExportFormat::Opml) => ("OPML", "opml"),
            None => ("Flowie", "flowie"),
        };
        let Some(target) = Target::begin(self, true) else { return };
        let mut options = FileDialogOptions::new().add_to_recent(false).filter(name, &[ext]);
        options.file_name = Some(filename(&self.title(), ext));
        options.title = self.tr("Export page", "导出页面").into();
        tx.pick_save_file(options, move |s: &mut State, chosen, tx| {
            let file = match chosen {
                Ok(Some(file)) if target.still_current(s) => file,
                Err(e) if target.still_current(s) => {
                    s.error = Some(e.to_string());
                    return;
                }
                _ => return,
            };
            // Do not synthesize a new path after the save dialog has confirmed
            // a destination. In particular, never write into the open database.
            if file.path().is_some_and(|path| !extension_in(path, &[ext])) {
                s.error = Some(if s.prefs.zh {
                    format!("请选择扩展名为 .{ext} 的文件")
                } else {
                    format!("Choose a file ending in .{ext}")
                });
                return;
            }
            if let Some(format) = format {
                match s.doc.export_text(format, s.root.as_deref()) {
                    Ok(text) => {
                        #[cfg(not(target_arch = "wasm32"))]
                        native::save(s, file, native::Export::Text(text), tx);
                        #[cfg(target_arch = "wasm32")]
                        web::save(s, file, text.into_bytes());
                    }
                    Err(e) => s.error = Some(e.to_string()),
                }
            } else {
                #[cfg(not(target_arch = "wasm32"))]
                native::save_package(s, file, tx);
                #[cfg(target_arch = "wasm32")]
                web::save_package(s, file, target);
            }
            #[cfg(target_arch = "wasm32")]
            let _ = tx;
        });
    }

    fn exported(&mut self) {
        self.toast = Some(self.tr("Page exported", "页面已导出").into());
    }
}

#[cfg(target_arch = "wasm32")]
mod web;

#[cfg(any(target_arch = "wasm32", test))]
mod bundle;

pub(crate) mod package;

#[cfg(all(test, not(target_arch = "wasm32")))]
mod image_tests;

#[cfg(not(target_arch = "wasm32"))]
mod native {
    use std::fs::File;
    use std::io::{self, Read, Write};

    use tempfile::{NamedTempFile, TempPath};

    use super::*;

    enum Import {
        Text(String),
        Package(package::Prepared),
        Images(Vec<TempPath>),
    }

    pub(super) enum Images {
        Files(Vec<TempPath>),
        Clipboard(rune::ClipboardImage),
    }

    /// Keep hashing, fsync and clipboard PNG storage off the input thread.
    /// Every file has already been bounded and checked before the first put.
    pub(super) fn store(s: &mut State, target: Target, images: Images, tx: &mut Tx) {
        let Some(dir) = s.doc.ws.image_dir.clone() else { return };
        let ticket = target.ticket.clone();
        io_task(
            s,
            tx,
            move || {
                let put = |bytes: &[u8]| {
                    if ticket.strong_count() == 0 {
                        return Err(io::Error::other("File request cancelled"));
                    }
                    dir.put(bytes).map_err(io::Error::other)
                };
                match images {
                    Images::Clipboard(image) => Ok(vec![put(image.png())?]),
                    Images::Files(paths) => paths.into_iter().map(|path| put(&std::fs::read(path)?)).collect(),
                }
            },
            move |s, result, tx| {
                if target.still_current(s) {
                    match result {
                        Ok(blobs) => s.insert_images(&target, blobs, tx),
                        Err(e) => s.error = Some(e.to_string()),
                    }
                }
            },
        );
    }

    pub(super) enum Export {
        Text(String),
        Package(TempPath),
    }

    fn io_task<T: Send + 'static>(
        s: &mut State,
        tx: &mut Tx,
        work: impl FnOnce() -> io::Result<T> + Send + 'static,
        done: impl FnOnce(&mut State, io::Result<T>, &mut Tx) + Send + 'static,
    ) {
        if let Some(handle) = s.app_handle.clone() {
            if let Err(e) = rune::task::spawn("Flowie file transfer", move || {
                let result = work();
                handle.update(move |s, tx| done(s, result, tx));
            }) {
                s.error = Some(e.to_string());
            }
        } else {
            // Headless runtimes may have no host task queue.
            done(s, work(), tx);
        }
    }

    fn limited_copy(file: &FileHandle, output: &mut impl Write, limit: u64, zh: bool) -> io::Result<u64> {
        if let Some(path) = file.path()
            && !path.is_file()
        {
            return Err(io::Error::other(if zh { "请选择文件" } else { "Choose a regular file" }));
        }
        if !file.size().is_some_and(|size| size > limit) {
            let n = io::copy(&mut file.reader()?.take(limit + 1), output)?;
            if n <= limit {
                return Ok(n);
            }
        }
        Err(io::Error::other(if zh { "文件超过导入大小限制" } else { "File exceeds the import size limit" }))
    }

    fn stage(files: Vec<FileHandle>, images: bool, zh: bool) -> io::Result<Import> {
        // Opaque provider handles never need to expose a local path.
        if images {
            let mut paths = Vec::with_capacity(files.len());
            let mut remaining = PACKAGE_LIMIT;
            for file in files {
                let limit = remaining.min(flowie_core::images::MAX_BYTES as u64);
                let mut bytes = Vec::new();
                remaining -= limited_copy(&file, &mut bytes, limit, zh)?;
                // Validate every header before insert_images can write even
                // the first blob. Provider filenames alone are not reliable.
                if !matches!(flowie_core::images::sniff(&bytes), Some(("jpg" | "png", ..))) {
                    return Err(io::Error::other(if zh { "请使用 PNG 或 JPEG 图片。" } else { "Choose a PNG or JPEG image." }));
                }
                let mut tmp = NamedTempFile::new()?;
                tmp.write_all(&bytes)?;
                paths.push(tmp.into_temp_path());
            }
            Ok(Import::Images(paths))
        } else if extension_in(Path::new(files[0].name()), &["flowie"]) {
            let mut bytes = Vec::new();
            limited_copy(&files[0], &mut bytes, PACKAGE_LIMIT, zh)?;
            package::Prepared::read(&bytes).map(Import::Package).map_err(io::Error::other)
        } else {
            let mut bytes = Vec::new();
            limited_copy(&files[0], &mut bytes, TEXT_LIMIT, zh)?;
            let text = String::from_utf8(bytes)
                .map_err(|_| io::Error::other(if zh { "请选择 UTF-8 文本。" } else { "Choose UTF-8 text." }))?;
            Ok(Import::Text(text))
        }
    }

    pub(super) fn read(s: &mut State, files: Vec<FileHandle>, target: Target, images: bool, tx: &mut Tx) {
        let zh = s.prefs.zh;
        io_task(
            s,
            tx,
            move || stage(files, images, zh),
            move |s, result, tx| {
                if !target.still_current(s) {
                    return;
                }
                match result {
                    Err(e) => s.error = Some(e.to_string()),
                    Ok(Import::Text(text)) => s.import_outline_text(&text, tx),
                    Ok(Import::Package(pkg)) => package::open(s, target, pkg, tx),
                    Ok(Import::Images(paths)) => store(s, target, Images::Files(paths), tx),
                }
            },
        );
    }

    fn write_to(file: FileHandle, data: Export) -> io::Result<()> {
        let mut reader: Box<dyn Read> = match &data {
            Export::Text(text) => Box::new(text.as_bytes()),
            Export::Package(path) => Box::new(File::open(path)?),
        };
        if let Some(path) = file.path() {
            // Persist only after a successful write. A cancelled or failed
            // export must leave any existing document at this path intact.
            let mut tmp = NamedTempFile::new_in(path.parent().unwrap_or(Path::new(".")))?;
            io::copy(&mut reader, &mut tmp)?;
            tmp.as_file().sync_all()?;
            tmp.persist(path).map_err(|e| e.error)?;
        } else {
            let mut writer = file.writer()?;
            io::copy(&mut reader, &mut writer)?;
            writer.flush()?;
        }
        Ok(())
    }

    pub(super) fn save(s: &mut State, file: FileHandle, data: Export, tx: &mut Tx) {
        let ticket = s.transfers.export.clone();
        io_task(
            s,
            tx,
            move || write_to(file, data),
            move |s, result, _| {
                if Arc::ptr_eq(&ticket, &s.transfers.export) {
                    match result {
                        Ok(()) => s.exported(),
                        Err(e) => s.error = Some(e.to_string()),
                    }
                }
            },
        );
    }

    pub(super) fn save_package(s: &mut State, file: FileHandle, tx: &mut Tx) {
        let path = match NamedTempFile::new() {
            Ok(tmp) => tmp.into_temp_path(),
            Err(e) => {
                s.error = Some(e.to_string());
                return;
            }
        };
        match s.doc.export_package_to_path(s.root.as_deref(), &path.to_string_lossy(), true, true, true, "") {
            Ok(()) => save(s, file, Export::Package(path), tx),
            Err(e) => s.error = Some(e.to_string()),
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn provider_files_use_bytes_instead_of_filename_paths() {
            let incoming = FileHandle::from_bytes("from phone.md", "# 树\n- 子条目".as_bytes());
            let Import::Text(text) = stage(vec![incoming], false, false).unwrap() else { panic!() };
            let target = FileHandle::from_bytes("chosen.md", Vec::new());
            write_to(target.clone(), Export::Text(text)).unwrap();
            assert_eq!(target.read_bytes().unwrap(), "# 树\n- 子条目".as_bytes());
        }

        #[test]
        fn outline_and_images_survive_a_package_round_trip() {
            use flowie_doc::api::Outline;
            let source_dir = tempfile::tempdir().unwrap();
            let dest_dir = tempfile::tempdir().unwrap();
            let mut source = State::new(Default::default(), Outline::open(&source_dir.path().join("notes.sqlite")).unwrap(), false);
            let mut dest = State::new(Default::default(), Outline::open(&dest_dir.path().join("notes.sqlite")).unwrap(), false);
            let mut tx = Tx::default();
            source.import_outline_text("- Shared\n  - [x] First\n  - Second", &mut tx);
            let first = source.rows[0].id.clone();
            source.doc.set_note(&first, "笔记").unwrap();
            // Same minimal PNG header as the document engine's image fixture.
            let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
            png.extend(40u32.to_be_bytes());
            png.extend(30u32.to_be_bytes());
            png.extend([8, 6, 0, 0, 0, 0, 0, 0, 0]);
            source.receive_files(vec![FileHandle::from_bytes("photo.PNG", png.clone())], &mut tx);
            assert!(source.error.is_none(), "{:?}", source.error);
            let package = FileHandle::from_bytes("notes.flowie", Vec::new());
            save_package(&mut source, package.clone(), &mut tx);
            assert!(source.error.is_none(), "{:?}", source.error);
            dest.receive_files(vec![package], &mut tx);
            assert!(dest.error.is_none(), "{:?}", dest.error);
            assert!(dest.rows.is_empty());
            assert!(dest.overlay.package.is_some());
            package::confirm(&mut dest, package::Action::Import, &mut tx);
            assert_eq!(dest.rows[0].note, "笔记");
            assert!(dest.rows.iter().any(|row| row.completed));
            let stored = dest.rows.iter().find_map(|row| row.image.as_ref()?.path.as_deref()).unwrap();
            assert_eq!(std::fs::read(stored).unwrap(), png);
            dest.undo(&mut tx);
            assert!(dest.rows.is_empty());
        }

        #[test]
        fn invalid_input_does_not_turn_into_outline_text() {
            let incoming = FileHandle::from_bytes("broken.TXT", vec![0xff, 0xff]);
            assert!(stage(vec![incoming], false, false).is_err());
            let large = FileHandle::from_bytes("long.md", vec![0; 12]);
            assert!(limited_copy(&large, &mut Vec::new(), 8, false).is_err());
        }

        #[test]
        fn late_import_never_overwrites_a_new_request_or_an_ime() {
            let mut s = crate::tests::empty();
            let mut tx = Tx::default();
            let superseded = Target::new(&mut s, false);
            let cancelled = Target::new(&mut s, false);
            drop(Target::new(&mut s, false));
            read(&mut s, vec![FileHandle::from_bytes("late.md", b"- old")], superseded, false, &mut tx);
            read(&mut s, vec![FileHandle::from_bytes("broken.md", vec![0xff])], cancelled, false, &mut tx);
            assert!(s.error.is_none() && s.rows.is_empty());
            s.create(&mut tx);
            let target = Target::new(&mut s, false);
            let k = s.field_key.clone().unwrap();
            s.fields.get_mut(&k).unwrap().ime(&rune::Ime::Preedit("ni".into(), None, vec![]));
            read(&mut s, vec![FileHandle::from_bytes("late.md", b"- new")], target, false, &mut tx);
            assert_eq!(s.rows.len(), 1);
            assert!(s.fields[&k].is_composing());
        }

        #[test]
        fn malformed_image_batch_leaves_no_item_or_attachment_behind() {
            let dir = tempfile::tempdir().unwrap();
            let doc = flowie_doc::api::Outline::open(&dir.path().join("images.sqlite")).unwrap();
            let mut s = State::new(Default::default(), doc, false);
            let mut png = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
            png.extend(40u32.to_be_bytes());
            png.extend(30u32.to_be_bytes());
            png.extend([8, 6, 0, 0, 0, 0, 0, 0, 0]);
            let blob = flowie_core::images::info(&png).unwrap();
            s.receive_files(
                vec![FileHandle::from_bytes("first.png", png), FileHandle::from_bytes("spoofed.jpg", b"GIF89a\x01\0\x01\0")],
                &mut Tx::default(),
            );
            assert!(s.error.is_some() && s.rows.is_empty());
            assert!(!s.doc.ws.image_dir.as_ref().unwrap().has(&blob.name));
        }

        #[test]
        fn disk_export_only_replaces_chosen_file() {
            let folder = tempfile::tempdir().unwrap();
            let target = folder.path().join("selected.txt");
            let neighbor = folder.path().join("other.txt");
            std::fs::write(&neighbor, "keep").unwrap();
            std::fs::write(&target, "before").unwrap();
            write_to(FileHandle::from_path(&target), Export::Text("after".into())).unwrap();
            assert_eq!(std::fs::read_to_string(target).unwrap(), "after");
            assert_eq!(std::fs::read_to_string(neighbor).unwrap(), "keep");
            assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_export_formats_preserve_nested_bullets_and_undo_together() {
        use flowie_doc::api::Outline;
        let mut source = Outline::in_memory();
        source.import_text("- Outline\n  - 笔记", None).unwrap();
        for format in [ExportFormat::Markdown, ExportFormat::PlainText, ExportFormat::Opml] {
            let text = source.export_text(format, None).unwrap();
            let mut dest = State::new(Default::default(), Outline::in_memory(), false);
            let mut tx = Tx::default();
            dest.import_outline_text(&format!("\u{feff}{text}"), &mut tx);
            assert!(dest.error.is_none(), "{:?}", dest.error);
            assert_eq!(dest.tree.len(), 2);
            assert_eq!(dest.tree[1].depth, 1);
            assert_eq!(dest.tree[1].title, "笔记");
            dest.undo(&mut tx);
            assert!(dest.tree.is_empty());
        }
    }

    #[test]
    fn entering_reading_mode_cancels_pending_imports_only() {
        let mut s = crate::tests::empty();
        let import = Target::begin(&mut s, false).unwrap();
        let export = Target::begin(&mut s, true).unwrap();
        let mut tx = Tx::default();
        s.toggle_reading(&mut tx);
        assert!(Target::begin(&mut s, false).is_none());
        assert!(export.still_current(&mut s));
        s.toggle_reading(&mut tx);
        assert!(!import.still_current(&mut s));
        assert!(export.still_current(&mut s));
    }

    #[test]
    fn pending_file_selection_is_bound_to_one_page_revision() {
        let mut state = State::new(Default::default(), flowie_doc::api::Outline::in_memory(), false);
        let original = Target::new(&mut state, false);
        assert!(original.still_current(&mut state));
        state.revision = state.revision.wrapping_add(1);
        assert!(!original.still_current(&mut state));
        let latest = Target::new(&mut state, false);
        state.trash = true;
        assert!(!latest.still_current(&mut state));
    }

    #[test]
    fn callbacks_belong_to_one_notebook_and_cannot_steal_another_field() {
        let mut a = crate::tests::empty();
        let mut b = crate::tests::empty();
        let request = Target::new(&mut a, false);
        assert!(!request.still_current(&mut b));
        let id = a.doc.create(None, 0, "原稿").unwrap().focus.unwrap().id;
        a.refresh(true);
        let current = Target::new(&mut a, false);
        let _export = Target::new(&mut a, true);
        assert!(current.still_current(&mut a));
        a.activate(&id, false);
        assert!(!current.still_current(&mut a));
        let pending = Target::new(&mut a, false);
        a.activate(&id, true);
        assert!(!pending.still_current(&mut a));
    }

    #[test]
    fn replacing_a_picker_or_unloading_the_notebook_releases_pending_reads() {
        let mut s = crate::tests::empty();
        let old = Target::new(&mut s, false);
        let export = Target::new(&mut s, true);
        let current = Target::new(&mut s, false);
        assert!(old.check().is_err());
        assert!(current.check().is_ok() && export.check().is_ok());
        s.shutdown();
        assert!(current.check().is_err() && export.check().is_err());
        assert!(!current.still_current(&mut s) && !export.still_current(&mut s));
    }

    #[test]
    fn output_suggestion_is_one_component() {
        let name = filename(r#"../../my:notes/example\NUL"#, "md");
        assert_eq!(Path::new(&name).components().count(), 1);
        assert!(name.ends_with(".md"));
        assert!(accepted(Path::new("page.OPML")));
        assert!(!accepted(Path::new("private.sqlite")));
        assert!(!accepted(Path::new("page.md.exe")));
    }
}
