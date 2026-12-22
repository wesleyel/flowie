use crate::edit::keys::custom::ShortcutPrefs;
pub(crate) use crate::outline::NavItem;
use crate::outline::{Navigation, RowView};
use crate::{
    overlays::{Overlay, Panel},
    sidebar::SidebarState,
    storage::{self, Storage},
};
use flowie_core::{NodeId, markup::plain_text};
use flowie_doc::api::{BulletView, Outline, TrashView};
use rune::{TextEdit, Tx};
use serde::{Deserialize, Serialize};
use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Prefs {
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    pub(crate) agent: crate::agent::Config,
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) saved_sync: Option<crate::sync::Grant>,
    pub navigation: Option<crate::sidebar::SidebarPrefs>,
    pub dark: bool,
    pub follow_system: bool,
    #[serde(skip)]
    pub system_dark: Cell<bool>,
    pub landscape: bool,
    pub zh: bool,
    pub hide_completed: bool,
    pub compact: bool,
    pub(crate) content_width: crate::layout::ContentWidth,
    pub(crate) typewriter_mode: bool,
    #[serde(deserialize_with = "crate::edit::paragraph::preference")]
    pub(crate) paragraph_enter: flowie_doc::keys::ParagraphEnter,
    pub sidebar: bool,
    pub font_size: f32,
    pub accent: usize,
    pub recent: Vec<String>,
    pub recent_searches: Vec<String>,
    #[serde(skip_serializing_if = "ShortcutPrefs::is_empty")]
    pub(crate) shortcuts: ShortcutPrefs,
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    pub(crate) quick_capture_global: bool,
    pub last: Option<String>,
}
impl Default for Prefs {
    fn default() -> Self {
        Self {
            #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
            agent: Default::default(),
            #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
            saved_sync: None,
            navigation: None,
            dark: false,
            follow_system: false,
            system_dark: Cell::default(),
            landscape: false,
            zh: storage::chinese(),
            hide_completed: false,
            compact: false,
            content_width: Default::default(),
            typewriter_mode: false,
            paragraph_enter: Default::default(),
            sidebar: true,
            font_size: 15.,
            accent: 1,
            recent: Vec::new(),
            recent_searches: Vec::new(),
            shortcuts: ShortcutPrefs::default(),
            #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
            quick_capture_global: false,
            last: None,
        }
    }
}
impl Prefs {
    pub(crate) fn scheme(&self) -> rune::ColorScheme {
        if self.follow_system {
            rune::ColorScheme::System
        } else if self.dark {
            rune::ColorScheme::Dark
        } else {
            rune::ColorScheme::Light
        }
    }

    pub(crate) fn is_dark(&self) -> bool {
        if self.follow_system { self.system_dark.get() } else { self.dark }
    }
}

impl State {
    pub(crate) fn set_theme(&mut self, dark: Option<bool>) {
        self.prefs.follow_system = dark.is_none();
        if let Some(value) = dark {
            self.prefs.dark = value;
        }
        if let Some(app) = &self.app_handle {
            app.set_color_scheme(self.prefs.scheme());
        }
        self.save_preferences();
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Location {
    root: Option<String>,
    trash: bool,
    pub(crate) filter: String,
    pub(crate) scroll: f32,
    pub(crate) anchor: Option<rune::ScrollAnchor>,
}

pub struct State {
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    pub(crate) agent: crate::agent::Runtime,
    pub(crate) app_handle: Option<rune::AppHandle<State>>,
    pub(crate) formulas: crate::formula::Cache,
    pub(crate) transfers: crate::exchange::Transfers,
    pub(crate) math: Option<crate::formula::Draft>,
    #[cfg(any(target_arch = "wasm32", target_os = "android", target_os = "ios", test))]
    pub(crate) recovery: crate::formula::recovery::Recovery,
    pub(crate) queries: crate::query::Queries,
    pub(crate) images: crate::picture::Cache,
    pub(crate) doc: Outline,
    pub(crate) store: Storage,
    pub(crate) capture: crate::capture::Capture,
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    pub(crate) capture_global: crate::capture::global::Global,
    pub(crate) sync: crate::sync::Sync,
    pub(crate) prefs: Prefs,
    pub(crate) root: Option<String>,
    pub(crate) link_preview: Option<crate::links::Preview>,
    pub(crate) page: Option<BulletView>,
    pub(crate) rows: Vec<RowView>,
    pub(crate) branches: Vec<crate::outline::BranchInfo>,
    pub(crate) tree: Vec<NavItem>,
    pub(crate) recent: Vec<String>,
    pub(crate) sidebar: SidebarState,
    pub(crate) overlay: Overlay,
    pub(crate) trash: bool,
    pub(crate) trashed: Vec<TrashView>,
    pub(crate) filter: String,
    pub(crate) search_expanded: Arc<HashSet<NodeId>>,
    pub(crate) search_sticky: Arc<HashSet<NodeId>>,
    pub(crate) find: Option<crate::find::Find>,
    pub(crate) editing: Option<String>,
    pub(crate) field_key: Option<String>,
    pub(crate) input_caret: Option<flowie_core::Caret>,
    pub(crate) follow: crate::typewriter::Follow,
    pub(crate) reading_mode: bool,
    pub(crate) reading_match: Option<String>,
    pub(crate) pending_rename: Option<flowie_doc::api::PendingRename>,
    pub(crate) pressed_markup: Option<String>,
    pub(crate) fields: HashMap<String, TextEdit>,
    pub(crate) note_mode: bool,
    pub(crate) hover: Option<String>,
    pub(crate) lifting: Option<String>,
    pub(crate) guide: Option<crate::reorder::Guide>,
    pub(crate) drawer: bool,
    pub(crate) narrow: Cell<bool>,
    pub(crate) back: Vec<Location>,
    pub(crate) forward: Vec<Location>,
    pub(crate) selected: HashSet<String>,
    pub(crate) copied: crate::edit::Clipboard,
    pub(crate) selection_anchor: Option<String>,
    pub(crate) selection_head: Option<String>,
    pub(crate) touch_more: bool,
    pub(crate) error: Option<String>,
    pub(crate) blocked: bool,
    pub(crate) toast: Option<crate::chrome::Toast>,
    pub(crate) revision: u64,
    pub(crate) layout_revision: u64,
    pub(crate) heights: crate::outline::Heights,
    pub(crate) page_scroll: f32,
    pub(crate) row_by_id: crate::outline::RowIndex,
    pub(crate) nav_by_id: crate::outline::Positions,
    nav_revision: Option<(u64, u64, u64)>,
    // None for flat pages, Some(true) if every branch is folded.
    pub(crate) folded: Option<bool>,
    long_page: bool,
    pub(crate) slash: Option<usize>,
}

impl State {
    pub(crate) fn load() -> Self {
        if storage::preview() {
            return Self::demo();
        }
        match Storage::open() {
            Ok((store, doc)) => Self::new(store, doc, true),
            Err(reason) => {
                let mut s = Self::new(Storage::default(), Outline::in_memory(), false);
                s.blocked = true;
                s.error = Some(reason);
                s
            }
        }
    }

    pub(crate) fn demo() -> Self {
        Self::new(Storage::default(), Outline::in_memory(), true)
    }

    /// Exercise the actual importer and sidebar using a portable notebook.
    /// No frame or script fixture may change an on-disk workspace.
    #[cfg(not(any(target_arch = "wasm32", target_os = "ios", target_os = "android")))]
    pub(crate) fn show_example(&mut self, dark: bool) {
        if !storage::preview() {
            return;
        }
        let mut doc = Outline::in_memory();
        if doc.import_text(include_str!("../examples/river.md"), None).is_err() {
            return;
        }
        let Some(id) = doc.ws.tree.children(flowie_core::ROOT).get(1).map(ToString::to_string) else { return };
        let _ = doc.set_starred(&id, true);
        let mut sample = Self::new(Storage::default(), doc, false);
        sample.prefs.zh = true;
        sample.prefs.dark = dark;
        sample.root = Some(id.clone());
        sample.sidebar.expand(&id);
        sample.refresh(true);
        sample.app_handle = self.app_handle.take();
        *self = sample;
    }

    pub(crate) fn new(store: Storage, mut doc: Outline, seed: bool) -> Self {
        let mut prefs = store.prefs();
        prefs.hide_completed = doc.hide_completed();
        let fresh = seed && doc.should_seed_tutorial();
        let root = if fresh {
            let welcome = if prefs.zh { include_str!("../tutorial/zh-CN.md") } else { include_str!("../tutorial/en.md") };
            let text = if cfg!(any(target_os = "macos", target_os = "ios")) { welcome.replace("Ctrl +", "⌘ +") } else { welcome.into() };
            Some(doc.insert_tutorial(&text, None, true))
        } else {
            prefs.last.clone().filter(|id| doc.bullet(id).is_ok())
        };
        let recent = prefs.recent.iter().filter(|id| doc.bullet(id).is_ok()).cloned().collect();
        let mut state = Self {
            capture: Default::default(),
            #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
            capture_global: Default::default(),
            sync: Default::default(),
            app_handle: None,
            #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
            agent: Default::default(),
            formulas: Default::default(),
            transfers: Default::default(),
            math: None,
            #[cfg(any(target_arch = "wasm32", target_os = "android", target_os = "ios", test))]
            recovery: Default::default(),
            queries: Default::default(),
            images: Default::default(),
            doc,
            store,
            prefs,
            root,
            link_preview: None,
            page: None,
            rows: Vec::new(),
            branches: Vec::new(),
            tree: Vec::new(),
            recent,
            sidebar: SidebarState::default(),
            overlay: Overlay::default(),
            trash: false,
            trashed: Vec::new(),
            filter: String::new(),
            search_expanded: Arc::default(),
            search_sticky: Arc::default(),
            find: None,
            editing: None,
            field_key: None,
            input_caret: None,
            follow: Default::default(),
            reading_mode: false,
            reading_match: None,
            pending_rename: None,
            pressed_markup: None,
            fields: HashMap::new(),
            note_mode: false,
            hover: None,
            lifting: None,
            guide: None,
            drawer: false,
            narrow: Cell::new(false),
            back: Vec::new(),
            forward: Vec::new(),
            layout_revision: 0,
            heights: Default::default(),
            page_scroll: 0.,
            row_by_id: Default::default(),
            nav_by_id: Default::default(),
            nav_revision: None,
            folded: None,
            long_page: false,
            selected: HashSet::new(),
            copied: Default::default(),
            selection_anchor: None,
            selection_head: None,
            touch_more: false,
            error: None,
            blocked: false,
            toast: None,
            revision: 0,
            slash: None,
        };
        state.refresh(true);
        if !fresh && let Some(prefs) = &state.prefs.navigation {
            state.sidebar.restore(prefs, &state.tree);
        }
        if fresh && let Some(id) = &state.root {
            state.sidebar.expand(id);
        }
        if fresh {
            state.persist();
            state.save_local();
        }
        #[cfg(any(target_arch = "wasm32", target_os = "android", target_os = "ios", test))]
        crate::formula::recovery::restore(&mut state);
        state
    }

    pub(crate) fn tr(&self, en: &'static str, zh: &'static str) -> &'static str {
        if self.prefs.zh { zh } else { en }
    }

    pub(crate) fn title(&self) -> String {
        if self.trash {
            return self.tr("Trash", "回收站").into();
        }
        match self.page.as_ref() {
            None => self.tr("Home", "首页").into(),
            Some(v) => v.text.lines().find(|l| !l.trim().is_empty()).unwrap_or(self.tr("Untitled", "未命名")).to_string(),
        }
    }

    pub(crate) fn persist(&mut self) {
        if self.blocked {
            return;
        }
        if let Err(e) = self.store.changed() {
            self.error = Some(e)
        }
        crate::sync::pump(self);
    }

    pub(crate) fn shutdown(&mut self) {
        #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
        crate::capture::global::shutdown(self);
        #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
        crate::agent::stop(self);
        self.transfers = Default::default();
        self.capture = Default::default();
        // Cancel the transport before the final barrier. Late replies must
        // not enqueue more document changes after the writer has flushed.
        crate::sync::shutdown(self);
        self.flush();
    }

    pub(crate) fn flush(&mut self) {
        if self.blocked {
            return;
        }
        let document_saved = self.flush_document();
        if document_saved {
            self.save_local()
        }
        #[cfg(any(target_arch = "wasm32", target_os = "android", target_os = "ios", test))]
        crate::formula::recovery::checkpoint(self, document_saved);
    }

    // An interactive close can still be cancelled here. on_close / on_quit
    // also flush for forced shutdowns but cannot keep a failed writer alive.
    pub(crate) fn close_request(&mut self) -> rune::CloseResponse {
        if self.flush_document()
            && crate::formula::can_close(self)
            && crate::capture::can_close(self)
            && crate::overlays::tag::can_close(self)
            && crate::sync::can_close(self)
        {
            rune::CloseResponse::Close
        } else {
            rune::CloseResponse::Defer
        }
    }

    pub(crate) fn quit_request(&mut self) -> rune::QuitResponse {
        if self.flush_document()
            && crate::formula::can_close(self)
            && crate::capture::can_close(self)
            && crate::overlays::tag::can_close(self)
            && crate::sync::can_close(self)
        {
            rune::QuitResponse::Quit
        } else {
            rune::QuitResponse::Defer
        }
    }

    fn flush_document(&mut self) -> bool {
        if self.blocked {
            return true;
        }
        // Do not pump sync after the final SQLite barrier. Edits and sync
        // callbacks already pump it, and a pull can enqueue new writes.
        let warning = self.tr("Unsaved changes. Retry saving before closing.", "有更改未保存，请重试保存后再关闭。");
        if let Err(e) = self.doc.flush().map_err(|e| e.to_string()).and_then(|()| self.store.changed()) {
            self.error = Some(format!("{warning} {e}"));
            return false;
        }
        if self.error.as_deref().is_some_and(|e| e.starts_with(warning)) {
            self.error = None
        }
        true
    }

    fn save_local(&mut self) {
        if self.blocked {
            return;
        }
        self.prefs.recent.clone_from(&self.recent);
        self.prefs.last.clone_from(&self.root);
        self.prefs.navigation = Some(self.sidebar.snapshot());
        if let Err(e) = self.store.save_prefs(&self.prefs) {
            self.error = Some(e)
        }
    }
    pub(crate) fn save_preferences(&mut self) {
        if self.prefs.hide_completed != self.doc.hide_completed() {
            self.doc.set_hide_completed(self.prefs.hide_completed);
            self.refresh(false);
            self.persist();
        }
        self.save_local();
        #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
        crate::capture::global::changed(self);
    }

    fn nav_tree(&mut self) {
        // Use document order, not the expanded outline. A closed page still has
        // navigable children. Mirrors lead to their own page, never a recursive copy.
        let tree = &self.doc.ws.tree;
        let version = (tree.instance_id(), tree.structure_rev(), tree.content_rev());
        if let Some((instance, structure, content)) = self.nav_revision
            && instance == version.0
            && structure == version.1
        {
            // Folding changes the visible outline but never the document
            // order. A full navigation rebuild would reparse every title.
            if content == version.2 {
                return;
            }
            if let Some(changed) = tree.recent_records_since(content) {
                for id in changed.filter(|&id| tree.contains(id)) {
                    let source = tree.source(id);
                    let label = plain_text(tree.node(source).text.lines().next().unwrap_or(""));
                    for key in std::iter::once(source).chain(tree.mirrors_of(source)) {
                        if let Some(&index) = self.nav_by_id.0.get(&key) {
                            self.tree[index].rename(&label);
                        }
                    }
                }
                self.nav_revision = Some(version);
                return;
            }
        }
        let previous = self.nav_revision.replace(version);
        self.sidebar.invalidate();
        self.row_by_id.clear();
        NavItem::sync_order(&mut self.tree, &mut self.nav_by_id, tree, previous);
        if let Some(id) = self.root.as_deref() {
            self.sidebar.reveal(&self.tree, self.nav_by_id.get(id).copied());
        }
        self.recent.retain(|id| self.doc.bullet(id).is_ok());
    }

    pub(crate) fn virtualized(&self) -> bool {
        self.long_page
    }

    pub(crate) fn refresh(&mut self, structure: bool) {
        let keep = if self.filter.is_empty() { None } else { self.editing.clone() };
        self.refresh_for_edit(structure, keep.as_deref());
    }

    pub(crate) fn refresh_for_edit(&mut self, structure: bool, keep: Option<&str>) {
        self.page = self.root.as_deref().and_then(|id| self.doc.bullet(id).ok());
        if self.page.is_none() && self.root.is_some() {
            self.root = None;
            self.clear_search_context();
        }
        self.retain_search_context();
        let revision = if structure && !self.trash && self.root.is_none() && self.filter.is_empty() {
            self.row_by_id.revision(&self.doc, &self.tree, &self.rows)
        } else {
            None
        };
        if structure {
            self.nav_tree();
        }
        let mut previous = std::mem::take(&mut self.rows);
        let mut spliced = false;
        if self.trash {
            self.row_by_id.clear();
            self.trashed = self.doc.trashed();
        } else {
            self.trashed.clear();
            let query = (!self.filter.trim().is_empty()).then_some(self.filter.as_str());
            let tree = &self.doc.ws.tree;
            let current = self.nav_revision.is_some_and(|(id, structure, _)| id == tree.instance_id() && structure == tree.structure_rev());
            let nav = Navigation { items: &self.tree, by_id: &self.nav_by_id, current };
            let rows = if let Some((root, collapsed)) = self.preview_folds() {
                Ok(self.row_by_id.project_link(&mut self.doc, root, collapsed, nav))
            } else if let Some(()) =
                revision.and_then(|change| self.row_by_id.patch(&self.doc, &nav, &mut previous, change, &mut self.heights))
            {
                // Only physical rows can take this path. Selection does not
                // need the old aliases unless a mirror was present.
                spliced = true;
                Ok(std::mem::take(&mut previous))
            } else {
                let context = crate::find::SearchView { active: keep, expanded: &self.search_expanded, sticky: &self.search_sticky };
                self.row_by_id.project(&mut self.doc, self.root.as_deref(), query, context, nav)
            };
            match rows {
                Ok(rows) => self.rows = rows,
                Err(e) => self.error = Some(e.to_string()),
            }
        }
        let branches = crate::outline::branches(&self.rows);
        if !spliced {
            self.heights.project(&previous, &self.branches, &self.rows, &branches);
        }
        self.branches = branches;
        self.retain_selection(&previous);
        drop(previous);
        self.queries.retain(&self.doc.ws.tree);
        self.long_page = self.rows.len() > 96 || self.rows.iter().filter(|r| r.image.is_some()).take(9).count() > 8;
        self.folded = self.rows.iter().any(|r| r.has_children).then(|| !self.rows.iter().any(|r| r.depth > 0));
        self.layout_revision = self.layout_revision.wrapping_add(1);
        self.revision = self.revision.wrapping_add(1);
        // A preference or remote update can reflow the page while the IME owns
        // the active field. Reuse it only while that exact text is still shown.
        if let Some(id) = self.editing.as_deref() {
            match self.raw(id, self.note_mode) {
                None => self.settle(),
                Some(raw) => {
                    if let Some(k) = self.field_key.as_ref()
                        && self.fields.get(k).is_none_or(|edit| edit.text != raw)
                    {
                        let e = TextEdit::new(raw);
                        self.fields.insert(k.clone(), e);
                        let (id, note) = (id.to_owned(), self.note_mode);
                        crate::formula::mark_field(self, &id, note);
                        self.slash = None;
                    }
                }
            }
        } else {
            self.fields.clear();
        }
        self.hover = None;
    }

    pub(crate) fn title_raw(&self) -> &str {
        self.page_text(false)
    }
    pub(crate) fn page_text(&self, note: bool) -> &str {
        self.root
            .as_ref()
            .and_then(|s| s.parse::<NodeId>().ok())
            .map(|id| {
                let node = self.doc.ws.tree.node(self.doc.ws.tree.source(id));
                if note { node.note.as_str() } else { node.text.as_str() }
            })
            .unwrap_or("")
    }

    pub(crate) fn here(&self) -> Location {
        Location {
            root: self.root.clone(),
            trash: self.trash,
            filter: self.filter.clone(),
            scroll: self.page_scroll,
            anchor: self.heights.anchor(self),
        }
    }
    fn navigate(&mut self, dest: Location, tx: &mut Tx, from: Option<Location>) {
        self.navigate_with_preview(dest, tx, from, None);
    }
    fn navigate_with_preview(&mut self, dest: Location, tx: &mut Tx, from: Option<Location>, preview: Option<crate::links::Preview>) {
        if !dest.trash && dest.root.as_ref().is_some_and(|id| self.doc.bullet(id).is_err()) {
            self.hint(self.tr("This page is no longer available", "此页面已不可用"));
            return;
        }
        self.settle();
        self.find = None;
        self.drawer = false;
        self.overlay.close();
        self.clear_selection();
        self.toast = None;
        tx.blur();
        if let Some(from) = from
            && (from.root != dest.root || from.trash != dest.trash || from.filter != dest.filter)
        {
            self.back.push(from);
            if self.back.len() > 100 {
                self.back.remove(0);
            }
            self.forward.clear();
        }
        self.root = dest.root;
        self.reading_match = None;
        self.link_preview = preview;
        self.trash = dest.trash;
        self.filter = dest.filter;
        self.clear_search_context();
        if let Some(id) = self.root.as_deref() {
            self.recent.retain(|x| x != id);
            self.recent.insert(0, id.to_owned());
            self.recent.truncate(12);
            self.sidebar.reveal(&self.tree, self.nav_by_id.get(id).copied());
        }
        self.refresh(false);
        self.save_local();
        self.restore_scroll(dest.scroll, dest.anchor, tx);
    }
    pub(crate) fn go(&mut self, root: Option<String>, tx: &mut Tx) {
        self.go_with_preview(root, None, tx);
    }
    pub(crate) fn go_with_preview(&mut self, root: Option<String>, preview: Option<crate::links::Preview>, tx: &mut Tx) {
        let dest = Location { root, trash: false, filter: String::new(), scroll: 0., anchor: None };
        self.navigate_with_preview(dest, tx, Some(self.here()), preview);
    }
    /// An undo/redo follows its edit without adding another Back entry.
    pub(crate) fn history_page(&mut self, root: Option<String>, tx: &mut Tx) {
        self.navigate(Location { root, trash: false, filter: String::new(), scroll: 0., anchor: None }, tx, None);
    }
    pub(crate) fn move_history(&mut self, back: bool, tx: &mut Tx) {
        while let Some(loc) = if back { self.back.pop() } else { self.forward.pop() } {
            if loc.root.as_deref().is_some_and(|id| self.doc.bullet(id).is_err()) {
                continue;
            }
            if back {
                self.forward.push(self.here())
            } else {
                self.back.push(self.here())
            }
            self.navigate(loc, tx, None);
            break;
        }
    }
    pub(crate) fn today(&mut self, tx: &mut Tx) {
        let day = chrono::Local::now().format("%Y-%m-%d").to_string();
        self.open_journal(&day, tx);
    }
    pub(crate) fn open_journal(&mut self, day: &str, tx: &mut Tx) {
        if self.reading_mode {
            match self.doc.journal_day(day) {
                Ok(Some(id)) => self.go(Some(id), tx),
                Ok(None) => self.hint(self.tr("Exit reading mode to create a journal.", "退出阅读模式后即可新建日记。")),
                Err(e) => self.error = Some(e.to_string()),
            }
            return;
        }
        match self.doc.open_day(day).and_then(|_| self.doc.journal_day(day)) {
            Ok(Some(id)) => {
                self.refresh(true);
                self.persist();
                self.go(Some(id), tx);
            }
            Ok(None) => {}
            Err(e) => self.error = Some(e.to_string()),
        }
    }
    pub(crate) fn show_trash(&mut self, tx: &mut Tx) {
        self.navigate(Location { root: None, trash: true, filter: String::new(), scroll: 0., anchor: None }, tx, Some(self.here()))
    }
    pub(crate) fn apply_filter(&mut self, query: String, tx: &mut Tx) {
        self.filter_from(query, self.here(), tx);
    }
    pub(crate) fn filter_from(&mut self, query: String, from: Location, tx: &mut Tx) {
        tx.instant();
        self.remember_search(&query);
        self.navigate(Location { root: self.root.clone(), trash: false, filter: query, scroll: 0., anchor: None }, tx, Some(from))
    }
    // A saved search always covers Home, even when opened inside a page.
    // Keep a single history entry so Back restores that page and its scroll.
    pub(crate) fn search_outline(&mut self, query: String, tx: &mut Tx) {
        if query.trim().is_empty() {
            return;
        }
        tx.instant();
        self.remember_search(&query);
        self.navigate(Location { root: None, trash: false, filter: query, scroll: 0., anchor: None }, tx, Some(self.here()))
    }
    pub(crate) fn toggle_sidebar(&mut self) {
        if self.narrow.get() {
            self.drawer = !self.drawer
        } else {
            self.prefs.sidebar = !self.prefs.sidebar;
            self.save_local()
        }
    }
    pub(crate) fn open(&mut self, panel: Panel, tx: &mut Tx) {
        self.find = None;
        self.drawer = false;
        self.slash = None;
        self.toast = None;
        self.overlay.open(panel, tx);
    }
    pub(crate) fn close_panel(&mut self, tx: &mut Tx) {
        let trigger = self.overlay.trigger.take();
        self.overlay.close();
        if self.field_key.is_none()
            && self.math.is_none()
            && self.selected.is_empty()
            && let Some(key) = trigger
        {
            tx.focus(key, true);
        } else {
            self.restore_focus(tx);
        }
    }
    pub(crate) fn restore_focus(&self, tx: &mut Tx) {
        if self.math.is_some() {
            tx.focus("math-source", false);
            return;
        }
        if let Some(key) = &self.field_key
            && let Some(id) = &self.editing
            && self.virtualized()
            && self.row_by_id.contains_key(id)
        {
            tx.scroll_into_view_in("page-scroll", self.row_key(id));
            tx.focus_when_shown_in("lines", key.clone(), false);
        } else if let Some(key) = &self.field_key {
            tx.focus(key.clone(), false);
        } else {
            tx.blur();
        }
    }
    pub(crate) fn toggle_star(&mut self, id: &str) {
        match self.doc.bullet(id).and_then(|v| self.doc.set_starred(id, !v.starred)) {
            Ok(()) => {
                self.page = self.root.as_deref().and_then(|root| self.doc.bullet(root).ok());
                self.persist();
            }
            Err(e) => self.error = Some(e.to_string()),
        }
    }
}
