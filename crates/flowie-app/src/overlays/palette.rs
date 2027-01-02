//! Standalone modal palette for quick jump, move-to, mirror-to, link-to, and import destination.

mod index;
mod sheet;

use std::collections::HashMap;

use crate::outline::search_work;
use flowie_core::{markup, NodeId, ROOT};
use flowie_doc::find::QuickFind;
use gpui::{prelude::*, App, Context, Entity, EventEmitter, FocusHandle, ScrollHandle, Window};

use crate::actions::icons;
use crate::command_schema::BindingTarget;
use crate::commands::catalog::{filter_command_items, CommandPaletteItem};
use crate::services::session::{DocumentSession, SessionEvent};
use flowie_ui::components::{TextField, TextFieldEvent, VisualIcon};
use flowie_ui::i18n::t;
use flowie_ui::ui::anim::EnterAnim;
use index::PaletteIndex;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaletteMode {
    Jump,
    NewPage,
    Commands,
    MoveTo(Vec<NodeId>),
    MirrorTo(Vec<NodeId>),
    LinkTo { node: NodeId, at: usize },
    Mirror { after: NodeId },
    ImportTo,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaletteChoice {
    Node(NodeId),
    NewPage(String),
    Search(String),
    Command(BindingTarget),
}

#[derive(Debug, Clone)]
pub struct PaletteEntry {
    pub label: String,
    pub detail: String,
    pub(crate) ancestors: Vec<String>,
    pub icon: VisualIcon,
    pub choice: PaletteChoice,
    pub shortcut: Option<String>,
    pub checked: bool,
    pub disabled: bool,
}

impl PaletteEntry {
    fn item(label: impl Into<String>, detail: impl Into<String>, icon: impl Into<VisualIcon>, choice: PaletteChoice) -> Self {
        Self {
            label: label.into(),
            detail: detail.into(),
            ancestors: Vec::new(),
            icon: icon.into(),
            choice,
            shortcut: None,
            checked: false,
            disabled: false,
        }
    }

    fn node_item(label: impl Into<String>, ancestors: Vec<String>, icon: impl Into<VisualIcon>, id: NodeId) -> Self {
        let detail = ancestors.join(" › ");
        Self {
            label: label.into(),
            detail,
            ancestors,
            icon: icon.into(),
            choice: PaletteChoice::Node(id),
            shortcut: None,
            checked: false,
            disabled: false,
        }
    }
}

#[derive(Clone, Debug)]
pub enum PaletteEvent {
    Selected { mode: PaletteMode, choice: PaletteChoice },
    Closed,
}

// Independent reference for the existing short-list and empty-state assertions.
#[cfg(test)]
const ROW_HEIGHT: f32 = 46.;

// A blank jump lists saved searches after the starred pages. With a query
// they precede the hits, but never include the separate “Search for…” action.
struct JumpSearches {
    revision: u64,
    rows: std::ops::Range<usize>,
}

fn saved_search_rows<'a>(saved: &'a [String], query: &str) -> impl Iterator<Item = PaletteEntry> + 'a {
    let all = query.trim().is_empty();
    let lower = query.to_lowercase();
    saved
        .iter()
        .filter(move |s| all || s.to_lowercase().contains(&lower))
        .map(|s| PaletteEntry::item(s.clone(), t!("palette.saved_search"), icons::SAVED_SEARCH, PaletteChoice::Search(s.clone())))
}

pub struct PaletteModal {
    session: Entity<DocumentSession>,
    pub mode: PaletteMode,
    pub commands: Vec<CommandPaletteItem>,
    pub query_field: Entity<TextField>,
    pub selected: usize,
    pub entries: Vec<PaletteEntry>,
    pub(super) highlight_terms: Vec<String>,
    command_terms: Vec<String>,
    pub scroll: ScrollHandle,
    index: PaletteIndex,
    // Last rendered capacity, not the one-line placeholder shown while searching.
    page_rows: usize,
    jump_searches: Option<JumpSearches>,
    restore_page: Option<NodeId>,
    search_task: Option<gpui::Task<()>>,
    confirm_when_ready: bool,
    pub(crate) entrance: EnterAnim,
    focus: FocusHandle,
    _subscriptions: Vec<gpui::Subscription>,
}

impl EventEmitter<PaletteEvent> for PaletteModal {}

fn ancestor_segments(session: &DocumentSession, id: NodeId) -> Vec<String> {
    let parts: Vec<String> = session
        .ws
        .tree
        .ancestors(id)
        .into_iter()
        .filter_map(|a| {
            let plain = markup::plain_text(&session.ws.tree.node(session.ws.tree.source(a)).text);
            let first = plain.lines().map(str::trim).find(|line| !line.is_empty())?;
            Some(first.to_owned())
        })
        .collect();
    if parts.is_empty() {
        vec![t!("common.home").to_string()]
    } else {
        parts
    }
}

fn search_highlight_terms(query: &str) -> Vec<String> {
    let mut terms: Vec<String> = Vec::new();
    for raw in query.split_whitespace() {
        let folded = raw.to_lowercase();
        if !folded.is_empty() && !terms.contains(&folded) {
            terms.push(folded);
            if terms.len() == 16 {
                break;
            }
        }
    }
    terms
}

// Keep the translated title and its group. Explain an otherwise invisible
// English-name hit, never the command id or a macro/script fallback.
fn command_detail(item: &CommandPaletteItem, terms: &[String]) -> String {
    let group = &item.group_label;
    let name = &item.english_label;
    if terms.is_empty() || name == &item.label || !matches!(&item.target, BindingTarget::Command { id, .. } if name != id.as_str()) {
        return group.clone();
    }
    let english = name.to_lowercase();
    let label = item.label.to_lowercase();
    let category = group.to_lowercase();
    if terms.iter().any(|term| english.contains(term) && !label.contains(term) && !category.contains(term)) {
        return if group.is_empty() { name.clone() } else { format!("{name} · {group}") };
    }
    group.clone()
}

impl PaletteModal {
    pub fn new(mode: PaletteMode, session: Entity<DocumentSession>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        let entity = cx.weak_entity();
        let creating = mode == PaletteMode::NewPage;
        let commands_only = matches!(mode, PaletteMode::Commands);
        let query_field = cx.new(|cx| {
            let entity_for_key = entity.clone();
            TextField::palette_query(cx)
                .with_placeholder_fn(move || {
                    if creating {
                        t!("palette.page_name").into()
                    } else if commands_only {
                        t!("palette.placeholder_commands").into()
                    } else {
                        t!("palette.placeholder").into()
                    }
                })
                .with_single_line_viewport(true)
                .with_clear_button(true)
                .on_key_intercept(move |ev, _window, cx| {
                    let ks = &ev.keystroke;
                    if !ks.modifiers.platform && !ks.modifiers.control && !ks.modifiers.alt {
                        match ks.key.as_str() {
                            "up" => {
                                let _ = entity_for_key.update(cx, |this, cx| this.move_selection(-1, cx));
                                return true;
                            }
                            "down" => {
                                let _ = entity_for_key.update(cx, |this, cx| this.move_selection(1, cx));
                                return true;
                            }
                            "pageup" => {
                                let _ = entity_for_key.update(cx, |this, cx| this.page_selection(-1, cx));
                                return true;
                            }
                            "pagedown" => {
                                let _ = entity_for_key.update(cx, |this, cx| this.page_selection(1, cx));
                                return true;
                            }
                            _ => {}
                        }
                    }
                    false
                })
        });

        let sub = cx.subscribe(&query_field, |this, _, event: &TextFieldEvent, cx| match event {
            TextFieldEvent::Changed(_) => {
                this.selected = 0;
                this.refresh(cx);
                cx.notify();
            }
            TextFieldEvent::Submitted(_) => {
                this.confirm(cx);
            }
            TextFieldEvent::Escape => {
                cx.emit(PaletteEvent::Closed);
            }
            TextFieldEvent::Blurred => {}
        });

        // A replacement workspace can start at the same revision as the discarded tree.
        let reset_sub = cx.subscribe(&session, |this, _, event: &SessionEvent, cx| match event {
            SessionEvent::WorkspaceReset => {
                this.search_task = None;
                this.jump_searches = None;
                cx.emit(PaletteEvent::Closed);
            }
            SessionEvent::SavedSearchesChanged if this.mode == PaletteMode::Jump => {
                this.refresh_saved_searches(cx);
                cx.notify();
            }
            _ => {}
        });
        let bounds_sub = cx.observe_window_bounds(window, |this, _, cx| {
            this.index.follow(this.selected.min(this.entries.len().saturating_sub(1)));
            cx.notify();
        });
        query_field.update(cx, |f, cx| f.focus(window, cx));

        let index = PaletteIndex::new();
        let scroll = index.handle.0.borrow().base_handle.clone();
        let mut modal = Self {
            session,
            mode,
            commands: Vec::new(),
            query_field,
            selected: 0,
            entries: Vec::new(),
            highlight_terms: Vec::new(),
            command_terms: Vec::new(),
            scroll,
            index,
            page_rows: 1,
            jump_searches: None,
            restore_page: None,
            search_task: None,
            confirm_when_ready: false,
            entrance: EnterAnim::settled(),
            focus,
            _subscriptions: vec![sub, reset_sub, bounds_sub],
        };
        modal.refresh(cx);
        modal.entrance = EnterAnim::start(cx);
        modal
    }

    /// Attach a snapshotted command catalog for `PaletteMode::Commands` and `>`-prefixed `Jump`.
    pub fn with_commands(mut self, commands: Vec<CommandPaletteItem>, cx: &mut Context<Self>) -> Self {
        self.commands = commands;
        // Attaching commands does not change the already built jump index.
        if self.command_query(self.query_field.read(cx).text()).is_some() {
            self.refresh(cx);
        }
        self
    }

    fn command_query<'a>(&self, q: &'a str) -> Option<&'a str> {
        match self.mode {
            PaletteMode::Commands => Some(q),
            PaletteMode::Jump => q.trim_start().strip_prefix('>'),
            _ => None,
        }
    }

    fn toggle_jump_mode(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mode != PaletteMode::Jump || self.commands.is_empty() {
            return;
        }
        let query = self.query(cx);
        let next = match self.command_query(&query) {
            Some(term) => term.to_owned(),
            None => format!(">{query}"),
        };
        self.set_query(next, cx);
        self.focus(window, cx);
    }

    pub fn query(&self, cx: &App) -> String {
        self.query_field.read(cx).text().to_string()
    }

    pub fn set_query(&mut self, query: String, cx: &mut Context<Self>) {
        self.query_field.update(cx, |f, cx| f.set_text(query, false, cx));
        self.selected = 0;
        self.refresh(cx);
        cx.notify();
    }

    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.query_field.update(cx, |f, cx| f.focus(window, cx));
    }

    /// Star or unstar a search query from the Jump/Search palette without closing it.
    pub(super) fn toggle_save_query(&mut self, raw_query: &str, window: &mut Window, cx: &mut Context<Self>) {
        let q = raw_query.trim().to_string();
        if q.is_empty() || self.mode != PaletteMode::Jump || self.command_query(&q).is_some() {
            return;
        }
        self.session.update(cx, |s, cx| s.toggle_saved_search(&q, "", cx));
        self.focus(window, cx);
        cx.notify();
    }

    pub fn move_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.search_task.is_some() {
            self.restore_page = None;
            self.selected = self.selected.saturating_add_signed(delta);
        } else if !self.entries.is_empty() {
            let last = self.entries.len() - 1;
            self.selected = self.selected.saturating_add_signed(delta).min(last);
            self.index.follow(self.selected);
        }
        cx.notify();
    }

    pub fn page_selection(&mut self, dir: isize, cx: &mut Context<Self>) {
        self.move_selection(dir.saturating_mul(self.page_rows as isize), cx);
    }

    pub fn confirm(&mut self, cx: &mut Context<Self>) {
        if self.search_task.is_some() {
            self.confirm_when_ready = true;
            return;
        }
        // A status line is not a choice. Closing here would send the next
        // keystrokes meant to correct the query into the underlying outline.
        let Some(entry) = self.entries.get(self.selected).cloned() else { return };
        if entry.disabled {
            return;
        }
        cx.emit(PaletteEvent::Selected { mode: self.mode.clone(), choice: entry.choice });
    }

    fn new_page_entry(&self, q: &str, exists: bool) -> Option<PaletteEntry> {
        let name = q.trim();
        if name.is_empty() {
            return None;
        }
        (!exists).then(|| {
            PaletteEntry::item(
                t!("palette.new_page", name = name),
                t!("palette.on_home"),
                icons::NEW_PAGE,
                PaletteChoice::NewPage(name.to_string()),
            )
        })
    }

    fn refresh_saved_searches(&mut self, cx: &mut Context<Self>) {
        // An in-flight scan reads the latest preferences when it lands. Do not
        // cancel it (or its queued Enter), or disturb a command search.
        let Some(group) = &mut self.jump_searches else { return };
        let session = self.session.read(cx);
        if session.ws.tree.revision() != group.revision {
            // Sync may also have changed the outline. Recheck the page by id
            // against fresh hits rather than keeping a stale row or offset.
            if let PaletteChoice::Node(id) = self.entries[self.selected].choice {
                self.restore_page = Some(id);
            }
            self.refresh_results(cx);
            return;
        }
        let next: Vec<_> = saved_search_rows(&session.saved_searches, self.query_field.read(cx).text()).collect();
        let rows = &mut group.rows;
        if self.entries[rows.clone()].iter().map(|e| &e.choice).eq(next.iter().map(|e| &e.choice)) {
            return;
        }

        // Outside this group every row keeps its identity, even when the
        // “Search for…” action has the same choice as a newly saved search.
        let saved = rows.contains(&self.selected).then(|| self.entries[self.selected].choice.clone());
        if self.selected >= rows.end {
            self.selected = self.selected - rows.len() + next.len();
        }
        let end = rows.start + next.len();
        self.entries.splice(rows.clone(), next);
        rows.end = end;
        if let Some(choice) = saved {
            // Prefer the saved row, then its equivalent filter action if unsaved.
            let fallback = self.selected.min(self.entries.len().saturating_sub(1));
            self.selected = self.entries.iter().position(|e| e.choice == choice).unwrap_or(fallback);
        }
        self.index.revision = self.index.revision.wrapping_add(1);
        self.index.follow(self.selected);
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.restore_page = None;
        self.confirm_when_ready = false;
        self.refresh_results(cx);
    }

    // A retry of the same query keeps its keyboard intent until results land.
    fn refresh_results(&mut self, cx: &mut Context<Self>) {
        self.jump_searches = None;
        self.index.revision = self.index.revision.wrapping_add(1);
        self.search_task = None;
        let q = self.query(cx);
        if self.mode == PaletteMode::NewPage {
            self.entries = self.new_page_entry(&q, false).into_iter().collect();
            self.selected = 0;
            self.index.follow(0);
            return;
        }
        if let Some(cmd_q) = self.command_query(&q) {
            self.highlight_terms.clear();
            self.command_terms = search_highlight_terms(cmd_q);
            let indices = filter_command_items(&self.commands, cmd_q);
            self.entries = indices
                .into_iter()
                .map(|ix| {
                    let item = &self.commands[ix];
                    PaletteEntry {
                        label: if item.enabled && !self.command_terms.is_empty() {
                            flowie_ui::components::search::command_result_label(&item.label, &self.command_terms)
                        } else {
                            item.label.clone()
                        },
                        detail: command_detail(item, &self.command_terms),
                        ancestors: Vec::new(),
                        icon: item.icon,
                        choice: PaletteChoice::Command(item.target.clone()),
                        shortcut: item.shortcut_keys.clone(),
                        checked: item.checked,
                        disabled: !item.enabled,
                    }
                })
                .collect();
            self.selected = self.selected.min(self.entries.len().saturating_sub(1));
            self.index.follow(self.selected);
            return;
        }
        self.command_terms.clear();
        let tree = &self.session.read(cx).ws.tree;
        let exclude: &[NodeId] = match &self.mode {
            PaletteMode::MoveTo(ids) | PaletteMode::MirrorTo(ids) => ids,
            _ if q.trim().is_empty() => {
                self.build_entries(&q, tree.starred().collect(), false, cx);
                return;
            }
            _ => &[],
        };
        let check_label = !matches!(self.mode, PaletteMode::Mirror { .. } | PaletteMode::ImportTo);
        let mut scan = QuickFind::new(tree, &q, 40, exclude, check_label);
        if tree.len() < search_work::LARGE_OUTLINE {
            scan.advance(tree, usize::MAX);
            let (hits, exists) = scan.finish();
            self.build_entries(&q, hits, exists, cx);
            return;
        }
        self.entries.clear();
        self.highlight_terms.clear();
        self.index.follow(0);
        let revision = tree.revision();
        scan.prepare(tree);
        if scan.is_detached() {
            // The prepared corpus is all it reads, so scan it off the main thread.
            let found = cx.background_executor().spawn(async move {
                scan.advance_detached(usize::MAX);
                scan.finish()
            });
            self.search_task = Some(cx.spawn(async move |this, cx| {
                let (hits, exists) = found.await;
                this.update(cx, |this, cx| this.land_search(revision, &q, hits, exists, cx)).ok();
            }));
            return;
        }
        let mut pending = Some(scan);
        self.search_task = Some(search_work::schedule(cx, move |this, cx| {
            let tree = &this.session.read(cx).ws.tree;
            if tree.revision() != revision {
                this.refresh_results(cx);
                return true;
            }
            let scan = pending.as_mut().unwrap();
            if !search_work::run_slice(|n| scan.advance(tree, n)) {
                return false;
            }
            let (hits, exists) = pending.take().unwrap().finish();
            this.land_search(revision, &q, hits, exists, cx);
            true
        }));
    }

    /// Show a finished search's results, or search again if the outline changed meanwhile.
    fn land_search(&mut self, revision: u64, q: &str, hits: Vec<NodeId>, exists: bool, cx: &mut Context<Self>) {
        self.search_task = None;
        if self.session.read(cx).ws.tree.revision() != revision {
            self.refresh_results(cx);
            return;
        }
        self.build_entries(q, hits, exists, cx);
        cx.notify();
    }

    fn build_entries(&mut self, q: &str, hits: Vec<NodeId>, label_exists: bool, cx: &mut Context<Self>) {
        let session = self.session.read(cx);
        let terms = search_highlight_terms(q);
        // QuickFind scans all lines of the bullet. Pass plain text to the UI
        // once per hit, never a tree handle or an editor buffer. A blank query
        // still shows the ordinary page name in the starred list.
        let label = |id| {
            if terms.is_empty() {
                return session.node_label(id);
            }
            let Some(src) = session.ws.tree.record(session.ws.tree.source(id)) else {
                return session.node_label(id);
            };
            let plain = markup::plain_text_cow(&src.text);
            let preview = flowie_ui::components::search::result_label(&plain, &terms);
            if preview.is_empty() {
                session.node_label(id)
            } else {
                preview
            }
        };
        let mut entries = Vec::with_capacity(hits.len() + 2);
        // Siblings share their formatted ancestry. Do not walk a deep branch
        // once for every star; the cache expires with this result set.
        let mut parents: HashMap<NodeId, Vec<String>> = HashMap::new();
        let mut context = |id| parents.entry(session.ws.tree.parent(id)).or_insert_with(|| ancestor_segments(session, id)).clone();
        match &self.mode {
            PaletteMode::Commands | PaletteMode::NewPage => {}
            PaletteMode::Jump => {
                let append_saved = |rows: &mut Vec<PaletteEntry>| {
                    let start = rows.len();
                    rows.extend(saved_search_rows(&session.saved_searches, q));
                    JumpSearches { revision: session.ws.tree.revision(), rows: start..rows.len() }
                };
                if q.trim().is_empty() {
                    entries.push(PaletteEntry::item(t!("common.home"), "", icons::HOME, PaletteChoice::Node(ROOT)));
                    for id in hits {
                        entries.push(PaletteEntry::node_item(label(id), context(id), icons::STAR, id));
                    }
                    self.jump_searches = Some(append_saved(&mut entries));
                } else {
                    self.jump_searches = Some(append_saved(&mut entries));
                    for id in hits {
                        entries.push(PaletteEntry::node_item(
                            label(id),
                            context(id),
                            if session.ws.tree.is_starred(id) { icons::STAR } else { icons::BULLET_PAGE },
                            id,
                        ));
                    }
                    let query = q.trim().to_string();
                    entries.push(PaletteEntry::item(
                        t!("palette.search_for", query = query),
                        t!("palette.filter_outline"),
                        icons::SEARCH_FILTER,
                        PaletteChoice::Search(query),
                    ));
                    entries.extend(self.new_page_entry(q, label_exists));
                }
            }
            PaletteMode::MoveTo(_) => {
                if q.trim().is_empty() {
                    entries.push(PaletteEntry::item(t!("common.home"), t!("palette.top_level"), icons::HOME, PaletteChoice::Node(ROOT)));
                }
                for id in hits {
                    entries.push(PaletteEntry::node_item(label(id), context(id), icons::MOVE_TO, id));
                }
                entries.extend(self.new_page_entry(q, label_exists));
            }
            PaletteMode::MirrorTo(_) => {
                if q.trim().is_empty() {
                    entries.push(PaletteEntry::item(t!("common.home"), t!("palette.top_level"), icons::HOME, PaletteChoice::Node(ROOT)));
                }
                for id in hits {
                    entries.push(PaletteEntry::node_item(label(id), context(id), icons::MIRROR, id));
                }
                entries.extend(self.new_page_entry(q, label_exists));
            }
            PaletteMode::LinkTo { node, .. } => {
                for id in hits.into_iter().filter(|id| id != node) {
                    entries.push(PaletteEntry::node_item(label(id), context(id), icons::INTERNAL_LINK, id));
                }
                entries.extend(self.new_page_entry(q, label_exists));
            }
            PaletteMode::Mirror { after } => {
                for id in hits.into_iter().filter(|id| id != after) {
                    entries.push(PaletteEntry::node_item(label(id), context(id), icons::MIRROR, id));
                }
            }
            PaletteMode::ImportTo => {
                if q.trim().is_empty() {
                    entries.push(PaletteEntry::item(t!("common.home"), t!("palette.top_level"), icons::HOME, PaletteChoice::Node(ROOT)));
                }
                for id in hits {
                    entries.push(PaletteEntry::node_item(label(id), context(id), icons::IMPORT_TO, id));
                }
            }
        }
        self.highlight_terms = terms;
        if let Some(page) = self.restore_page.take() {
            if let Some(position) = entries.iter().position(|e| e.choice == PaletteChoice::Node(page)) {
                self.selected = position;
            } else {
                // A queued Enter must not select a replacement for a vanished page.
                self.confirm_when_ready = false;
            }
        }
        self.selected = self.selected.min(entries.len().saturating_sub(1));
        self.entries = entries;
        self.index.follow(self.selected);
        if std::mem::take(&mut self.confirm_when_ready) {
            self.confirm(cx);
        }
    }
}

#[cfg(test)]
mod tests {
    use flowie_core::{Tree, ROOT};
    use flowie_doc::Workspace;
    use gpui::{px, size, TestAppContext};

    use super::*;

    fn open_palette_with_starred(count: usize, cx: &mut TestAppContext) -> (Entity<PaletteModal>, &mut gpui::VisualTestContext) {
        let mut tree = Tree::new();
        for i in 0..count {
            let n = tree.create_at(ROOT, i, &format!("item {i}"));
            tree.set_star(n, format!("item {i}"));
        }
        let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
        let (modal, vcx) = cx.add_window_view(|window, cx| PaletteModal::new(PaletteMode::Jump, session, window, cx));
        vcx.simulate_resize(size(px(900.), px(800.)));
        vcx.run_until_parked();
        (modal, vcx)
    }

    #[gpui::test]
    fn explicit_new_page_offers_only_the_typed_title(cx: &mut TestAppContext) {
        let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
        let (modal, cx) = cx.add_window_view(|window, cx| PaletteModal::new(PaletteMode::NewPage, session, window, cx));
        for (query, expected) in [("   ", None), (" 采购 ", Some("采购")), (">book", Some(">book")), ("", None)] {
            modal.update(cx, |m, cx| m.set_query(query.into(), cx));
            cx.run_until_parked();
            modal.read_with(cx, |m, _| {
                assert_eq!(m.entries.len(), usize::from(expected.is_some()));
                if let Some(title) = expected {
                    assert_eq!(m.entries[0].choice, PaletteChoice::NewPage(title.into()));
                }
            });
        }
    }

    fn assert_selection_visible(modal: &Entity<PaletteModal>, cx: &gpui::VisualTestContext, expected: usize) {
        modal.read_with(cx, |m, _| {
            assert_eq!(m.selected, expected);
            // GPUI's ItemSize.item is the padded viewport, not an individual row.
            // The virtual content is one measured line for each logical item.
            let measured = m.index.handle.0.borrow().last_item_size.expect("result measured");
            let count = m.entries.len().max(1);
            let height = px(f32::from(measured.contents.height) / count as f32);
            let top = m.scroll.offset().y + height * expected as f32;
            let viewport = m.scroll.bounds().size.height;
            assert!(height > px(0.), "missing measured row");
            assert!(viewport > px(0.), "missing viewport");
            assert_eq!(viewport, measured.item.height, "scrollbar and list disagree on the viewport");
            assert!(height > px(0.) && top >= px(0.) && top + height <= viewport, "row {expected}: {top:?} + {height:?} / {viewport:?}");
        });
    }

    #[gpui::test]
    fn reduced_motion_opens_palette_without_an_entrance_tween(cx: &mut TestAppContext) {
        cx.update(|app| app.set_reduce_motion(true));
        let (modal, cx) = open_palette_with_starred(2, cx);
        modal.read_with(cx, |m, _| {
            assert!(!m.entrance.is_running());
            assert!(!m.entries.is_empty());
        });
    }

    #[gpui::test]
    fn palette_arrow_keys_clamp_at_edges(cx: &mut TestAppContext) {
        let (modal, cx) = open_palette_with_starred(25, cx);
        for (key, expected) in [("up", 0), ("pagedown", 11), ("pagedown", 22), ("pagedown", 25), ("down", 25), ("pageup", 14), ("up", 13)] {
            cx.simulate_keystrokes(key);
            cx.run_until_parked();
            assert_selection_visible(&modal, cx, expected);
        }
    }

    #[gpui::test]
    fn palette_overflow_list_fits_small_window_and_scrolls_to_selection(cx: &mut TestAppContext) {
        let (modal, cx) = open_palette_with_starred(25, cx);
        cx.simulate_keystrokes("pagedown");
        cx.run_until_parked();
        assert_selection_visible(&modal, cx, 11);
        let window_size = size(px(400.), px(320.));
        cx.simulate_resize(window_size);
        cx.run_until_parked();
        assert_selection_visible(&modal, cx, 11);
        modal.read_with(cx, |m, _| {
            let bounds = m.scroll.bounds();
            assert!(bounds.top() > px(0.) && bounds.bottom() <= window_size.height);
            assert!(bounds.left() >= px(0.) && bounds.right() <= window_size.width);
            assert!(m.scroll.max_offset().y > px(0.));
        });
        for i in 12..=25 {
            cx.simulate_keystrokes("down");
            cx.run_until_parked();
            assert_selection_visible(&modal, cx, i);
        }
        for expected in [20, 15, 10, 5, 0, 0] {
            cx.simulate_keystrokes("pageup");
            cx.run_until_parked();
            assert_selection_visible(&modal, cx, expected);
        }
    }

    fn measured_page_rows(modal: &Entity<PaletteModal>, cx: &gpui::VisualTestContext) -> usize {
        modal.read_with(cx, |m, _| {
            let measured = m.index.handle.0.borrow().last_item_size.expect("result measured");
            let row_height = f32::from(measured.contents.height) / m.entries.len() as f32;
            (f32::from(m.scroll.bounds().size.height) / row_height).floor() as usize
        })
    }

    #[gpui::test]
    fn palette_page_keys_follow_the_visible_results_after_resize(cx: &mut TestAppContext) {
        let (modal, cx) = open_palette_with_starred(25, cx);
        cx.simulate_resize(size(px(400.), px(320.)));
        cx.run_until_parked();
        let compact = measured_page_rows(&modal, cx);
        assert_eq!(compact, 5);
        cx.simulate_keystrokes("pagedown");
        cx.run_until_parked();
        assert_selection_visible(&modal, cx, compact);

        cx.simulate_resize(size(px(900.), px(800.)));
        cx.run_until_parked();
        let wide = measured_page_rows(&modal, cx);
        assert_eq!(wide, 11);
        cx.simulate_keystrokes("pagedown");
        cx.run_until_parked();
        assert_selection_visible(&modal, cx, compact + wide);
        cx.simulate_keystrokes("pageup");
        cx.run_until_parked();
        assert_selection_visible(&modal, cx, compact);
    }

    #[gpui::test]
    fn command_palette_pages_with_large_type_and_keeps_the_result_in_view(cx: &mut TestAppContext) {
        use crate::commands::catalog::build_command_catalog;
        use flowie_ui::platform::Os;
        use flowie_ui::ui::theme::{set_active_theme, ThemeOptions, ThemeRegistry};

        let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
        let catalog = build_command_catalog(Os::Mac, &Default::default(), |_| Default::default());
        let (modal, cx) =
            cx.add_window_view(|window, cx| PaletteModal::new(PaletteMode::Commands, session, window, cx).with_commands(catalog, cx));
        cx.simulate_resize(size(px(400.), px(320.)));
        cx.run_until_parked();
        let default_rows = measured_page_rows(&modal, cx);
        cx.simulate_keystrokes("pagedown");
        cx.run_until_parked();
        assert_selection_visible(&modal, cx, default_rows);

        cx.update(|window, app| {
            let theme = ThemeRegistry::builtin().resolve(&ThemeOptions { ui_size: 18, ..Default::default() });
            set_active_theme(theme, app);
            window.refresh();
        });
        cx.run_until_parked();
        let larger_type_rows = measured_page_rows(&modal, cx);
        assert!((1..default_rows).contains(&larger_type_rows));
        cx.simulate_keystrokes("pageup");
        cx.run_until_parked();
        assert_selection_visible(&modal, cx, default_rows - larger_type_rows);
        cx.simulate_keystrokes("pagedown");
        cx.run_until_parked();
        assert_selection_visible(&modal, cx, default_rows);
    }

    fn large_search_tree() -> Tree {
        Tree::from_nodes((1..=search_work::LARGE_OUTLINE).map(|index| {
            let mut n = flowie_core::Node::new(NodeId(index as u128), ROOT, format!("{index:04}"));
            n.text = format!("item {index}");
            n
        }))
    }

    #[gpui::test]
    fn quick_find_queues_a_full_page_even_when_only_the_placeholder_is_showing(cx: &mut TestAppContext) {
        let session = cx.new(|_| DocumentSession::new(Workspace::new(large_search_tree()), None, &[], None));
        let (modal, cx) = cx.add_window_view(|window, cx| PaletteModal::new(PaletteMode::Jump, session, window, cx));
        cx.simulate_resize(size(px(400.), px(320.)));
        cx.run_until_parked();
        modal.update(cx, |m, cx| {
            assert_eq!(m.entries.len(), 1); // Home, with no starred items.
            m.set_query("item".into(), cx);
            assert!(m.search_task.is_some() && m.entries.is_empty());
            m.page_selection(1, cx);
        });
        cx.run_until_parked();
        assert_eq!(measured_page_rows(&modal, cx), 5);
        assert_selection_visible(&modal, cx, 5);
    }

    #[gpui::test]
    fn palette_search_confirms_latest_committed_ime_text(cx: &mut TestAppContext) {
        use gpui::EntityInputHandler;
        let mut tree = large_search_tree();
        tree.set_text(NodeId(3), "**另外**");
        let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
        let (modal, cx) = cx.add_window_view(|window, cx| PaletteModal::new(PaletteMode::Jump, session, window, cx));
        let field = modal.read_with(cx, |m, _| m.query_field.clone());
        let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let observed = events.clone();
        let _sub = cx.update(|_, cx| cx.subscribe(&modal, move |_, event: &PaletteEvent, _| observed.borrow_mut().push(event.clone())));
        modal.update(cx, |m, cx| {
            m.set_query("item".into(), cx);
            m.confirm(cx);
        });
        cx.update(|window, cx| field.update(cx, |f, cx| f.replace_and_mark_text_in_range(Some(0..4), "另外", None, window, cx)));
        assert!(modal.read_with(cx, |m, _| m.confirm_when_ready), "composing should not submit a new query");
        cx.update(|window, cx| {
            field.update(cx, |f, cx| {
                f.replace_text_in_range(None, "另外", window, cx);
                f.unmark_text(window, cx);
            })
        });
        // Committing the same marked text once supersedes the old query and submission.
        modal.update(cx, |m, cx| {
            assert!(m.search_task.is_some());
            assert!(!m.confirm_when_ready);
            m.confirm(cx);
        });
        cx.run_until_parked();
        assert!(matches!(events.borrow().as_slice(), [PaletteEvent::Selected { choice: PaletteChoice::Node(NodeId(3)), .. }]));
        modal.read_with(cx, |m, _| assert!(!m.entries.iter().any(|e| matches!(e.choice, PaletteChoice::NewPage(_)))));
    }

    #[gpui::test]
    fn a_long_palette_builds_only_the_viewport_and_restarts_on_filter(cx: &mut TestAppContext) {
        let (modal, cx) = open_palette_with_starred(240, cx);
        cx.simulate_resize(size(px(320.), px(600.)));
        modal.update(cx, |m, cx| m.move_selection(240, cx));
        cx.run_until_parked();
        assert_selection_visible(&modal, cx, 240);
        modal.read_with(cx, |m, _| {
            assert!((1..=16).contains(&m.index.largest_slice));
            assert!(m.scroll.offset().y < px(0.));
        });
        modal.update(cx, |m, cx| m.set_query("item 197".into(), cx));
        cx.run_until_parked();
        assert_selection_visible(&modal, cx, 0);
        modal.read_with(cx, |m, _| {
            assert_eq!(m.entries[0].label, "item 197");
            assert_eq!(m.scroll.offset().y, px(0.));
        });
    }

    #[gpui::test]
    fn a_missing_destination_draws_one_line_without_creating_a_choice(cx: &mut TestAppContext) {
        let (modal, cx) = open_palette_with_starred(3, cx);
        modal.update(cx, |m, cx| {
            m.mode = PaletteMode::ImportTo;
            m.set_query("not-a-destination".into(), cx);
        });
        cx.run_until_parked();
        modal.read_with(cx, |m, _| {
            assert!(m.entries.is_empty());
            assert_eq!(m.scroll.bounds().size.height, px(ROW_HEIGHT));
            assert_eq!(m.scroll.max_offset().y, px(0.));
        });
        modal.update(cx, |m, cx| m.set_query("item 2".into(), cx));
        cx.run_until_parked();
        assert_selection_visible(&modal, cx, 0);
        modal.read_with(cx, |m, _| assert_eq!(m.entries[0].label, "item 2"));
    }

    #[gpui::test]
    fn submitting_an_empty_command_keeps_focus_for_a_corrected_jump(cx: &mut TestAppContext) {
        use crate::actions::keymap::KeymapEngine;
        use crate::config::AppConfig;
        use flowie_ui::platform;

        cx.update(|cx| {
            let host = platform::create_host();
            platform::install_platform(host.clone(), cx);
            KeymapEngine::install(&AppConfig::default(), host.as_ref(), cx);
        });
        let mut tree = Tree::new();
        let target = tree.create_at(ROOT, 0, "Original outline text containing saffron4701");
        let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
        let revision = session.read_with(cx, |s, _| s.ws.tree.revision());
        let (modal, cx) = cx.add_window_view(|window, cx| PaletteModal::new(PaletteMode::Jump, session.clone(), window, cx));
        let field = modal.read_with(cx, |m, _| m.query_field.clone());
        let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let observed = events.clone();
        let _sub = cx.update(|_, cx| cx.subscribe(&modal, move |_, event: &PaletteEvent, _| observed.borrow_mut().push(event.clone())));
        cx.simulate_resize(size(px(320.), px(600.)));
        cx.run_until_parked();
        cx.simulate_input(">no_such_commandXXX");
        cx.run_until_parked();
        assert!(modal.read_with(cx, |m, _| m.entries.is_empty()));
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(events.borrow().is_empty(), "Enter on a status must neither close nor select");
        assert!(cx.update(|window, cx| field.read(cx).is_focused(window)));
        assert_eq!(field.read_with(cx, |f, _| f.text().to_owned()), ">no_such_commandXXX");

        cx.simulate_keystrokes(if platform::is_mac_like() { "cmd-a" } else { "ctrl-a" });
        cx.simulate_input("saffron4701");
        cx.run_until_parked();
        assert_eq!(field.read_with(cx, |f, _| f.text().to_owned()), "saffron4701");
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(matches!(
            events.borrow().as_slice(),
            [PaletteEvent::Selected { mode: PaletteMode::Jump, choice: PaletteChoice::Node(id) }] if *id == target
        ));
        session.read_with(cx, |s, _| {
            assert_eq!(s.ws.tree.revision(), revision);
            assert_eq!(s.ws.tree.node(target).text, "Original outline text containing saffron4701");
        });
    }

    #[gpui::test]
    fn short_palette_fits_its_rows(cx: &mut TestAppContext) {
        let (modal, cx) = open_palette_with_starred(1, cx);
        modal.read_with(cx, |m, _| {
            assert_eq!(m.scroll.bounds().size.height, px(2. * ROW_HEIGHT));
            assert_eq!(m.scroll.max_offset().y, px(0.));
        });
    }

    #[gpui::test]
    fn command_deep_hit_exposes_both_macro_names_and_enter_keeps_the_full_targets(cx: &mut TestAppContext) {
        use crate::actions::keymap::KeymapEngine;
        use crate::command_schema::{CommandId, KeybindingRule, MacroSpec, MacroStep, TriggerChord};
        use crate::commands::catalog::build_command_catalog;
        use crate::config::AppConfig;
        use flowie_ui::components::palette::PaletteRow;
        use flowie_ui::platform::{self, Os};

        let prefix = "文👨‍👩‍👧‍👦".repeat(66);
        let targets = [("甲", "nav.today"), ("乙", "nav.toggle_sidebar")].map(|(suffix, id)| {
            BindingTarget::Macro(MacroSpec {
                name: Some(format!("{prefix}季度归档{suffix}")),
                steps: vec![MacroStep { id: CommandId::new(id), args: serde_json::Value::Null, bind_output: None }],
                on_error: Default::default(),
                undo_group: Default::default(),
            })
        });
        let mut cfg = AppConfig::default();
        for (keys, target) in ["cmd-alt-8", "cmd-alt-9"].into_iter().zip(&targets) {
            cfg.bindings.push(KeybindingRule {
                shortcut_id: None,
                chord: TriggerChord::Keys(keys.into()),
                when: None,
                target: Some(target.clone()),
            });
        }
        let mut catalog = build_command_catalog(Os::Mac, &cfg, |_| Default::default());
        catalog.retain(|item| matches!(item.target, BindingTarget::Macro(_)));
        cx.update(|app| {
            let host = platform::create_host();
            platform::install_platform(host.clone(), app);
            KeymapEngine::install(&cfg, host.as_ref(), app);
            app.set_reduce_motion(true);
        });
        let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
        let (modal, cx) =
            cx.add_window_view(|window, cx| PaletteModal::new(PaletteMode::Commands, session, window, cx).with_commands(catalog, cx));
        let submitted = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let observed = submitted.clone();
        let _sub = cx.update(|_, app| {
            app.subscribe(&modal, move |_, event: &PaletteEvent, _| {
                if let PaletteEvent::Selected { mode: PaletteMode::Commands, choice: PaletteChoice::Command(target) } = event {
                    observed.borrow_mut().push(target.clone());
                }
            })
        });
        cx.simulate_resize(size(px(360.), px(640.)));
        cx.run_until_parked();
        cx.simulate_input("归档");
        cx.run_until_parked();
        let labels = modal.read_with(cx, |m, app| {
            assert_eq!(m.entries.len(), 2);
            [0, 1].map(|position| {
                let Some(PaletteRow::Command(line)) = m.project_row(position, true, app) else { panic!("expected command row") };
                line.label.to_owned()
            })
        });
        cx.simulate_keystrokes("enter down enter");
        cx.run_until_parked();
        assert_eq!(submitted.borrow().as_slice(), targets.as_slice());
        for (label, tail) in labels.iter().zip(["归档甲", "归档乙"]) {
            assert!(label.starts_with('…') && label.ends_with(tail), "expected a bounded title around {tail}: {label}");
        }
    }

    #[gpui::test]
    fn command_palette_filters_localized_english_and_ignores_disabled_confirm(cx: &mut TestAppContext) {
        let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
        let catalog = vec![
            CommandPaletteItem {
                target: BindingTarget::simple("nav.toggle_sidebar"),
                label: "显示 / 隐藏侧栏".into(),
                english_label: "Toggle sidebar".into(),
                group_label: "导航".into(),
                english_group_label: "Navigation".into(),
                aliases: String::new(),
                icon: VisualIcon::Svg("panel-left"),
                shortcut_keys: Some("cmd-\\".into()),
                shortcut_text: "⌘\\".into(),
                enabled: true,
                checked: true,
            },
            CommandPaletteItem {
                target: BindingTarget::simple("nav.star"),
                label: "收藏页面".into(),
                english_label: "Star page".into(),
                group_label: "导航".into(),
                english_group_label: "Navigation".into(),
                aliases: String::new(),
                icon: VisualIcon::Svg("star"),
                shortcut_keys: Some("cmd-shift-s".into()),
                shortcut_text: "⌘⇧S".into(),
                enabled: false,
                checked: false,
            },
        ];

        let (modal, cx) =
            cx.add_window_view(|window, cx| PaletteModal::new(PaletteMode::Commands, session, window, cx).with_commands(catalog, cx));
        let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let observed = events.clone();
        let _sub = cx.update(|_, cx| cx.subscribe(&modal, move |_, event: &PaletteEvent, _| observed.borrow_mut().push(event.clone())));
        cx.run_until_parked();

        // Opening Commands directly must keep the same correction path as a prefixed Jump.
        modal.update(cx, |m, cx| {
            m.set_query(">nothingshouldmatch123".into(), cx);
            assert!(m.entries.is_empty());
            m.confirm(cx);
        });
        assert!(events.borrow().is_empty());
        assert!(cx.update(|window, cx| modal.read(cx).query_field.read(cx).is_focused(window)));

        // Filter to the disabled command by English label; confirm must do nothing.
        modal.update(cx, |m, cx| {
            m.set_query("star".into(), cx);
            assert_eq!(m.entries.len(), 1);
            assert!(m.entries[0].disabled);
            assert_eq!(m.entries[0].detail, "Star page · 导航");
            m.confirm(cx);
        });
        assert!(events.borrow().is_empty(), "confirming a disabled command must not emit Selected");

        // Filter to the enabled command by localized Chinese label and confirm.
        modal.update(cx, |m, cx| {
            m.set_query("SiDebar 导航 sidebar".into(), cx);
            assert_eq!(m.command_terms, ["sidebar", "导航"]);
            assert_eq!(m.entries[0].label, "显示 / 隐藏侧栏");
            assert_eq!(m.entries[0].detail, "Toggle sidebar · 导航");
            m.set_query("nav.toggle_sidebar".into(), cx);
            assert_eq!(m.entries[0].detail, "导航");
            let mut fallback = m.commands[0].clone();
            fallback.english_label = "nav.toggle_sidebar".into();
            assert_eq!(command_detail(&fallback, &m.command_terms), "导航");
            m.set_query("侧栏".into(), cx);
            assert_eq!(m.entries.len(), 1);
            assert_eq!(m.entries[0].detail, "导航");
            assert!(m.entries[0].checked);
            assert!(!m.entries[0].disabled);
            m.confirm(cx);
        });
        assert!(matches!(
            events.borrow().as_slice(),
            [PaletteEvent::Selected { mode: PaletteMode::Commands, choice: PaletteChoice::Command(t) }]
                if *t == BindingTarget::simple("nav.toggle_sidebar")
        ));
    }

    #[gpui::test]
    fn jump_palette_switches_to_command_search_on_gt_prefix(cx: &mut TestAppContext) {
        let mut tree = Tree::new();
        let page = tree.create_at(ROOT, 0, "Project notes");
        tree.set_star(page, "Project notes".into());
        let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
        let catalog = vec![CommandPaletteItem {
            target: BindingTarget::simple("nav.toggle_sidebar"),
            label: "Toggle sidebar".into(),
            english_label: "Toggle sidebar".into(),
            group_label: "Navigation".into(),
            english_group_label: "Navigation".into(),
            aliases: String::new(),
            icon: VisualIcon::Svg("panel-left"),
            shortcut_keys: Some("cmd-\\".into()),
            shortcut_text: "⌘\\".into(),
            enabled: true,
            checked: false,
        }];

        let (modal, cx) =
            cx.add_window_view(|window, cx| PaletteModal::new(PaletteMode::Jump, session, window, cx).with_commands(catalog, cx));
        let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let observed = events.clone();
        let _sub = cx.update(|_, cx| cx.subscribe(&modal, move |_, event: &PaletteEvent, _| observed.borrow_mut().push(event.clone())));
        cx.run_until_parked();

        // Initially shows Home + starred page, not commands.
        modal.read_with(cx, |m, _| {
            assert!(m.entries.iter().any(|e| matches!(e.choice, PaletteChoice::Node(ROOT))));
            assert!(!m.entries.iter().any(|e| matches!(e.choice, PaletteChoice::Command(_))));
        });

        let bounds = modal.read_with(cx, |m, _| m.scroll.bounds());
        // Switching from the visible control uses the same route as typing >.
        cx.update(|window, app| modal.update(app, |m, cx| m.toggle_jump_mode(window, cx)));
        cx.run_until_parked();
        modal.read_with(cx, |m, _| {
            assert_eq!(m.scroll.bounds().left(), bounds.left());
            assert_eq!(m.scroll.bounds().size.width, bounds.size.width);
            assert_eq!(m.scroll.bounds().top(), bounds.top());
        });

        // Typing `>sidebar` dynamically switches into command search.
        modal.update(cx, |m, cx| {
            m.set_query(">sidebar".into(), cx);
            assert_eq!(m.entries.len(), 1);
            assert_eq!(m.command_terms, ["sidebar"]);
            assert_eq!(m.entries[0].detail, "Navigation");
            assert_eq!(m.entries[0].choice, PaletteChoice::Command(BindingTarget::simple("nav.toggle_sidebar")));
            m.confirm(cx);
        });
        assert!(matches!(
            events.borrow().as_slice(),
            [PaletteEvent::Selected { mode: PaletteMode::Jump, choice: PaletteChoice::Command(t) }]
                if *t == BindingTarget::simple("nav.toggle_sidebar")
        ));

        // Removing `>` returns to page search.
        modal.update(cx, |m, cx| {
            m.set_query("".into(), cx);
            assert!(m.command_terms.is_empty());
            assert!(m.entries.iter().any(|e| matches!(e.choice, PaletteChoice::Node(ROOT))));
        });
    }

    #[gpui::test]
    fn recycled_palette_slot_rejects_a_stale_pick_and_only_commits_the_current_target(cx: &mut TestAppContext) {
        use flowie_ui::components::palette::PaletteIntent;

        let (modal, cx) = open_palette_with_starred(3, cx);
        let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let observed = events.clone();
        let _sub = cx.update(|_, cx| cx.subscribe(&modal, move |_, event: &PaletteEvent, _| observed.borrow_mut().push(event.clone())));
        let previous = modal.read_with(cx, |m, _| m.index.revision);
        modal.update(cx, |m, cx| {
            m.set_query("item 2".into(), cx);
            m.move_selection(1, cx);
        });
        cx.run_until_parked();
        let (current, target) = modal.read_with(cx, |m, _| {
            assert_ne!(previous, m.index.revision);
            assert_eq!(m.entries[0].label, "item 2");
            assert_eq!(m.selected, 1);
            (m.index.revision, m.entries[0].choice.clone())
        });
        cx.update(|window, app| {
            modal.update(app, |m, cx| {
                m.on_palette_intent(&PaletteIntent::Pick { position: 0, revision: previous }, window, cx);
                m.on_palette_intent(&PaletteIntent::Pick { position: m.entries.len(), revision: current }, window, cx);
            });
        });
        cx.run_until_parked();
        assert!(events.borrow().is_empty());
        // A real pointer event at the first visible row must travel through the
        // new UI callback, supersede the keyboard cursor and select its own id.
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let at = modal.read_with(cx, |m, _| {
            assert_eq!(m.selected, 1);
            let bounds = m.scroll.bounds();
            assert_eq!(m.scroll.offset().y, px(0.));
            gpui::point(bounds.center().x, bounds.top() + px(ROW_HEIGHT / 2.))
        });
        cx.simulate_mouse_down(at, gpui::MouseButton::Left, Default::default());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.simulate_mouse_up(at, gpui::MouseButton::Left, Default::default());
        cx.run_until_parked();
        assert!(matches!(events.borrow().as_slice(), [PaletteEvent::Selected { mode: PaletteMode::Jump, choice }] if choice == &target));
    }

    #[gpui::test]
    fn palette_release_after_query_recycles_pressed_slot_does_not_choose_replacement(cx: &mut TestAppContext) {
        use gpui::MouseButton;

        let (modal, cx) = open_palette_with_starred(3, cx);
        let field = modal.read_with(cx, |m, _| m.query_field.clone());
        let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let observed = events.clone();
        let _sub = cx.update(|_, cx| cx.subscribe(&modal, move |_, event: &PaletteEvent, _| observed.borrow_mut().push(event.clone())));
        let first_slot = |m: &PaletteModal| {
            let row = &m.entries[0];
            assert!(!row.disabled);
            assert_eq!(m.scroll.offset().y, px(0.));
            let bounds = m.scroll.bounds();
            let measured = m.index.handle.0.borrow().last_item_size.expect("result measured");
            let height = px(f32::from(measured.contents.height) / m.entries.len() as f32);
            assert!(height > px(0.) && height <= bounds.size.height && bounds.size.width > px(0.));
            (gpui::point(bounds.center().x, bounds.top() + height / 2.), row.choice.clone(), m.index.revision)
        };
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let (at, old, initial_revision) = modal.read_with(cx, |m, _| first_slot(m));
        assert_eq!(old, PaletteChoice::Node(ROOT));
        cx.simulate_mouse_down(at, MouseButton::Left, Default::default());
        modal.update(cx, |m, cx| {
            m.set_query("item 2".into(), cx);
            m.move_selection(1, cx);
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let (now, new, current_revision) = modal.read_with(cx, |m, _| {
            assert_eq!(m.entries[0].label, "item 2");
            assert_eq!(m.selected, 1);
            first_slot(m)
        });
        assert_eq!(now, at, "the same physical slot must be under the pointer");
        assert_ne!(initial_revision, current_revision);
        assert_ne!(old, new);
        assert!(events.borrow().is_empty());
        cx.simulate_mouse_up(at, MouseButton::Left, Default::default());
        cx.run_until_parked();
        assert!(events.borrow().is_empty(), "release chose a recycled result: {:?}", events.borrow());
        modal.read_with(cx, |m, app| {
            assert_eq!(m.query_field.entity_id(), field.entity_id());
            assert_eq!(m.query(app), "item 2");
            assert_eq!(m.selected, 1);
            assert_eq!(m.index.revision, current_revision);
        });
        assert!(cx.update(|window, app| field.read(app).is_focused(window)));

        cx.simulate_mouse_down(at, MouseButton::Left, Default::default());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.simulate_mouse_up(at, MouseButton::Left, Default::default());
        cx.run_until_parked();
        assert!(matches!(events.borrow().as_slice(), [PaletteEvent::Selected { mode: PaletteMode::Jump, choice }] if choice == &new));
        assert_eq!(modal.read_with(cx, |m, _| m.selected), 0);
    }

    #[test]
    fn search_highlight_terms_deduplicates_and_bounds_tokens() {
        assert!(search_highlight_terms("   ").is_empty());
        assert_eq!(search_highlight_terms("  Alpha   BETA alpha  "), vec!["alpha", "beta"]);
        let many: String = (0..24).map(|i| format!("t{i}")).collect::<Vec<_>>().join(" ");
        assert_eq!(search_highlight_terms(&many).len(), 16);
    }

    #[gpui::test]
    fn search_results_preserve_structured_ancestors_and_sync_highlight_terms(cx: &mut TestAppContext) {
        let mut tree = Tree::new();
        let l1 = tree.create_at(ROOT, 0, "Engineering Architecture Review");
        let blank = tree.create_at(l1, 0, "   ");
        let l2 = tree.create_at(blank, 0, "Design › v2\nSecond line");
        let l3 = tree.create_at(l2, 0, "Search Results");
        let deep = tree.create_at(l3, 0, "Deep target saffron91");
        let top = tree.create_at(ROOT, 1, "Top level saffron91");

        let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
        let (modal, cx) = cx.add_window_view(|window, cx| PaletteModal::new(PaletteMode::Jump, session, window, cx));
        cx.simulate_resize(size(px(900.), px(800.)));
        cx.run_until_parked();

        modal.read_with(cx, |m, _| {
            assert!(m.highlight_terms.is_empty());
            assert_eq!(m.entries[0].choice, PaletteChoice::Node(ROOT));
            assert!(m.entries[0].ancestors.is_empty());
        });

        modal.update(cx, |m, cx| m.set_query("SAFFRON91 deep".into(), cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        modal.read_with(cx, |m, _| {
            assert_eq!(m.highlight_terms, vec!["saffron91", "deep"]);
            let hit = m.entries.iter().find(|e| e.choice == PaletteChoice::Node(deep)).expect("deep match");
            assert_eq!(hit.ancestors, vec!["Engineering Architecture Review", "Design › v2", "Search Results"]);
        });

        modal.update(cx, |m, cx| m.set_query("saffron91".into(), cx));
        cx.run_until_parked();
        cx.simulate_keystrokes("down");
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_selection_visible(&modal, cx, 1);
        modal.read_with(cx, |m, _| {
            assert_eq!(m.highlight_terms, vec!["saffron91"]);
            let top_hit = m.entries.iter().find(|e| e.choice == PaletteChoice::Node(top)).expect("top match");
            assert_eq!(top_hit.ancestors, vec![t!("common.home").to_string()]);
        });

        modal.update(cx, |m, cx| m.set_query(">sidebar".into(), cx));
        cx.run_until_parked();
        modal.read_with(cx, |m, _| assert!(m.highlight_terms.is_empty()));
    }

    #[gpui::test]
    fn multiline_hit_shows_its_matching_continuation_without_retargeting_the_page(cx: &mut TestAppContext) {
        let mut tree = Tree::new();
        let parent = tree.create_at(ROOT, 0, "旅行");
        let target = tree.create_at(parent, 0, "行程安排\n\n出发前 **确认车票** 和发车时间");
        let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
        let (modal, cx) = cx.add_window_view(|window, cx| PaletteModal::new(PaletteMode::Jump, session, window, cx));
        cx.run_until_parked();
        modal.update(cx, |m, cx| m.set_query("车票 时间".into(), cx));
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        modal.read_with(cx, |m, app| {
            let hit = m.entries.iter().find(|e| e.choice == PaletteChoice::Node(target)).expect("matching continuation");
            assert_eq!(hit.label, "…出发前 确认车票 和发车时间");
            assert_eq!(hit.ancestors, vec!["旅行"]);
            assert_eq!(m.session.read(app).node_label(target), "行程安排");
        });
        modal.update(cx, |m, cx| m.set_query("行程".into(), cx));
        cx.run_until_parked();
        modal.read_with(cx, |m, _| assert_eq!(m.entries[0].label, "行程安排"));
    }

    #[gpui::test]
    fn jump_saved_search_keeps_the_highlighted_page_for_enter(cx: &mut TestAppContext) {
        use crate::actions::keymap::KeymapEngine;
        use crate::config::AppConfig;
        use flowie_ui::platform;

        cx.update(|app| {
            let host = platform::create_host();
            platform::install_platform(host.clone(), app);
            KeymapEngine::install(&AppConfig::default(), host.as_ref(), app);
            app.set_reduce_motion(true);
        });
        let (modal, cx) = open_palette_with_starred(16, cx);
        let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let observed = events.clone();
        let _sub = cx.update(|_, cx| cx.subscribe(&modal, move |_, event: &PaletteEvent, _| observed.borrow_mut().push(event.clone())));
        cx.simulate_input("item");
        cx.run_until_parked();
        cx.simulate_keystrokes("pagedown");
        cx.run_until_parked();
        assert_selection_visible(&modal, cx, 11);
        let (target, star) = modal.read_with(cx, |m, _| {
            let bounds = m.scroll.bounds();
            // The query star sits above the list, inside the 42px input line.
            (m.entries[m.selected].choice.clone(), gpui::point(bounds.right() - px(23.), bounds.top() - px(26.)))
        });
        assert!(matches!(target, PaletteChoice::Node(_)));
        cx.simulate_mouse_down(star, gpui::MouseButton::Left, Default::default());
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.simulate_mouse_up(star, gpui::MouseButton::Left, Default::default());
        cx.run_until_parked();
        assert_eq!(modal.read_with(cx, |m, _| m.entries[0].icon), icons::SAVED_SEARCH);
        assert!(cx.update(|window, app| modal.read(app).query_field.read(app).is_focused(window)));
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(
            matches!(events.borrow().as_slice(), [PaletteEvent::Selected { choice, .. }] if choice == &target),
            "{:?}",
            events.borrow()
        );
        assert_selection_visible(&modal, cx, 12);
    }

    #[gpui::test]
    fn jump_saved_search_distinguishes_the_filter_action_and_unsaves_by_identity(cx: &mut TestAppContext) {
        use flowie_ui::components::palette::PaletteIntent;

        let (modal, cx) = open_palette_with_starred(2, cx);
        modal.update_in(cx, |m, window, cx| {
            m.set_query("item".into(), cx);
            m.move_selection(2, cx);
            assert_eq!(m.entries[m.selected].icon, icons::SEARCH_FILTER);
            m.on_palette_intent(&PaletteIntent::ToggleSaveSearch, window, cx);
        });
        cx.run_until_parked();
        modal.update_in(cx, |m, window, cx| {
            assert_eq!(m.entries[0].choice, m.entries[m.selected].choice);
            assert_eq!(m.entries[m.selected].icon, icons::SEARCH_FILTER);
            m.move_selection(-1, cx);
            let rev = m.index.revision;
            m.on_palette_intent(&PaletteIntent::ToggleSavedSearchRow { position: 0, revision: rev }, window, cx);
        });
        cx.run_until_parked();
        assert_selection_visible(&modal, cx, 1);
        modal.read_with(cx, |m, _| assert!(matches!(m.entries[1].choice, PaletteChoice::Node(_))));
    }

    #[gpui::test]
    fn jump_saved_search_does_not_cancel_a_pending_confirm_or_restart_finished_results(cx: &mut TestAppContext) {
        let session = cx.new(|_| DocumentSession::new(Workspace::new(large_search_tree()), None, &[], None));
        let (modal, cx) = cx.add_window_view(|window, cx| PaletteModal::new(PaletteMode::Jump, session.clone(), window, cx));
        let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let observed = events.clone();
        let _sub = cx.update(|_, cx| cx.subscribe(&modal, move |_, event: &PaletteEvent, _| observed.borrow_mut().push(event.clone())));
        modal.update(cx, |m, cx| {
            m.set_query("item".into(), cx);
            assert!(m.search_task.is_some());
            m.confirm(cx);
            session.update(cx, |s, cx| s.toggle_saved_search("unrelated", "", cx));
        });
        cx.run_until_parked();
        assert!(matches!(events.borrow().as_slice(), [PaletteEvent::Selected { choice: PaletteChoice::Node(_), .. }]));
        let first = modal.read_with(cx, |m, _| m.entries[0].choice.clone());
        session.update(cx, |s, cx| s.toggle_saved_search("item", "", cx));
        modal.read_with(cx, |m, _| {
            assert!(m.search_task.is_none());
            assert_eq!(m.entries[0].icon, icons::SAVED_SEARCH);
            assert_eq!(m.entries[m.selected].choice, first);
        });
        // A new query still cancels an Enter queued for the previous one.
        modal.update(cx, |m, cx| {
            m.set_query("item 10".into(), cx);
            m.confirm(cx);
            session.update(cx, |s, cx| s.toggle_saved_search("item 10", "", cx));
            m.set_query("item 20".into(), cx);
        });
        cx.run_until_parked();
        assert_eq!(events.borrow().len(), 1);
    }

    #[gpui::test]
    fn jump_preferences_track_unfiltered_saved_rows_and_the_equivalent_filter(cx: &mut TestAppContext) {
        use flowie_ui::components::palette::PaletteIntent;

        let (modal, cx) = open_palette_with_starred(1, cx);
        let session = modal.read_with(cx, |m, _| m.session.clone());
        session.update(cx, |s, cx| {
            s.toggle_saved_search("first", "", cx);
            s.toggle_saved_search("item", "", cx);
        });
        cx.run_until_parked();
        for _ in 0..3 {
            cx.simulate_keystrokes("down");
        }
        cx.run_until_parked();
        assert_selection_visible(&modal, cx, 3);
        session.update(cx, |s, cx| s.toggle_saved_search("first", "", cx));
        cx.run_until_parked();
        assert_selection_visible(&modal, cx, 2);
        let old = modal.update_in(cx, |m, window, cx| {
            assert_eq!(m.entries[m.selected].choice, PaletteChoice::Search("item".into()));
            m.set_query("item".into(), cx);
            let press = PaletteIntent::ToggleSavedSearchRow { position: 0, revision: m.index.revision };
            m.on_palette_intent(&press, window, cx);
            press
        });
        cx.run_until_parked();
        modal.update_in(cx, |m, window, cx| {
            assert_eq!(m.entries[m.selected].icon, icons::SEARCH_FILTER);
            m.on_palette_intent(&old, window, cx);
        });
        assert!(session.read_with(cx, |s, _| s.saved_searches.is_empty()));
    }

    #[gpui::test]
    fn jump_preferences_recheck_changed_trees_but_leave_command_results_alone(cx: &mut TestAppContext) {
        let (modal, cx) = open_palette_with_starred(1, cx);
        let session = modal.read_with(cx, |m, _| m.session.clone());
        let page = modal.update(cx, |m, cx| {
            m.set_query("item".into(), cx);
            let PaletteChoice::Node(id) = m.entries[0].choice else { panic!("expected page") };
            id
        });
        session.update(cx, |s, cx| {
            s.ws.tree.create_at(ROOT, 0, "unrelated");
            s.toggle_saved_search("item", "", cx);
        });
        cx.run_until_parked();
        modal.read_with(cx, |m, _| assert_eq!(m.entries[m.selected].choice, PaletteChoice::Node(page)));
        session.update(cx, |s, cx| {
            s.ws.tree.set_text(page, "renamed");
            s.toggle_saved_search("item", "", cx);
        });
        cx.run_until_parked();
        let revision = modal.update(cx, |m, cx| {
            assert!(!m.entries.iter().any(|e| e.choice == PaletteChoice::Node(page)));
            m.set_query(">".into(), cx);
            m.index.revision
        });
        session.update(cx, |s, cx| s.toggle_saved_search("item", "", cx));
        cx.run_until_parked();
        assert_eq!(modal.read_with(cx, |m, _| m.index.revision), revision);
    }

    #[gpui::test]
    fn jump_palette_stars_and_unstars_saved_searches_from_input_and_results(cx: &mut TestAppContext) {
        use flowie_ui::components::palette::PaletteIntent;

        let mut tree = Tree::new();
        tree.create_at(ROOT, 0, "Design spec #design");
        let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
        let (modal, cx) = cx.add_window_view(|window, cx| PaletteModal::new(PaletteMode::Jump, session.clone(), window, cx));
        cx.simulate_resize(size(px(900.), px(800.)));
        cx.run_until_parked();

        // Typing a query and toggling the search-box star saves it and keeps focus.
        modal.update_in(cx, |m, window, cx| {
            m.set_query("#design".into(), cx);
            m.on_palette_intent(&PaletteIntent::ToggleSaveSearch, window, cx);
        });
        cx.run_until_parked();
        assert_eq!(session.read_with(cx, |s, _| s.saved_searches.clone()), vec!["#design"]);
        assert!(cx.update(|window, cx| modal.read(cx).query_field.read(cx).is_focused(window)));

        // Clearing query shows the saved search in Jump results; toggling its row star removes it.
        modal.update_in(cx, |m, window, cx| {
            m.set_query(String::new(), cx);
            let pos = m.entries.iter().position(|e| e.choice == PaletteChoice::Search("#design".into())).expect("saved search entry");
            let rev = m.index.revision;
            m.on_palette_intent(&PaletteIntent::ToggleSavedSearchRow { position: pos, revision: rev }, window, cx);
        });
        cx.run_until_parked();
        assert!(session.read_with(cx, |s, _| s.saved_searches.is_empty()));
    }
}
