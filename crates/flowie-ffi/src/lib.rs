//! Flowie for native apps, through UniFFI.
//!
//! The iOS app (M3) and the CloudKit bridge (P4) call this: an open outline, the rows of a
//! page, the edits, and sync with a self-hosted server or a native engine. Swift keeps no data
//! of its own and merges nothing: the outline is `flowie_doc::api`, the facade the browser
//! (`flowie-wasm`) binds too, whose types derive UniFFI's traits themselves, and this crate
//! only forwards its calls and adds the native sync (threads, CloudKit). Ids cross the boundary as 32 hex digits, like on the wire.

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

use flowie_doc::api::{
    self, BacklinkView, BatchEditOutcome, BulletView, CalendarMarks, DropPlace, EditOutcome, EditedMarkup, ExportFormat, FormattedText,
    FormulaKey, ImportOutcome, IndexedPage, InlineItem, InlineTrigger, LinkCompletion, LostCopyView, MarkupRun, PackageInspection, RowView,
    TagCompletion, TemplateView, TextFormat, TrashView,
};
use flowie_doc::{FileTaken, NativeSaved, NativeSync, SyncDriver, SyncPhase, Wire, WireFile};
use flowie_sync::http::HttpBackend;

pub mod math;

pub use flowie_doc::api::FlowieError;
pub use math::*;

uniffi::setup_scaffolding!();

flowie_doc::uniffi_reexport_scaffolding!();

/// The markup runs of a bullet's text (`flowie_doc::api::markup`).
#[uniffi::export]
pub fn markup(text: String) -> Vec<MarkupRun> {
    api::markup(&text)
}

/// Format the selection `start..end` (UTF-16) of `text` as the desktop does
/// (`flowie_doc::api::toggle_format`).
#[uniffi::export]
pub fn toggle_format(text: String, start: u32, end: u32, format: TextFormat) -> FormattedText {
    api::toggle_format(&text, start, end, format)
}

/// The markup of the row being edited, the caret at `caret` (`flowie_doc::api::edited_markup`).
#[uniffi::export]
pub fn edited_markup(text: String, caret: Option<u32>) -> EditedMarkup {
    api::edited_markup(&text, caret)
}

/// What a key does inside a formula (`flowie_doc::api::formula_key`).
#[uniffi::export]
pub fn formula_key(text: String, start: u32, end: u32, key: FormulaKey, one_line: bool) -> Option<FormattedText> {
    api::formula_key(&text, start, end, key, one_line)
}

/// The link, tag, mention or date at `at` (UTF-16) (`flowie_doc::api::inline_item_at`).
#[uniffi::export]
pub fn inline_item_at(text: String, at: u32) -> Option<InlineItem> {
    api::inline_item_at(&text, at)
}

/// Give the link at `at` (UTF-16) another address (`flowie_doc::api::set_link_address`).
#[uniffi::export]
pub fn set_link_address(text: String, at: u32, address: String) -> Option<FormattedText> {
    api::set_link_address(&text, at, &address)
}

/// Keep only the words of the link at `at` (UTF-16) (`flowie_doc::api::remove_link`).
#[uniffi::export]
pub fn remove_link(text: String, at: u32) -> Option<FormattedText> {
    api::remove_link(&text, at)
}

/// `tag` with another name (`flowie_doc::api::renamed_tag`).
#[uniffi::export]
pub fn renamed_tag(tag: String, entered: String) -> Option<String> {
    api::renamed_tag(&tag, &entered)
}

/// Replace `start..end` (UTF-16) of `text` with `new`, the caret at `caret`
/// (`flowie_doc::api::replace_text`).
#[uniffi::export]
pub fn replace_text(text: String, start: u32, end: u32, new: String, code: bool, caret: Option<u32>) -> FormattedText {
    api::replace_text(&text, start, end, &new, code, caret)
}

/// What copying `start..end` (UTF-16) of `text` gives (`flowie_doc::api::copy_text`).
#[uniffi::export]
pub fn copy_text(text: String, start: u32, end: u32, code: bool, caret: Option<u32>) -> String {
    api::copy_text(&text, start, end, code, caret)
}

/// Set or clear (`None`) the text color of `start..end` (UTF-16) in `text`
/// (`flowie_doc::api::recolor_text`).
#[uniffi::export]
pub fn recolor_text(text: String, start: u32, end: u32, color: Option<u8>) -> FormattedText {
    api::recolor_text(&text, start, end, color)
}

/// The active color (`0..7`) when every non-marker character in UTF-16 `start..end` (or at the
/// caret) shares a single color (`flowie_doc::api::active_text_color`).
#[uniffi::export]
pub fn active_text_color(text: String, start: u32, end: u32) -> Option<u8> {
    api::active_text_color(&text, start, end)
}

/// Detect an inline completion trigger (`[[`, `/`, `、`, `#`, `@`) at `caret_utf16`
/// (`flowie_doc::api::detect_inline_trigger`).
#[uniffi::export]
pub fn detect_inline_trigger(text: String, caret_utf16: u32) -> Option<InlineTrigger> {
    api::detect_inline_trigger(&text, caret_utf16)
}

/// Where sync stands.
#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum SyncStatus {
    Off,
    Syncing,
    Synced,
    Offline { error: String },
}

/// Told from a background thread when sync has something for [`Outline::pump_sync`]. The app
/// schedules that on the thread it uses the outline from.
#[uniffi::export(with_foreign)]
pub trait SyncObserver: Send + Sync {
    fn wake(&self);
}

/// A record as a native sync engine moves it (CloudKit: one CKRecord). `etag` is opaque to
/// Rust: for CloudKit, the record's archived system fields, which make the next save
/// conditional on that version.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct WireRecord {
    pub id: String,
    pub etag: Option<String>,
    /// The envelope as JSON; stored in one encrypted field. Empty for
    /// an image file.
    pub envelope: String,
    /// An image file (CloudKit: a `Blob` record) instead of a record; `id` is its name there.
    pub file: Option<WireFileRecord>,
}

/// What came of records a native engine fetched ([`Outline::on_fetched`]).
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct FetchedRecords {
    /// The outline changed, or an image file came that a row shows (its `image` now has a
    /// size): the app re-reads its page.
    pub changed: bool,
    /// What became of each image file among them, for the sync log.
    pub files: Vec<FetchedFile>,
}

/// What became of one fetched image file: `kept`, `had it already`, or why it was dropped.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct FetchedFile {
    pub id: String,
    pub kept: bool,
    pub verdict: String,
}

/// An image file as a native sync engine moves it (CloudKit: a `Blob` record's CKAsset and the
/// fields beside it): where the file is (in the image folder, to send; the engine's download,
/// when fetched), its size in pixels (0 when not known) and its MIME type.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct WireFileRecord {
    pub path: String,
    pub width: u32,
    pub height: u32,
    pub mime: String,
}

/// How the native engine answered one save.
#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum SaveOutcome {
    Saved {
        id: String,
        etag: String,
    },
    /// The backend has a newer version (CloudKit: serverRecordChanged): here it is.
    Conflict {
        server: WireRecord,
    },
    /// Not saved for another reason; it is sent again later.
    Failed {
        id: String,
        error: String,
    },
}

impl From<Wire> for WireRecord {
    fn from(wire: Wire) -> Self {
        let file = wire.file.map(|f| WireFileRecord { path: f.path, width: f.width, height: f.height, mime: f.mime });
        WireRecord { id: wire.id, etag: wire.etag, envelope: wire.envelope, file }
    }
}

impl From<WireRecord> for Wire {
    fn from(record: WireRecord) -> Self {
        let file = record.file.map(|f| WireFile { path: f.path, width: f.width, height: f.height, mime: f.mime });
        Wire { id: record.id, etag: record.etag, envelope: record.envelope, file }
    }
}

impl From<SaveOutcome> for NativeSaved {
    fn from(outcome: SaveOutcome) -> Self {
        match outcome {
            SaveOutcome::Saved { id, etag } => NativeSaved::Saved { id, etag },
            SaveOutcome::Conflict { server } => NativeSaved::Conflict { server: server.into() },
            SaveOutcome::Failed { id, error } => NativeSaved::Failed { id, error },
        }
    }
}

struct State {
    outline: api::Outline,
    sync: Option<SyncDriver>,
    /// Untouched tutorial id captured at the start of a first self-hosted sync while saves are held.
    first_sync_tutorial: Option<String>,
    /// The engine a native sync engine drives (CloudKit), between `begin_native_sync` and
    /// `end_native_sync`.
    native: Option<NativeSync>,
}

/// An open outline: `flowie_doc::api::Outline` (see there for what each call does), behind a
/// lock for Swift, with native sync on top.
#[derive(uniffi::Object)]
pub struct Outline {
    state: Mutex<State>,
}

impl Outline {
    fn new(outline: api::Outline) -> Arc<Self> {
        Arc::new(Outline { state: Mutex::new(State { outline, sync: None, first_sync_tutorial: None, native: None }) })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Run `f` on the facade.
    fn with<T>(&self, f: impl FnOnce(&mut api::Outline) -> T) -> T {
        f(&mut self.lock().outline)
    }
}

#[uniffi::export]
impl Outline {
    /// Open (or create) the outline database at `db`, its images beside it.
    #[uniffi::constructor]
    pub fn open(db: String) -> Result<Arc<Self>, FlowieError> {
        Ok(Outline::new(api::Outline::open(Path::new(&db))?))
    }

    /// An outline kept only in memory (previews and tests).
    #[uniffi::constructor]
    pub fn in_memory() -> Arc<Self> {
        Outline::new(api::Outline::in_memory())
    }

    pub fn page(&self, root: Option<String>) -> Result<Vec<RowView>, FlowieError> {
        self.with(|o| o.page(root.as_deref()))
    }

    pub fn page_matching(&self, root: Option<String>, query: Option<String>) -> Result<Vec<RowView>, FlowieError> {
        self.with(|o| o.page_matching(root.as_deref(), query.as_deref()))
    }

    pub fn page_packed(&self, root: Option<String>) -> Result<Vec<u8>, FlowieError> {
        self.with(|o| o.page_packed(root.as_deref()))
    }

    pub fn page_levels(&self, root: Option<String>) -> Result<u8, FlowieError> {
        self.with(|o| o.page_levels(root.as_deref()))
    }

    pub fn rows(&self, ids: Vec<String>, root: Option<String>) -> Result<Vec<RowView>, FlowieError> {
        self.with(|o| o.rows(&ids, root.as_deref()))
    }

    pub fn create(&self, parent: Option<String>, index: u32, text: String) -> Result<EditOutcome, FlowieError> {
        self.with(|o| o.create(parent.as_deref(), index, &text))
    }

    pub fn create_after(&self, sibling: String, text: String) -> Result<EditOutcome, FlowieError> {
        self.with(|o| o.create_after(&sibling, &text))
    }

    pub fn set_text(&self, id: String, text: String) -> Result<EditOutcome, FlowieError> {
        self.with(|o| o.set_text(&id, &text))
    }

    pub fn set_note(&self, id: String, note: String) -> Result<EditOutcome, FlowieError> {
        self.with(|o| o.set_note(&id, &note))
    }

    pub fn set_completed(&self, id: String, completed: bool) -> Result<EditOutcome, FlowieError> {
        self.with(|o| o.set_completed(&id, completed))
    }

    pub fn set_kind(&self, id: String, kind: String) -> Result<EditOutcome, FlowieError> {
        self.with(|o| o.set_kind(&id, &kind))
    }

    pub fn indent(&self, id: String) -> Result<EditOutcome, FlowieError> {
        self.with(|o| o.indent(&id))
    }

    pub fn outdent(&self, id: String, root: Option<String>) -> Result<EditOutcome, FlowieError> {
        self.with(|o| o.outdent(&id, root.as_deref()))
    }

    pub fn move_up(&self, id: String, root: Option<String>) -> Result<EditOutcome, FlowieError> {
        self.with(|o| o.move_up(&id, root.as_deref()))
    }

    pub fn move_down(&self, id: String, root: Option<String>) -> Result<EditOutcome, FlowieError> {
        self.with(|o| o.move_down(&id, root.as_deref()))
    }

    pub fn enter(&self, id: String, start: u32, end: u32, root: Option<String>) -> Result<EditOutcome, FlowieError> {
        self.with(|o| o.enter(&id, start, end, root.as_deref()))
    }

    pub fn backspace_at_start(&self, id: String, root: Option<String>) -> Result<EditOutcome, FlowieError> {
        self.with(|o| o.backspace_at_start(&id, root.as_deref()))
    }

    pub fn delete(&self, id: String) -> Result<EditOutcome, FlowieError> {
        self.with(|o| o.delete(&id))
    }

    pub fn undo(&self) -> EditOutcome {
        self.with(|o| o.undo())
    }

    pub fn redo(&self) -> EditOutcome {
        self.with(|o| o.redo())
    }

    pub fn can_undo(&self) -> bool {
        self.with(|o| o.can_undo())
    }

    pub fn can_redo(&self) -> bool {
        self.with(|o| o.can_redo())
    }

    pub fn set_collapsed(&self, id: String, collapsed: bool) -> Result<EditOutcome, FlowieError> {
        self.with(|o| o.set_collapsed(&id, collapsed))
    }

    pub fn expand_to_level(&self, root: Option<String>, levels: u32) -> Result<EditOutcome, FlowieError> {
        self.with(|o| o.expand_to_level(root.as_deref(), levels))
    }

    pub fn move_to(&self, id: String, parent: Option<String>) -> Result<EditOutcome, FlowieError> {
        self.with(|o| o.move_to(&id, parent.as_deref()))
    }

    pub fn drop_place(
        &self,
        root: Option<String>,
        dragged: Option<String>,
        above: Option<String>,
        above_depth: u16,
        below_depth: Option<u16>,
        depth: u16,
    ) -> Result<Option<DropPlace>, FlowieError> {
        self.with(|o| o.drop_place(root.as_deref(), dragged.as_deref(), above.as_deref(), above_depth, below_depth, depth))
    }

    pub fn drop_bullet(&self, id: String, place: DropPlace) -> Result<EditOutcome, FlowieError> {
        self.with(|o| o.drop_bullet(&id, &place))
    }

    pub fn hide_completed(&self) -> bool {
        self.with(|o| o.hide_completed())
    }

    pub fn set_hide_completed(&self, hide: bool) {
        self.with(|o| o.set_hide_completed(hide));
    }

    pub fn bullet(&self, id: String) -> Result<BulletView, FlowieError> {
        self.with(|o| o.bullet(&id))
    }

    pub fn backlinks(&self, id: String) -> Result<Vec<BacklinkView>, FlowieError> {
        self.with(|o| o.backlinks(&id))
    }

    pub fn index_pages(&self) -> Vec<IndexedPage> {
        self.with(|o| o.index_pages())
    }

    pub fn starred(&self) -> Vec<BulletView> {
        self.with(|o| o.starred())
    }

    pub fn saved_searches(&self) -> Vec<String> {
        self.with(|o| o.saved_searches())
    }

    pub fn set_starred(&self, id: String, starred: bool) -> Result<(), FlowieError> {
        self.with(|o| o.set_starred(&id, starred))
    }

    pub fn search(&self, query: String, limit: u32) -> Vec<BulletView> {
        self.with(|o| o.search(&query, limit))
    }

    pub fn quick_find(&self, query: String, exclude: Vec<String>, limit: u32) -> Vec<BulletView> {
        self.with(|o| o.quick_find(&query, &exclude, limit))
    }

    pub fn link(&self, id: String, untitled: String) -> Result<String, FlowieError> {
        self.with(|o| o.link(&id, &untitled))
    }

    pub fn trashed(&self) -> Vec<TrashView> {
        self.with(|o| o.trashed())
    }

    pub fn restore(&self, id: String) -> Result<EditOutcome, FlowieError> {
        self.with(|o| o.restore(&id))
    }

    pub fn journal_day(&self, date: String) -> Result<Option<String>, FlowieError> {
        self.with(|o| o.journal_day(&date))
    }

    pub fn journal_date(&self, id: String) -> Option<String> {
        self.with(|o| o.journal_date(&id))
    }

    pub fn open_day(&self, date: String) -> Result<EditOutcome, FlowieError> {
        self.with(|o| o.open_day(&date))
    }

    pub fn journal_append(&self, date: String, text: String) -> Result<EditOutcome, FlowieError> {
        self.with(|o| o.journal_append(&date, &text))
    }

    pub fn journal_share(&self, date: String, key: String, text: String, url: String) -> Result<EditOutcome, FlowieError> {
        self.with(|o| o.journal_share(&date, &key, &text, &url))
    }

    pub fn journal_capture(&self, date: String) -> Result<EditOutcome, FlowieError> {
        self.with(|o| o.journal_capture(&date))
    }

    pub fn calendar_marks(&self) -> CalendarMarks {
        self.with(|o| o.calendar_marks())
    }

    pub fn retarget_link(&self, text: String, at: u32, id: String) -> Option<FormattedText> {
        self.with(|o| o.retarget_link(&text, at, &id))
    }

    pub fn tag_uses(&self, tag: String) -> u32 {
        self.with(|o| o.tag_uses(&tag))
    }

    pub fn rename_tag(&self, tag: String, new: String) -> EditOutcome {
        self.with(|o| o.rename_tag(&tag, &new))
    }

    pub fn complete_tags(&self, sigil: String, query: String, limit: u32) -> Vec<TagCompletion> {
        self.with(|o| o.complete_tags(&sigil, &query, limit))
    }

    pub fn complete_links(&self, query: String, exclude_id: Option<String>, limit: u32) -> LinkCompletion {
        self.with(|o| o.complete_links(&query, exclude_id.as_deref(), limit))
    }

    pub fn create_page_and_link(
        &self,
        id: String,
        replace_start: u32,
        replace_end: u32,
        title: String,
    ) -> Result<EditOutcome, FlowieError> {
        self.with(|o| o.create_page_and_link(&id, replace_start, replace_end, &title))
    }

    pub fn templates(&self) -> Vec<TemplateView> {
        self.with(|o| o.templates())
    }

    pub fn is_template(&self, id: String) -> bool {
        self.with(|o| o.is_template(&id))
    }

    pub fn set_template(&self, id: String, enabled: bool) -> Result<(), FlowieError> {
        self.with(|o| o.set_template(&id, enabled))
    }

    pub fn insert_template(
        &self,
        id: String,
        replace_start: u32,
        replace_end: u32,
        template_id: String,
        root: Option<String>,
        weekday: Option<String>,
    ) -> Result<EditOutcome, FlowieError> {
        self.with(|o| o.insert_template(&id, replace_start, replace_end, &template_id, root.as_deref(), weekday.as_deref()))
    }

    pub fn mirror_to(&self, ids: Vec<String>, parent: Option<String>) -> Result<EditOutcome, FlowieError> {
        self.with(|o| o.mirror_to(&ids, parent.as_deref()))
    }

    pub fn insert_mirror(
        &self,
        at_id: String,
        replace_start: u32,
        replace_end: u32,
        source_id: String,
    ) -> Result<EditOutcome, FlowieError> {
        self.with(|o| o.insert_mirror(&at_id, replace_start, replace_end, &source_id))
    }

    pub fn insert_images(&self, paths: Vec<String>, at: Option<String>, page: Option<String>) -> Result<EditOutcome, FlowieError> {
        self.with(|o| o.insert_images(&paths, at.as_deref(), page.as_deref()))
    }

    pub fn block_roots(&self, ids: Vec<String>, root: Option<String>) -> Result<Vec<String>, FlowieError> {
        self.with(|o| o.block_roots(&ids, root.as_deref()))
    }

    pub fn duplicate(&self, id: String) -> Result<EditOutcome, FlowieError> {
        self.with(|o| o.duplicate(&id))
    }

    pub fn duplicate_many(&self, ids: Vec<String>) -> Result<BatchEditOutcome, FlowieError> {
        self.with(|o| o.duplicate_many(&ids))
    }

    pub fn indent_many(&self, ids: Vec<String>, root: Option<String>) -> Result<EditOutcome, FlowieError> {
        self.with(|o| o.indent_many(&ids, root.as_deref()))
    }

    pub fn outdent_many(&self, ids: Vec<String>, root: Option<String>) -> Result<EditOutcome, FlowieError> {
        self.with(|o| o.outdent_many(&ids, root.as_deref()))
    }

    pub fn move_up_many(&self, ids: Vec<String>, root: Option<String>) -> Result<EditOutcome, FlowieError> {
        self.with(|o| o.move_up_many(&ids, root.as_deref()))
    }

    pub fn move_down_many(&self, ids: Vec<String>, root: Option<String>) -> Result<EditOutcome, FlowieError> {
        self.with(|o| o.move_down_many(&ids, root.as_deref()))
    }

    pub fn move_many_to(&self, ids: Vec<String>, parent: Option<String>) -> Result<EditOutcome, FlowieError> {
        self.with(|o| o.move_many_to(&ids, parent.as_deref()))
    }

    pub fn set_completed_many(&self, ids: Vec<String>, completed: Option<bool>) -> Result<EditOutcome, FlowieError> {
        self.with(|o| o.set_completed_many(&ids, completed))
    }

    pub fn set_kind_many(&self, ids: Vec<String>, kind: String) -> Result<EditOutcome, FlowieError> {
        self.with(|o| o.set_kind_many(&ids, &kind))
    }

    pub fn set_color_many(&self, ids: Vec<String>, color: Option<u8>) -> Result<EditOutcome, FlowieError> {
        self.with(|o| o.set_color_many(&ids, color))
    }

    pub fn delete_many(&self, ids: Vec<String>) -> Result<EditOutcome, FlowieError> {
        self.with(|o| o.delete_many(&ids))
    }

    pub fn export_text(&self, format: ExportFormat, root: Option<String>) -> Result<String, FlowieError> {
        self.with(|o| o.export_text(format, root.as_deref()))
    }

    pub fn import_text(&self, content: String, parent: Option<String>) -> Result<ImportOutcome, FlowieError> {
        self.with(|o| o.import_text(&content, parent.as_deref()))
    }

    pub fn export_package_to_path(
        &self,
        root: Option<String>,
        dest_path: String,
        include_completion: bool,
        include_notes: bool,
        include_images: bool,
        author_name: String,
    ) -> Result<(), FlowieError> {
        self.with(|o| {
            o.export_package_to_path(root.as_deref(), &dest_path, include_completion, include_notes, include_images, &author_name)
        })
    }

    pub fn inspect_package_at_path(&self, path: String) -> Result<PackageInspection, FlowieError> {
        self.with(|o| o.inspect_package_at_path(&path))
    }

    pub fn import_package_at_path(
        &self,
        path: String,
        parent: Option<String>,
        keep_completion: bool,
    ) -> Result<ImportOutcome, FlowieError> {
        self.with(|o| o.import_package_at_path(&path, parent.as_deref(), keep_completion))
    }

    pub fn update_package_at_path(&self, path: String, take_theirs: Vec<String>) -> Result<EditOutcome, FlowieError> {
        self.with(|o| o.update_package_at_path(&path, &take_theirs))
    }

    pub fn should_seed_tutorial(&self) -> bool {
        self.with(|o| o.should_seed_tutorial())
    }

    pub fn insert_tutorial(&self, text: String, icon: Option<String>, seed: bool) -> String {
        self.with(|o| o.insert_tutorial(&text, icon.as_deref(), seed))
    }

    pub fn untouched_tutorial(&self) -> Option<String> {
        self.with(|o| o.untouched_tutorial())
    }

    pub fn discard_tutorial(&self, id: String) -> bool {
        self.with(|o| o.discard_tutorial(&id))
    }

    pub fn lost_copies(&self) -> Vec<LostCopyView> {
        self.with(|o| o.lost_copies())
    }

    pub fn restore_lost(&self, index: u32) -> EditOutcome {
        self.with(|o| o.restore_lost(index))
    }

    pub fn dismiss_lost(&self, index: u32) -> bool {
        self.with(|o| o.dismiss_lost(index))
    }

    pub fn set_editing(&self, id: Option<String>) -> Result<(), FlowieError> {
        self.with(|o| o.set_editing(id.as_deref()))
    }

    pub fn flush(&self) -> Result<(), FlowieError> {
        self.with(|o| o.flush())
    }

    pub fn is_empty(&self) -> bool {
        self.with(|o| o.is_empty())
    }

    /// Sync with a self-hosted server (`flowie-server`) from now on, replacing any sync
    /// running. `observer` hears when to call [`pump_sync`](Self::pump_sync).
    pub fn start_sync(&self, server: String, token: String, observer: Arc<dyn SyncObserver>) {
        let mut state = self.lock();
        state.sync = None;
        state.first_sync_tutorial = None;
        let server = server.trim().trim_end_matches('/').to_string();
        state.outline.ws.use_remote(&format!("{server}#outline"));
        let first = state.outline.ws.cursor().is_none();
        let tutorial = if first { state.outline.untouched_tutorial() } else { None };
        let token = token.trim().to_string();
        let mut driver =
            SyncDriver::start(&state.outline.ws, move || Box::new(HttpBackend::new(&server, "outline", &token)), move || observer.wake());
        if tutorial.is_some() {
            driver.hold_saves();
        }
        state.first_sync_tutorial = tutorial;
        state.sync = Some(driver);
        let State { outline, sync, .. } = &mut *state;
        if let Some(driver) = sync {
            driver.pump(&mut outline.ws);
        }
    }

    pub fn stop_sync(&self) {
        let mut state = self.lock();
        state.sync = None;
        state.first_sync_tutorial = None;
    }

    /// Send what changed here and take what came in. Returns whether the outline changed, so
    /// the app re-reads its page.
    pub fn pump_sync(&self) -> bool {
        let mut state = self.lock();
        let mut changed = {
            let State { outline, sync, .. } = &mut *state;
            let Some(driver) = sync.as_mut() else { return false };
            driver.pump(&mut outline.ws)
        };
        if state.first_sync_tutorial.is_some() && state.sync.as_ref().is_some_and(SyncDriver::caught_up) {
            let tid = state.first_sync_tutorial.take();
            let received = state.sync.as_ref().map_or(0, SyncDriver::received);
            if received > 0 {
                if let Some(tid) = tid {
                    changed |= state.outline.discard_tutorial(&tid);
                }
            }
            let State { outline, sync, .. } = &mut *state;
            if let Some(driver) = sync.as_mut() {
                driver.release_saves();
                changed |= driver.pump(&mut outline.ws);
            }
        }
        changed
    }

    /// Let a native sync engine (CloudKit's CKSyncEngine) drive sync from now on, keeping its
    /// place under `remote` (for example `icloud`). It schedules the calls below itself.
    /// Returns whether this is a fresh start with that backend (`Workspace::use_remote`):
    /// everything here waits to be sent, and the native engine should drop the place it kept
    /// in the backend's changes and fetch from the beginning.
    pub fn begin_native_sync(&self, remote: String) -> bool {
        let mut state = self.lock();
        state.sync = None;
        let fresh = state.outline.ws.use_remote(&remote);
        state.native = Some(NativeSync::new());
        fresh
    }

    pub fn end_native_sync(&self) {
        self.lock().native = None;
    }

    /// Send every record again: the backend lost them (the user deleted the app's iCloud data,
    /// or another account signed in).
    pub fn resend_all(&self) {
        let mut state = self.lock();
        let State { outline, native, .. } = &mut *state;
        match native {
            Some(native) => native.resend_all(&mut outline.ws),
            None => outline.ws.resend_all(),
        }
    }

    /// Ids with something to send, for the native engine's list of pending saves (image files
    /// whose save failed included).
    pub fn unsent_ids(&self, limit: u32) -> Vec<String> {
        let state = self.lock();
        match &state.native {
            Some(native) => native.to_send(&state.outline.ws, limit as usize),
            None => NativeSync::unsent_ids(&state.outline.ws, limit as usize),
        }
    }

    /// The next records to save, at most `limit`, each from the version last seen.
    pub fn next_saves(&self, limit: u32) -> Vec<WireRecord> {
        let mut state = self.lock();
        let State { outline, native, .. } = &mut *state;
        let Some(native) = native else { return Vec::new() };
        native.next_saves(&mut outline.ws, limit as usize).into_iter().map(WireRecord::from).collect()
    }

    /// The native engine answered saves.
    pub fn on_saved(&self, outcomes: Vec<SaveOutcome>) {
        let mut state = self.lock();
        let State { outline, native, .. } = &mut *state;
        let Some(native) = native else { return };
        native.on_saved(&mut outline.ws, outcomes.into_iter().map(NativeSaved::from).collect());
    }

    /// Records the native engine fetched, and where it is now (CloudKit keeps its own change
    /// token: pass anything that marks progress, or an empty string). Says whether the outline
    /// changed, and what became of each image file.
    pub fn on_fetched(&self, records: Vec<WireRecord>, cursor: String) -> FetchedRecords {
        let mut state = self.lock();
        let State { outline, native, .. } = &mut *state;
        let records: Vec<Wire> = records.into_iter().map(Wire::from).collect();
        let Some(native) = native else {
            let files = records.iter().filter(|r| r.file.is_some());
            let files = files.map(|r| FetchedFile { id: r.id.clone(), kept: false, verdict: "dropped: sync isn't running".into() });
            return FetchedRecords { changed: false, files: files.collect() };
        };
        let fetched = native.on_fetched(&mut outline.ws, &records, &cursor);
        let files = fetched.files.into_iter().map(|(id, taken)| FetchedFile {
            id,
            kept: matches!(taken, FileTaken::Kept | FileTaken::Had),
            verdict: taken.to_string(),
        });
        FetchedRecords { changed: fetched.changed, files: files.collect() }
    }

    /// The names of image files rows here show but this device doesn't have, at most
    /// `limit`: the native engine asks the backend for them by name.
    pub fn missing_files(&self, limit: u32) -> Vec<String> {
        NativeSync::missing_files(&self.lock().outline.ws, limit as usize)
    }

    pub fn sync_status(&self) -> SyncStatus {
        let state = self.lock();
        match &state.sync {
            None => SyncStatus::Off,
            Some(driver) => match driver.phase(&state.outline.ws) {
                SyncPhase::Syncing => SyncStatus::Syncing,
                SyncPhase::Synced => SyncStatus::Synced,
                SyncPhase::Offline(error) => SyncStatus::Offline { error },
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use flowie_core::{BlockKind, ROOT};

    use super::*;

    /// Add a bullet; its id.
    fn add(outline: &Outline, parent: Option<&str>, index: u32, text: &str) -> String {
        outline.create(parent.map(String::from), index, text.into()).unwrap().focus.unwrap().id
    }

    /// The binding hands the facade's results and errors through (the facade's own tests are
    /// in `flowie_doc::api`).
    #[test]
    fn calls_reach_the_facade_and_errors_cross() {
        let outline = Outline::in_memory();
        let a = add(&outline, None, 0, "first");
        add(&outline, Some(&a), 0, "child");
        assert_eq!(outline.page(None).unwrap().len(), 2);
        assert!(matches!(outline.set_text("nope".into(), "x".into()), Err(FlowieError::NoSuchBullet { .. })));
        assert!(matches!(outline.open_day("tomorrow".into()), Err(FlowieError::NotADate { .. })));
        assert!(outline.undo().structure_changed);
        assert_eq!(markup("**b**".into()).len(), 3);
        assert_eq!(toggle_format("a".into(), 0, 1, TextFormat::Bold).text, "**a**");
        assert_eq!(outline.sync_status(), SyncStatus::Off);
    }

    /// What CKSyncEngine does, against the in-memory backend: send what is pending, answer
    /// with the server's outcomes, fetch what changed.
    fn native_round(outline: &Outline, server: &mut flowie_sync::MemoryServer, cursor: &mut Option<String>) {
        loop {
            let saves = outline.next_saves(50);
            if saves.is_empty() {
                break;
            }
            let results = server.modify(saves.iter().filter_map(|w| Wire::from(w.clone()).to_envelope()).collect());
            let outcomes = results
                .into_iter()
                .map(|r| match r {
                    flowie_sync::SaveResult::Saved { id, etag } => SaveOutcome::Saved { id, etag },
                    flowie_sync::SaveResult::Conflict { server } => SaveOutcome::Conflict { server: Wire::from_envelope(server).into() },
                    flowie_sync::SaveResult::Failed { id, error } => SaveOutcome::Failed { id, error },
                })
                .collect();
            outline.on_saved(outcomes);
        }
        let batch = server.changes(cursor.as_deref(), 500);
        *cursor = Some(batch.cursor.clone());
        outline.on_fetched(batch.records.into_iter().map(|e| Wire::from_envelope(e).into()).collect(), batch.cursor);
    }

    #[test]
    fn a_native_engine_syncs_two_outlines_through_its_backend() {
        let mut server = flowie_sync::MemoryServer::new();
        let (a, b) = (Outline::in_memory(), Outline::in_memory());
        let (mut ca, mut cb) = (None, None);
        for outline in [&a, &b] {
            outline.begin_native_sync("icloud".into());
        }
        let x = add(&a, None, 0, "from a");
        assert_eq!(a.unsent_ids(10), std::slice::from_ref(&x));
        native_round(&a, &mut server, &mut ca);
        assert!(a.unsent_ids(10).is_empty());
        native_round(&b, &mut server, &mut cb);
        assert_eq!(b.page(None).unwrap()[0].text, "from a");

        // Both edit x; b saves second and its save conflicts, then both edits survive.
        a.set_text(x.clone(), "a's text".into()).unwrap();
        b.set_note(x.clone(), "b's note".into()).unwrap();
        native_round(&a, &mut server, &mut ca);
        native_round(&b, &mut server, &mut cb);
        native_round(&b, &mut server, &mut cb);
        native_round(&a, &mut server, &mut ca);
        for outline in [&a, &b] {
            let row = &outline.page(None).unwrap()[0];
            assert_eq!((row.text.as_str(), row.note.as_str()), ("a's text", "b's note"));
            assert!(outline.unsent_ids(10).is_empty());
        }
    }

    #[test]
    fn an_image_file_synced_natively_gives_its_row_a_size() {
        let dir = tempfile::tempdir().unwrap();
        let open = |name: &str| Outline::open(dir.path().join(name).to_string_lossy().into_owned()).unwrap();
        let (mac, iphone) = (open("mac.sqlite"), open("iphone.sqlite"));
        mac.begin_native_sync("icloud".into());
        iphone.begin_native_sync("icloud".into());
        let gif = b"GIF89a\x06\x00\x04\x00".to_vec();
        let id = {
            let mut state = mac.lock();
            let ws = &mut state.outline.ws;
            let info = ws.image_dir.as_ref().unwrap().put(&gif).unwrap();
            let name = info.name.clone();
            ws.record_blob(info);
            let id = ws.tree.create_at(ROOT, 0, "");
            let mut node = ws.tree.node(id).clone();
            node.kind = BlockKind::Image;
            node.image = name;
            ws.tree.put(node);
            ws.commit_with_imports(None, None, None);
            id.to_string()
        };
        let saves = mac.next_saves(10);
        assert_eq!(saves.len(), 2);
        let file = saves[0].file.clone().expect("the file goes first");
        assert_eq!((file.width, file.height, file.mime.as_str()), (6, 4, "image/gif"));
        assert!(saves[1].file.is_none() && saves[1].id == id);
        mac.on_saved(saves.iter().map(|w| SaveOutcome::Saved { id: w.id.clone(), etag: "e".into() }).collect());
        assert!(mac.unsent_ids(10).is_empty());

        // CloudKit hands the file over from where it downloaded it, after the row.
        let download = dir.path().join("asset");
        std::fs::write(&download, &gif).unwrap();
        let mut row = saves[1].clone();
        row.etag = Some("e".into());
        assert!(iphone.on_fetched(vec![row], "icloud".into()).changed);
        let before = iphone.page(None).unwrap()[0].image.clone().unwrap();
        assert_eq!((before.width, before.height), (0, 0), "a placeholder until the file comes");
        let blob = WireRecord { file: Some(WireFileRecord { path: download.to_string_lossy().into_owned(), ..file }), ..saves[0].clone() };
        let fetched = iphone.on_fetched(vec![blob], "icloud".into());
        assert!(fetched.changed, "the row is shown again");
        assert_eq!((fetched.files.len(), fetched.files[0].kept, fetched.files[0].verdict.as_str()), (1, true, "kept"));
        let after = iphone.page(None).unwrap()[0].image.clone().unwrap();
        assert_eq!((after.width, after.height), (6, 4));
        assert!(std::path::Path::new(after.path.as_deref().unwrap()).is_file());
    }

    #[test]
    fn a_database_from_a_newer_flowie_is_refused_and_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("outline.sqlite");
        let db = path.to_string_lossy().into_owned();
        let outline = Outline::open(db.clone()).unwrap();
        add(&outline, None, 0, "kept");
        outline.flush().unwrap();
        drop(outline);
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(
            "PRAGMA wal_checkpoint(TRUNCATE); PRAGMA user_version = 999; UPDATE meta SET value = '999' WHERE key = 'min_reader';",
        )
        .unwrap();
        drop(conn);
        let bytes = std::fs::read(&path).unwrap();
        match Outline::open(db) {
            Err(FlowieError::TooNew { found: 999, .. }) => {}
            Err(other) => panic!("{other}"),
            Ok(_) => panic!("opened"),
        }
        assert_eq!(std::fs::read(&path).unwrap(), bytes, "the file is untouched");
    }

    #[test]
    fn extended_outline_operations_reach_the_facade() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("ffi.sqlite").to_string_lossy().into_owned();
        let outline = Outline::open(db).unwrap();

        let a = add(&outline, None, 0, "Project #work");
        let b = outline.create_after(a.clone(), "Step 1".into()).unwrap().focus.unwrap().id;
        outline.set_kind(b.clone(), "numbered".into()).unwrap();
        assert_eq!(outline.rows(vec![b.clone()], None).unwrap()[0].number, 1);

        // Text helpers & triggers
        let colored = recolor_text("hello".into(), 0, 5, Some(0));
        assert_eq!(colored.text, "{red}hello{/}");
        assert_eq!(active_text_color(colored.text, 5, 10), Some(0));
        assert_eq!(
            detect_inline_trigger("see [[Proj".into(), 10).map(|t| (t.kind, t.start, t.query)),
            Some((api::InlineTriggerKind::Link, 4, "Proj".into()))
        );

        // Completions, templates, mirrors, calendar marks
        assert_eq!(outline.complete_tags("#".into(), "wo".into(), 5)[0].tag, "#work");
        assert!(!outline.complete_links("Project".into(), None, 5).bullets.is_empty());
        let linked = outline.create_page_and_link(b.clone(), 6, 6, "Spec".into()).unwrap();
        assert!(linked.structure_changed);

        outline.set_template(a.clone(), true).unwrap();
        assert!(outline.is_template(a.clone()));
        assert_eq!(outline.templates().len(), 1);
        let tpl_target = add(&outline, None, 2, "/proj");
        outline.insert_template(tpl_target, 0, 5, a.clone(), None, Some("Monday".into())).unwrap();

        let mirror_out = outline.mirror_to(vec![a.clone()], None).unwrap();
        let m_id = mirror_out.focus.unwrap().id;
        assert!(outline.rows(vec![m_id], None).unwrap()[0].is_mirror);

        outline.open_day("2026-12-07".into()).unwrap();
        assert_eq!(outline.calendar_marks().journal_days, ["2026-12-07"]);

        // Batch operations & packages
        let dup = outline.duplicate_many(vec![b.clone()]).unwrap();
        assert_eq!(dup.ids.len(), 1);
        let c = dup.ids[0].clone();
        assert_eq!(outline.block_roots(vec![c.clone(), b.clone()], None).unwrap(), vec![b.clone(), c.clone()]);
        outline.indent_many(vec![b.clone(), c.clone()], None).unwrap();
        outline.outdent_many(vec![b.clone(), c.clone()], None).unwrap();
        outline.set_completed_many(vec![b.clone(), c.clone()], Some(true)).unwrap();
        outline.set_color_many(vec![b.clone(), c.clone()], Some(4)).unwrap();
        outline.set_kind_many(vec![b.clone(), c.clone()], "todo".into()).unwrap();

        let md = outline.export_text(ExportFormat::Markdown, None).unwrap();
        assert!(md.contains("Project"));
        let pkg_path = dir.path().join("shared.flowie").to_string_lossy().into_owned();
        outline.export_package_to_path(Some(a), pkg_path.clone(), true, true, true, "Tester".into()).unwrap();

        let other_db = dir.path().join("other.sqlite").to_string_lossy().into_owned();
        let other = Outline::open(other_db).unwrap();
        let inspection = other.inspect_package_at_path(pkg_path.clone()).unwrap();
        assert!(!inspection.already_imported);
        assert!(other.import_package_at_path(pkg_path, None, true).unwrap().count >= 1);

        outline.delete_many(vec![b, c]).unwrap();
    }

    #[test]
    fn layout_math_emits_paths_rules_colors_and_cjk_fallback_text() {
        let repaired = layout_math(r"\frac{1}{2} + \foo".into(), false).expect("malformed formula renders tolerantly");
        assert!(repaired.width > 0.0 && !repaired.items.is_empty());
        assert!(repaired.items.iter().any(|i| matches!(
            i,
            MathDrawItem::Path { color, .. } | MathDrawItem::Text { color, .. } if !color.uses_foreground && color.r > 0.5
        )));
        let deep = format!("{}x{}", "{".repeat(40), "}".repeat(40));
        assert_eq!(layout_math(deep, false), None);
        assert!(validate_math(r"\frac{1".into(), false).is_some());
        assert_eq!(validate_math(r"x^2".into(), false), None);

        // Fraction produces glyph paths + horizontal fraction bar rule.
        let frac = layout_math(r"\frac{a}{b}".into(), true).expect("fraction lays out");
        assert!(frac.width > 0.0 && frac.height > 0.0 && frac.depth > 0.0);
        assert!(frac.items.iter().any(|i| matches!(i, MathDrawItem::Rule { width, thickness, .. } if *width > 0.0 && *thickness > 0.0)));
        assert!(frac
            .items
            .iter()
            .any(|i| matches!(i, MathDrawItem::Path { commands, fill: true, color } if !commands.is_empty() && color.uses_foreground)));

        // Radical sign (`\sqrt{x}`) and summation (`\sum_{i=1}^n`) lay out in both inline & display.
        let sqrt_scene = layout_math(r"\sqrt{x}".into(), false).expect("sqrt");
        assert!(sqrt_scene.items.iter().any(|i| matches!(i, MathDrawItem::Path { .. })));
        for formula in [r"\sum_{i=1}^n i", r"\frac{1}{2}"] {
            let inline = layout_math(formula.into(), false).expect("inline");
            let disp = layout_math(formula.into(), true).expect("display");
            assert!(disp.height + disp.depth > inline.height + inline.depth);
        }

        // Explicit color sets `uses_foreground = false`.
        let red = layout_math(r"\color{red}{x}".into(), false).expect("colored");
        assert!(red.items.iter().any(|i| matches!(i, MathDrawItem::Path { color, .. } if !color.uses_foreground && color.r > 0.5)));

        // Non-KaTeX glyphs inside `\text{中文}` fall back to `MathDrawItem::Text`.
        let cjk = layout_math(r"x + \text{中文}".into(), false).expect("cjk");
        let texts: String = cjk
            .items
            .iter()
            .filter_map(|i| match i {
                MathDrawItem::Text { text, .. } => Some(text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(texts, "中文");
    }
}
