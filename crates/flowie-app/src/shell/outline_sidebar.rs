//! Toggleable Outline sidebar ordered from Home (`ROOT`).
//!
//! Lists only qualifying pages — items with children (`tree.has_children(tree.source(id))`)
//! and starred pages (`tree.is_starred(tree.source(id))`) — plus an optional top Starred
//! section when non-empty. Expansion state is purely local (`HashSet<NodeId>`) and never
//! mutates `node.collapsed`, undo history, or sync state.

mod drawer;

use std::collections::HashSet;
use std::rc::Rc;

use flowie_core::{NodeId, NodeIdMap, Tree, ROOT};
use gpui::{div, prelude::*, px, AnyElement, Context, ElementId, ScrollStrategy, SharedString, UniformListScrollHandle, Window};

use crate::config::AppConfig;
use crate::page::{PageEvent, PaletteRequest};
use crate::services::session::DocumentSession;
use crate::services::updater::{UpdateService, UpdateState};
use crate::shell::page_host::PageHost;
use flowie_ui::components::landscape::landscape_visible;
use flowie_ui::components::sidebar::{
    Branch, DockIntent, DockUpdate, DockUpdateKind, GroupIntent, PageIntent, RailGroup, RailIntent, RailMarker, RailPage, RailRow,
    ResizeIntent, SidebarChrome, SidebarDockChrome, SidebarDrawer, SidebarRail, SidebarResize,
};
use flowie_ui::i18n::t;
use flowie_ui::platform;
use flowie_ui::ui::theme::ActiveTheme;

/// One flattened row in the sidebar's Outline tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SidebarRow {
    pub id: NodeId,
    pub depth: usize,
    pub has_qualifying_children: bool,
    pub expanded: bool,
    pub starred: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SidebarSection {
    Starred,
    Outline,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum SidebarItem {
    SectionHeader(SidebarSection),
    Starred(NodeId),
    SavedSearch(String),
    Home,
    Outline(SidebarRow),
}

struct SidebarCache {
    tree_id: u64,
    structure_rev: u64,
    content_rev: u64,
    expanded_gen: u64,
    sections: Sections,
    star_keys: NodeIdMap<String>,
    saved_searches: Vec<String>,
    items: Rc<Vec<SidebarItem>>,
    pages: PageIndex,
    trail: Rc<PageTrail>,
}

/// Index the visible projection, not the document. A page may occur in the
/// shortcuts and again under several mirrors. Only one link carries the tab.
#[derive(Default)]
struct PageIndex {
    targets: NodeIdMap<usize>,
    saved_searches: Vec<(String, usize)>,
    parents: Vec<usize>,
    fallback: usize,
}

struct PageTrail {
    active_zoom: Option<NodeId>,
    fallback_zoom: NodeId,
    active_query: String,
    current: Option<usize>,
    cursor: usize,
    ancestors: Vec<usize>,
}

impl PageIndex {
    fn new(tree: &Tree, items: &[SidebarItem]) -> Self {
        let mut index = Self::default();
        let mut branch = Vec::<(usize, bool)>::new();
        for (ix, item) in items.iter().enumerate() {
            let mut parent = ix;
            match item {
                SidebarItem::SectionHeader(SidebarSection::Outline) => index.fallback = ix,
                SidebarItem::SectionHeader(SidebarSection::Starred) => {}
                SidebarItem::Home => {
                    index.targets.insert(ROOT, ix);
                    index.fallback = ix;
                }
                SidebarItem::Starred(id) => {
                    index.targets.insert(*id, ix);
                }
                SidebarItem::SavedSearch(query) => {
                    index.saved_searches.push((query.clone(), ix));
                }
                SidebarItem::Outline(row) => {
                    branch.truncate(row.depth);
                    let (ancestor, projected) = branch.last().copied().unwrap_or((ix, false));
                    parent = ancestor;
                    // Prefer a real outline occurrence over a projected copy,
                    // and either of those over a shortcut.
                    let target = index.targets.entry(row.id).or_insert(ix);
                    if !projected || matches!(items[*target], SidebarItem::Starred(_)) {
                        *target = ix;
                    }
                    if row.expanded {
                        branch.push((ix, projected || tree.source(row.id) != row.id));
                    }
                }
            }
            index.parents.push(parent);
        }
        index
    }

    /// A zoom change follows only the selected branch. A hidden leaf gives
    /// its nearest visible parent emphasis, not a false current-page wash.
    /// When running a whole-library search matching a saved search, highlight
    /// that saved search directly. When an auxiliary page (`Trash`, `What's New`)
    /// shares the sidebar (`active_zoom` is `None`), no outline row gets a false
    /// current-page wash while the drawer cursor still starts near `fallback_zoom`.
    #[cfg(test)]
    fn trail(&self, tree: &Tree, zoom: NodeId, active_query: &str) -> Rc<PageTrail> {
        self.trail_for(tree, Some(zoom), zoom, active_query)
    }

    fn trail_for(&self, tree: &Tree, active_zoom: Option<NodeId>, fallback_zoom: NodeId, active_query: &str) -> Rc<PageTrail> {
        let trimmed = active_query.trim();
        let Some(zoom) = active_zoom else {
            let nearest = self
                .targets
                .get(&fallback_zoom)
                .copied()
                .or_else(|| tree.ancestors(fallback_zoom).iter().rev().find_map(|id| self.targets.get(id).copied()));
            let cursor = nearest.unwrap_or(self.fallback);
            return Rc::new(PageTrail {
                active_zoom: None,
                fallback_zoom,
                active_query: String::new(),
                current: None,
                cursor,
                ancestors: Vec::new(),
            });
        };
        if zoom == ROOT && !trimmed.is_empty() {
            if let Some((_, ix)) = self.saved_searches.iter().find(|(q, _)| q == trimmed) {
                return Rc::new(PageTrail {
                    active_zoom: Some(zoom),
                    fallback_zoom,
                    active_query: trimmed.to_owned(),
                    current: Some(*ix),
                    cursor: *ix,
                    ancestors: Vec::new(),
                });
            }
        }
        let current = self.targets.get(&zoom).copied();
        let nearest = current.or_else(|| tree.ancestors(zoom).iter().rev().find_map(|id| self.targets.get(id).copied()));
        let cursor = nearest.unwrap_or(self.fallback);
        let mut ancestors = Vec::new();
        if let Some(mut ix) = nearest {
            loop {
                if Some(ix) != current {
                    ancestors.push(ix);
                }
                let parent = self.parents[ix];
                if parent == ix {
                    break;
                }
                ix = parent;
            }
        }
        ancestors.reverse();
        Rc::new(PageTrail { active_zoom: Some(zoom), fallback_zoom, active_query: trimmed.to_owned(), current, cursor, ancestors })
    }
}

/// Which sections show only their header (kept in settings, so it survives a restart).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sections {
    pub starred_collapsed: bool,
    pub outline_collapsed: bool,
}

impl Sections {
    pub fn from_config(cfg: &AppConfig) -> Self {
        Self { starred_collapsed: cfg.sidebar_starred_collapsed, outline_collapsed: cfg.sidebar_outline_collapsed }
    }

    fn collapsed(self, sec: SidebarSection) -> bool {
        match sec {
            SidebarSection::Starred => self.starred_collapsed,
            SidebarSection::Outline => self.outline_collapsed,
        }
    }
}

/// Whether `id` qualifies to appear in the Outline sidebar:
/// only items with children or starred pages.
pub fn is_qualifying(tree: &Tree, id: NodeId) -> bool {
    let src = tree.source(id);
    tree.has_children(src) || tree.is_starred(src) || tree.is_starred(id)
}

/// Flatten the visible Outline tree rows in Home (`ROOT`) order using local `expanded` state.
/// Direct qualifying children of `ROOT` are always visible at depth 0 (default 1 level expanded).
pub fn visible_outline_rows(tree: &Tree, expanded: &HashSet<NodeId>) -> Vec<SidebarRow> {
    let mut out = Vec::new();
    let mut path_sources = HashSet::new();
    collect_children(tree, ROOT, 0, expanded, &mut path_sources, &mut out);
    out
}

fn collect_children(
    tree: &Tree,
    parent: NodeId,
    depth: usize,
    expanded: &HashSet<NodeId>,
    path_sources: &mut HashSet<NodeId>,
    out: &mut Vec<SidebarRow>,
) {
    let src_parent = if parent == ROOT { ROOT } else { tree.source(parent) };
    for &child in tree.children(src_parent) {
        let src = tree.source(child);
        let starred = tree.is_starred(src) || tree.is_starred(child);
        let has_kids = tree.has_children(src);
        if !has_kids && !starred {
            continue;
        }
        // Cycle guard for mirrors whose source is already on the current ancestor path.
        let can_descend = !path_sources.contains(&src);
        let has_qualifying_children = can_descend && tree.children(src).iter().any(|&gc| is_qualifying(tree, gc));
        let is_expanded = has_qualifying_children && expanded.contains(&child);
        out.push(SidebarRow { id: child, depth, has_qualifying_children, expanded: is_expanded, starred });
        if is_expanded {
            path_sources.insert(src);
            collect_children(tree, child, depth + 1, expanded, path_sources, out);
            path_sources.remove(&src);
        }
    }
}

/// Persistent UI state for the outline sidebar owned by `PageHost`.
pub struct OutlineSidebar {
    expanded: HashSet<NodeId>,
    expanded_gen: u64,
    scroll: UniformListScrollHandle,
    resize: SidebarResize,
    last_revealed_zoom: NodeId,
    /// The page changed and its row has not been scrolled into view yet.
    follow_page: bool,
    cache: Option<SidebarCache>,
    drawer: Option<drawer::Drawer>,
}

impl Default for OutlineSidebar {
    fn default() -> Self {
        Self::new()
    }
}

impl OutlineSidebar {
    pub fn new() -> Self {
        Self {
            expanded: HashSet::new(),
            expanded_gen: 0,
            scroll: UniformListScrollHandle::new(),
            resize: SidebarResize::new(),
            last_revealed_zoom: ROOT,
            follow_page: false,
            cache: None,
            drawer: None,
        }
    }

    /// The sidebar list's scroll handle, e.g. for debug tooling that scrolls it.
    pub fn scroll_handle(&self) -> &UniformListScrollHandle {
        &self.scroll
    }

    pub fn is_expanded(&self, id: NodeId) -> bool {
        self.expanded.contains(&id)
    }

    pub fn toggle_expanded(&mut self, id: NodeId) {
        if !self.expanded.remove(&id) {
            self.expanded.insert(id);
        }
        self.expanded_gen = self.expanded_gen.wrapping_add(1);
    }

    /// Auto-expand ancestors of `zoom` in local state so navigating to a deep page reveals it.
    pub fn reveal_ancestors(&mut self, tree: &Tree, zoom: NodeId) {
        self.follow_page |= zoom != self.last_revealed_zoom;
        self.last_revealed_zoom = zoom;
        if zoom == ROOT || !tree.contains(zoom) {
            return;
        }
        let mut changed = false;
        for anc in tree.ancestors(zoom) {
            if self.expanded.insert(anc) {
                changed = true;
            }
        }
        if changed {
            self.expanded_gen = self.expanded_gen.wrapping_add(1);
        }
    }

    /// `zoom` was opened from a row of this list, which is already where the pointer is.
    pub(super) fn keep_place(&mut self, tree: &Tree, zoom: NodeId) {
        self.sync_revealed_zoom(tree, zoom);
        self.follow_page = false;
    }

    /// Bring the current page's row (or its nearest visible parent) into view once after the
    /// page changed. A row already in view doesn't move the list, and neither does a built-in page.
    fn follow_current_page(&mut self, trail: &PageTrail) {
        if trail.active_zoom.is_none() || !std::mem::take(&mut self.follow_page) {
            return;
        }
        if let Some(ix) = trail.current.or_else(|| trail.ancestors.last().copied()) {
            self.scroll.scroll_to_item(ix, ScrollStrategy::Nearest);
        }
    }

    pub fn sync_revealed_zoom(&mut self, tree: &Tree, zoom: NodeId) {
        if zoom != self.last_revealed_zoom {
            self.reveal_ancestors(tree, zoom);
        }
    }

    /// Open every Outline row that has rows under it (the sidebar's own state only).
    pub fn expand_all(&mut self, tree: &Tree) {
        fn walk(tree: &Tree, parent: NodeId, path_sources: &mut HashSet<NodeId>, out: &mut HashSet<NodeId>) {
            let src_parent = if parent == ROOT { ROOT } else { tree.source(parent) };
            for &child in tree.children(src_parent) {
                let src = tree.source(child);
                if path_sources.contains(&src) || !tree.children(src).iter().any(|&gc| is_qualifying(tree, gc)) {
                    continue;
                }
                out.insert(child);
                path_sources.insert(src);
                walk(tree, child, path_sources, out);
                path_sources.remove(&src);
            }
        }
        let mut all = HashSet::new();
        walk(tree, ROOT, &mut HashSet::new(), &mut all);
        if all != self.expanded {
            self.expanded = all;
            self.expanded_gen = self.expanded_gen.wrapping_add(1);
        }
    }

    /// Keep the current zoom revealed: a redraw of that same page must not
    /// reopen the ancestors the user just folded.
    pub(super) fn collapse_all(&mut self) {
        if !self.expanded.is_empty() {
            self.expanded.clear();
            self.expanded_gen = self.expanded_gen.wrapping_add(1);
        }
    }

    /// A workspace reset must also forget the previous navigation target.
    pub fn clear_expanded(&mut self) {
        self.collapse_all();
        self.last_revealed_zoom = ROOT;
        self.cache = None;
    }

    #[cfg(test)]
    fn ensure_items(
        &mut self,
        tree: &Tree,
        saved_searches: &[String],
        zoom: NodeId,
        active_query: &str,
        sections: Sections,
    ) -> Rc<Vec<SidebarItem>> {
        self.ensure_items_for(tree, saved_searches, Some(zoom), zoom, active_query, sections)
    }

    fn ensure_items_for(
        &mut self,
        tree: &Tree,
        saved_searches: &[String],
        active_zoom: Option<NodeId>,
        fallback_zoom: NodeId,
        active_query: &str,
        sections: Sections,
    ) -> Rc<Vec<SidebarItem>> {
        if let Some(zoom) = active_zoom {
            self.sync_revealed_zoom(tree, zoom);
        }
        let tree_id = tree.instance_id();
        let structure_rev = tree.structure_rev();
        let content_rev = tree.content_rev();
        let expanded_gen = self.expanded_gen;
        let trimmed_query = if active_zoom.is_some() { active_query.trim() } else { "" };

        if let Some(cache) = &mut self.cache {
            if cache.tree_id == tree_id
                && cache.structure_rev == structure_rev
                && cache.expanded_gen == expanded_gen
                && cache.sections == sections
                && cache.saved_searches.as_slice() == saved_searches
            {
                let reusable = cache.content_rev == content_rev
                    || tree.recent_records_since(cache.content_rev).is_some_and(|mut changed| {
                        changed.all(|id| {
                            // The key orders shortcuts. Moving a star without
                            // adding/removing it also moves its page index.
                            let key = tree.get(id).map(|node| &node.star).filter(|key| !key.is_empty());
                            key == cache.star_keys.get(&id)
                        })
                    });
                if reusable {
                    cache.content_rev = content_rev;
                    if cache.trail.active_zoom != active_zoom
                        || (active_zoom.is_none() && cache.trail.fallback_zoom != fallback_zoom)
                        || cache.trail.active_query != trimmed_query
                    {
                        cache.trail = cache.pages.trail_for(tree, active_zoom, fallback_zoom, trimmed_query);
                    }
                    return Rc::clone(&cache.items);
                }
            }
        }

        let starred: Vec<NodeId> = tree.starred().collect();
        let star_keys = starred.iter().map(|&id| (id, tree.node(id).star.clone())).collect();
        let outline = if sections.outline_collapsed { Vec::new() } else { visible_outline_rows(tree, &self.expanded) };

        let mut items = Vec::with_capacity(starred.len() + saved_searches.len() + outline.len() + 3);
        if !starred.is_empty() || !saved_searches.is_empty() {
            items.push(SidebarItem::SectionHeader(SidebarSection::Starred));
            if !sections.starred_collapsed {
                items.extend(starred.into_iter().map(SidebarItem::Starred));
                items.extend(saved_searches.iter().cloned().map(SidebarItem::SavedSearch));
            }
        }
        items.push(SidebarItem::SectionHeader(SidebarSection::Outline));
        if !sections.outline_collapsed {
            items.push(SidebarItem::Home);
            items.extend(outline.into_iter().map(SidebarItem::Outline));
        }

        let pages = PageIndex::new(tree, &items);
        let trail = pages.trail_for(tree, active_zoom, fallback_zoom, trimmed_query);
        let rc = Rc::new(items);
        self.cache = Some(SidebarCache {
            tree_id,
            structure_rev,
            content_rev,
            expanded_gen,
            sections,
            star_keys,
            saved_searches: saved_searches.to_vec(),
            items: Rc::clone(&rc),
            pages,
            trail,
        });
        rc
    }

    pub fn is_resizing(&self) -> bool {
        self.resize.is_active()
    }

    pub fn begin_resize(&mut self, start_x: f32, start_width_px: f32) {
        self.resize.begin(start_x, start_width_px);
    }

    pub fn update_resize(&mut self, cur_x: f32, ui_scale: f32, window_width: f32) -> Option<f32> {
        self.resize.update(cur_x, ui_scale, window_width)
    }

    pub fn finish_resize(&mut self, ui_scale: f32) -> Option<u16> {
        self.resize.finish(ui_scale)
    }

    pub fn cancel_resize(&mut self) {
        self.resize.cancel();
    }

    pub fn current_width(&self, cfg: &AppConfig, ui_scale: f32, window_width: f32) -> f32 {
        self.resize.live_width(ui_scale, window_width).unwrap_or_else(|| cfg.effective_sidebar_width(ui_scale, window_width))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render(
        &mut self,
        top_bar: AnyElement,
        session: &gpui::Entity<DocumentSession>,
        config: &gpui::Entity<crate::services::config_store::ConfigStore>,
        updater: Option<&gpui::Entity<UpdateService>>,
        active_zoom: Option<NodeId>,
        fallback_zoom: NodeId,
        active_query: &str,
        active_dock: Option<DockIntent>,
        drawer_motion: Option<(f32, bool)>,
        modal_open: bool,
        window: &mut Window,
        cx: &mut Context<PageHost>,
    ) -> AnyElement {
        let theme = cx.theme();
        let k = theme.ui_scale;
        let viewport = window.viewport_size();
        let win_w = f32::from(viewport.width);
        let win_h = f32::from(viewport.height);
        let overlay = flowie_ui::config::sidebar_drawer_width(k, win_w);
        let closing_drawer = drawer_motion.is_some_and(|(_, closing)| closing);
        let cfg = config.read(cx).config();
        let width_px = overlay.unwrap_or_else(|| self.current_width(cfg, k, win_w));
        let sections = Sections::from_config(cfg);
        let dock = build_dock_chrome(width_px, win_h, k, active_dock, cfg, updater, cx);
        let search_shortcut = crate::actions::keymap::shortcut_text("jump", cfg);
        let items = {
            let sess = session.read(cx);
            self.ensure_items_for(&sess.ws.tree, &sess.saved_searches, active_zoom, fallback_zoom, active_query, sections)
        };
        let trail = Rc::clone(&self.cache.as_ref().expect("ensure_items populates the sidebar cache").trail);
        if overlay.is_none() {
            self.follow_current_page(&trail);
        }
        let cursor =
            overlay.filter(|_| !closing_drawer).and_then(|_| self.prepare_drawer(&items, trail.cursor, config, modal_open, window, cx));

        let chrome = SidebarChrome {
            search_label: t!("sidebar.search_and_jump"),
            search_shortcut,
            show_landscape: dock.show_landscape,
            settings_label: dock.settings_label,
            settings_shortcut: dock.settings_shortcut,
            trash_label: dock.trash_label,
            trash_shortcut: dock.trash_shortcut,
            today_label: dock.today_label,
            today_shortcut: dock.today_shortcut,
            commands_label: dock.commands_label,
            commands_shortcut: dock.commands_shortcut,
            update: dock.update,
        };

        let item_count = items.len();
        let rows_items = Rc::clone(&items);
        let session_handle = session.clone();
        let intent_items = items;
        let config_handle = config.clone();
        let host = cx.weak_entity();

        let create_host = host.clone();
        let panel = SidebarRail::for_theme(width_px, theme)
            .panel_with_page_creation(
                &self.scroll,
                item_count,
                chrome,
                active_dock,
                theme,
                Some(Rc::new(move |window, cx| {
                    let _ = create_host.update(cx, |host, cx| {
                        host.dismiss_sidebar_drawer(window, cx);
                        cx.emit(PageEvent::OpenPalette(PaletteRequest::NewPage));
                    });
                })),
                move |range, cx| {
                    let sess = session_handle.read(cx);
                    range.map(|ix| project_row(&rows_items, ix, sections, &trail, cursor, |id| sess.node_label(id))).collect::<Vec<_>>()
                },
                move |intent, window, cx| match intent {
                    RailIntent::Group(ix, GroupIntent::ToggleGroup) => {
                        if let Some(SidebarItem::SectionHeader(section)) = intent_items.get(ix) {
                            let starred = *section == SidebarSection::Starred;
                            config_handle.update(cx, |store, cx| store.toggle_sidebar_section(starred, cx));
                        }
                    }
                    RailIntent::Group(_, GroupIntent::ExpandAll(expand)) => {
                        let _ = host.update(cx, |host, cx| host.set_sidebar_expanded_all(expand, cx));
                    }
                    RailIntent::Page(ix, page_intent) => match intent_items.get(ix) {
                        Some(SidebarItem::SavedSearch(query)) => {
                            if page_intent == PageIntent::Open {
                                let query = query.clone();
                                let _ = host.update(cx, |host, cx| host.run_saved_search(query, window, cx));
                            }
                        }
                        other => {
                            let page = match other {
                                Some(SidebarItem::Home) => ROOT,
                                Some(SidebarItem::Starred(id)) => *id,
                                Some(SidebarItem::Outline(row)) => row.id,
                                _ => return,
                            };
                            let _ = host.update(cx, |host, cx| match page_intent {
                                PageIntent::Toggle => host.toggle_sidebar_node(page, cx),
                                PageIntent::Open => host.open_sidebar_page(page, window, cx),
                            });
                        }
                    },
                    RailIntent::OpenSearch => {
                        let _ = host.update(cx, |host, cx| {
                            host.dismiss_sidebar_drawer(window, cx);
                            cx.emit(PageEvent::OpenPalette(PaletteRequest::Jump));
                        });
                    }
                    RailIntent::Dock(dock_intent) => {
                        let _ = host.update(cx, |host, cx| {
                            host.handle_dock_intent(dock_intent, window, cx);
                        });
                    }
                },
            )
            .into_any_element();

        let column = div()
            .flex_none()
            .w(px(width_px.max(0.)))
            .h_full()
            .flex()
            .flex_col()
            .bg(theme.colors.sidebar_bg)
            .child(top_bar)
            .child(div().flex_1().min_h_0().w_full().child(panel))
            .into_any_element();

        let drawer_progress = drawer_motion.map_or(1.0, |(p, _)| p);
        if closing_drawer && overlay.is_some() {
            SidebarDrawer::new(theme).with_progress(drawer_progress, width_px).wrap_closing(column).into_any_element()
        } else if let Some(drawer) = self.drawer.as_ref() {
            drawer.wrap(column, drawer_progress, width_px, theme, cx)
        } else {
            column
        }
    }

    pub fn render_resize_handle(
        &self,
        config: &gpui::Entity<crate::services::config_store::ConfigStore>,
        window: &Window,
        cx: &mut Context<PageHost>,
    ) -> AnyElement {
        let theme = cx.theme();
        let win_w = f32::from(window.viewport_size().width);
        let width_px = self.current_width(config.read(cx).config(), theme.ui_scale, win_w);
        let host = cx.weak_entity();
        SidebarRail::new(width_px, theme.ui_scale)
            .resize_handle(self.is_resizing(), theme, move |intent, _window, cx| {
                let _ = host.update(cx, |host, cx| match intent {
                    ResizeIntent::Reset => host.reset_sidebar_width(cx),
                    ResizeIntent::Begin { start_x, width_px } => host.start_sidebar_resize(start_x, width_px, cx),
                });
            })
            .into_any_element()
    }
}

pub(crate) fn build_dock_chrome(
    width_px: f32,
    win_h: f32,
    ui_scale: f32,
    active: Option<DockIntent>,
    cfg: &AppConfig,
    updater: Option<&gpui::Entity<UpdateService>>,
    cx: &gpui::App,
) -> SidebarDockChrome {
    let settings_shortcut = crate::actions::keymap::shortcut_text("settings", cfg);
    let trash_shortcut = crate::actions::keymap::shortcut_text("trash", cfg);
    let today_shortcut = crate::actions::keymap::shortcut_text("today", cfg);
    let commands_shortcut = crate::actions::keymap::shortcut_text("command-palette", cfg);
    let update = platform::host(cx)
        .capabilities()
        .supports_updates()
        .then(|| updater.and_then(|u| project_dock_update(&u.read(cx).state, &cfg.skipped_update_version)))
        .flatten();
    SidebarDockChrome {
        show_landscape: cfg.sidebar_landscape
            && landscape_visible(width_px, (win_h - flowie_ui::components::page_chrome::chrome_height(ui_scale)).max(0.), ui_scale),
        active,
        settings_label: t!("sidebar.dock_settings"),
        settings_shortcut,
        trash_label: t!("sidebar.dock_trash"),
        trash_shortcut,
        today_label: t!("sidebar.dock_today"),
        today_shortcut,
        commands_label: t!("sidebar.dock_commands"),
        commands_shortcut,
        update,
    }
}

fn project_dock_update(state: &UpdateState, skipped_version: &str) -> Option<DockUpdate> {
    match state {
        UpdateState::Available { release, .. } if release.version != skipped_version => Some(DockUpdate {
            kind: DockUpdateKind::Available,
            badge: Some(release.version.clone().into()),
            tooltip: t!("sidebar.dock_update_available", version = release.version.as_str()).into(),
        }),
        UpdateState::Downloading { downloaded, total, .. } => {
            let percent = total.filter(|&tot| tot > 0).map(|tot| (downloaded * 100 / tot).min(100));
            let (badge, tooltip): (Option<SharedString>, SharedString) = match percent {
                Some(pct) => (Some(format!("{pct}%").into()), t!("settings.about.updates.downloading", percent = pct).into()),
                None => (None, t!("sidebar.dock_update_downloading").into()),
            };
            Some(DockUpdate { kind: DockUpdateKind::Downloading, badge, tooltip })
        }
        UpdateState::Installing { .. } => {
            Some(DockUpdate { kind: DockUpdateKind::Installing, badge: None, tooltip: t!("update_dialog.installing").into() })
        }
        UpdateState::Failed { release: Some(release), .. } => Some(DockUpdate {
            kind: DockUpdateKind::Failed,
            badge: Some(release.version.clone().into()),
            tooltip: t!("sidebar.dock_update_failed", version = release.version.as_str()).into(),
        }),
        _ => None,
    }
}

fn project_row(
    items: &[SidebarItem],
    ix: usize,
    sections: Sections,
    trail: &PageTrail,
    cursor: Option<usize>,
    mut label_of: impl FnMut(NodeId) -> String,
) -> RailRow {
    let cursor = cursor == Some(ix);
    let (key, label, marker) = match &items[ix] {
        SidebarItem::SectionHeader(section) => {
            let (id, title) = match section {
                SidebarSection::Starred => ("outline-sidebar-starred-title", t!("sidebar.starred")),
                SidebarSection::Outline => ("outline-sidebar-outline-title", t!("sidebar.outline")),
            };
            return RailRow::Group(RailGroup {
                id,
                title,
                collapsed: sections.collapsed(*section),
                has_actions: *section == SidebarSection::Outline,
                cursor,
            });
        }
        SidebarItem::Home => ("sidebar-home".into(), t!("common.home").to_string(), RailMarker::Home),
        SidebarItem::Starred(id) => (page_key(*b"star", *id), label_of(*id), RailMarker::Favourite),
        SidebarItem::SavedSearch(query) => (saved_search_key(query), query.clone(), RailMarker::SavedSearch),
        SidebarItem::Outline(row) => {
            // Use projection neighbours, not the source tree's order.
            let next_depth = match items.get(ix + 1) {
                Some(SidebarItem::Outline(next)) => next.depth,
                _ => 0,
            };
            let branch = Branch {
                depth: row.depth,
                next_depth,
                expandable: row.has_qualifying_children,
                expanded: row.expanded,
                starred: row.starred,
            };
            (page_key(*b"tree", row.id), label_of(row.id), RailMarker::Tree(branch))
        }
    };
    RailRow::Page(RailPage {
        key,
        position: ix,
        label,
        marker,
        current: trail.current == Some(ix),
        ancestor: trail.ancestors.binary_search(&ix).is_ok(),
        cursor,
    })
}

// Keep the entire identity, not a hash of the text or the visible offset.
// A favourite and its tree occurrence are independent input targets.
fn page_key(namespace: [u8; 4], id: NodeId) -> ElementId {
    let mut key = [0u8; 20];
    key[..4].copy_from_slice(&namespace);
    key[4..].copy_from_slice(&id.0.to_le_bytes());
    key.into()
}

fn saved_search_key(query: &str) -> ElementId {
    ElementId::Name(SharedString::from(format!("saved-search:{query}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::page::PageRoute;

    #[test]
    fn sidebar_target_identity_keeps_the_role_and_high_bits() {
        let a = NodeId(5);
        let b = NodeId((1_u128 << 120) | 5);
        assert_ne!(page_key(*b"tree", a), page_key(*b"tree", b));
        assert_ne!(page_key(*b"tree", a), page_key(*b"star", a));
    }

    #[gpui::test]
    fn the_landscape_can_be_turned_off(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| {
            platform::install_platform(platform::create_host(), cx);
            let shown = |cfg: &AppConfig| build_dock_chrome(240., 900., 1., None, cfg, None, cx).show_landscape;
            let mut cfg = AppConfig::default();
            assert!(shown(&cfg));
            cfg.sidebar_landscape = false;
            assert!(!shown(&cfg));
        });
    }

    #[test]
    fn only_one_tab_follows_the_page_between_outline_and_shortcuts() {
        let mut tree = Tree::new();
        let project = tree.create_at(ROOT, 0, "Project");
        let sub = tree.create_at(project, 0, "Tasks");
        tree.create_at(sub, 0, "Leaf");
        tree.set_star(sub, "Tasks".into());
        let mut sidebar = OutlineSidebar::new();
        let items = sidebar.ensure_items(&tree, &[], sub, "", Sections::default());
        let trail = Rc::clone(&sidebar.cache.as_ref().unwrap().trail);
        assert!(matches!(&items[trail.current.unwrap()], SidebarItem::Outline(row) if row.id == sub));
        assert!(matches!(&items[trail.ancestors[0]], SidebarItem::Outline(row) if row.id == project));
        assert_eq!(trail.current, Some(trail.cursor));

        tree.set_text(project, "Renamed");
        let same = sidebar.ensure_items(&tree, &[], sub, "", Sections::default());
        assert!(Rc::ptr_eq(&items, &same));
        assert!(Rc::ptr_eq(&trail, &sidebar.cache.as_ref().unwrap().trail));

        // Moving to another visible page updates only the trail.
        let same = sidebar.ensure_items(&tree, &[], ROOT, "", Sections::default());
        assert!(Rc::ptr_eq(&items, &same));
        let current = sidebar.cache.as_ref().unwrap().trail.current.unwrap();
        assert_eq!(same[current], SidebarItem::Home);

        let folded = sidebar.ensure_items(&tree, &[], sub, "", Sections { outline_collapsed: true, ..Sections::default() });
        let current = sidebar.cache.as_ref().unwrap().trail.current.unwrap();
        assert_eq!(folded[current], SidebarItem::Starred(sub));
    }

    #[test]
    fn reordering_shortcuts_moves_the_only_tab_without_changing_membership() {
        let mut tree = Tree::new();
        let a = tree.create_at(ROOT, 0, "A");
        let b = tree.create_at(ROOT, 1, "B");
        tree.set_star(a, "a".into());
        tree.set_star(b, "b".into());
        let mut sidebar = OutlineSidebar::new();
        let folded = Sections { outline_collapsed: true, ..Sections::default() };
        let items = sidebar.ensure_items(&tree, &[], a, "", folded);
        assert_eq!(items[1], SidebarItem::Starred(a));
        assert_eq!(sidebar.cache.as_ref().unwrap().trail.current, Some(1));
        tree.set_text(a, "Renamed");
        assert!(Rc::ptr_eq(&items, &sidebar.ensure_items(&tree, &[], a, "", folded)));
        tree.set_star(a, "c".into());
        let sorted = sidebar.ensure_items(&tree, &[], a, "", folded);
        assert_eq!(sorted[1], SidebarItem::Starred(b));
        assert_eq!(sorted[2], SidebarItem::Starred(a));
        assert_eq!(sidebar.cache.as_ref().unwrap().trail.current, Some(2));
    }

    #[test]
    fn a_mirror_before_the_real_page_does_not_steal_its_bookmark() {
        let mut tree = Tree::new();
        let source = tree.create_at(ROOT, 0, "Source");
        let child = tree.create_at(source, 0, "Child");
        tree.create_at(child, 0, "Task");
        let mirror = tree.create_mirror(source, ROOT, 0).unwrap();
        let mut sidebar = OutlineSidebar::new();
        sidebar.expand_all(&tree);
        let items = sidebar.ensure_items(&tree, &[], child, "", Sections::default());
        let trail = &sidebar.cache.as_ref().unwrap().trail;
        assert!(matches!(&items[trail.ancestors[0]], SidebarItem::Outline(row) if row.id == source));
        assert_ne!(source, mirror);
        sidebar.toggle_expanded(source);
        let projected = sidebar.ensure_items(&tree, &[], child, "", Sections::default());
        let trail = &sidebar.cache.as_ref().unwrap().trail;
        assert!(matches!(&projected[trail.ancestors[0]], SidebarItem::Outline(row) if row.id == mirror));
    }

    #[test]
    fn lists_only_children_or_starred_in_home_order_with_one_level_expanded_by_default() {
        let mut tree = Tree::new();
        let project = tree.create_at(ROOT, 0, "Project");
        let tasks = tree.create_at(project, 0, "Tasks");
        let _task_leaf = tree.create_at(tasks, 0, "Leaf task");
        let _plain_child = tree.create_at(project, 1, "Plain child");
        let _plain_top = tree.create_at(ROOT, 1, "Plain top bullet");
        let starred_leaf = tree.create_at(ROOT, 2, "Starred leaf");
        tree.set_star(starred_leaf, "Starred leaf".into());

        // Collapse `project` in the outline itself to confirm sidebar ignores `node.collapsed`.
        tree.set_collapsed(project, true);

        // Default: expanded set is empty -> direct qualifying children of ROOT are visible.
        let mut expanded = HashSet::new();
        let rows = visible_outline_rows(&tree, &expanded);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0], SidebarRow { id: project, depth: 0, has_qualifying_children: true, expanded: false, starred: false });
        assert_eq!(rows[1], SidebarRow { id: starred_leaf, depth: 0, has_qualifying_children: false, expanded: false, starred: true });

        // Expanding `project` in local state reveals `tasks` (which has a child) and omits `plain_child`.
        expanded.insert(project);
        let rows = visible_outline_rows(&tree, &expanded);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].id, project);
        assert!(rows[0].expanded);
        assert_eq!(rows[1], SidebarRow { id: tasks, depth: 1, has_qualifying_children: false, expanded: false, starred: false });
        assert_eq!(rows[2].id, starred_leaf);

        // Outline's own `node.collapsed` stays completely untouched.
        assert!(tree.node(project).collapsed);
    }

    #[test]
    fn auto_expand_ancestors_reveals_deep_page_without_mutating_tree() {
        let mut tree = Tree::new();
        let a = tree.create_at(ROOT, 0, "A");
        let b = tree.create_at(a, 0, "B");
        let c = tree.create_at(b, 0, "C");
        let _leaf = tree.create_at(c, 0, "Leaf");
        tree.set_collapsed(a, true);
        tree.set_collapsed(b, true);
        let rev_before = tree.revision();

        let mut sidebar = OutlineSidebar::new();
        sidebar.reveal_ancestors(&tree, c);

        let rows = visible_outline_rows(&tree, &sidebar.expanded);
        let ids: Vec<NodeId> = rows.iter().map(|r| r.id).collect();
        assert_eq!(ids, vec![a, b, c]);
        assert_eq!(rows[0].depth, 0);
        assert_eq!(rows[1].depth, 1);
        assert_eq!(rows[2].depth, 2);
        assert_eq!(tree.revision(), rev_before);
        assert!(tree.node(a).collapsed);
        assert!(tree.node(b).collapsed);
    }

    #[test]
    fn mirror_qualifies_when_source_has_children_or_is_starred() {
        let mut tree = Tree::new();
        let src = tree.create_at(ROOT, 0, "Source");
        let sub = tree.create_at(src, 0, "Sub");
        let _sub_leaf = tree.create_at(sub, 0, "Sub leaf");
        let mirror = tree.create_mirror(src, ROOT, 1).expect("mirror created");

        let mut expanded = HashSet::new();
        let rows = visible_outline_rows(&tree, &expanded);
        assert_eq!(rows.iter().map(|r| r.id).collect::<Vec<_>>(), vec![src, mirror]);
        assert!(rows[1].has_qualifying_children);

        expanded.insert(mirror);
        let rows = visible_outline_rows(&tree, &expanded);
        assert_eq!(rows.iter().map(|r| r.id).collect::<Vec<_>>(), vec![src, mirror, sub]);
    }

    #[test]
    fn sidebar_cache_reuses_items_across_typing_and_invalidates_on_star_or_structure() {
        let mut tree = Tree::new();
        let a = tree.create_at(ROOT, 0, "Project A");
        let _child = tree.create_at(a, 0, "Task 1");
        let b = tree.create_at(ROOT, 1, "Leaf B");

        let mut sidebar = OutlineSidebar::new();
        let first = sidebar.ensure_items(&tree, &[], ROOT, "", Sections::default());
        assert_eq!(first.len(), 3); // Outline header + Home + Project A

        // Typing into a node changes content_rev without changing star membership -> reuses Rc.
        tree.set_text(a, "Project A renamed");
        let second = sidebar.ensure_items(&tree, &[], ROOT, "", Sections::default());
        assert!(Rc::ptr_eq(&first, &second));

        // Starring Leaf B changes star membership -> rebuilds cache with Starred section + Leaf B.
        tree.set_star(b, "Leaf B".into());
        let third = sidebar.ensure_items(&tree, &[], ROOT, "", Sections::default());
        assert!(!Rc::ptr_eq(&second, &third));
        assert_eq!(third.len(), 6); // Starred header + Leaf B + Outline header + Home + Project A + Leaf B

        // Adding a saved search invalidates the cache and appends it under Starred.
        let saved = vec!["#design".to_string()];
        let fourth = sidebar.ensure_items(&tree, &saved, ROOT, "", Sections::default());
        assert!(!Rc::ptr_eq(&third, &fourth));
        assert_eq!(fourth.len(), 7);
        assert_eq!(fourth[2], SidebarItem::SavedSearch("#design".into()));

        // Running that saved search on Home moves the active tab onto it without rebuilding items.
        let fifth = sidebar.ensure_items(&tree, &saved, ROOT, "#design", Sections::default());
        assert!(Rc::ptr_eq(&fourth, &fifth));
        assert_eq!(sidebar.cache.as_ref().unwrap().trail.current, Some(2));
    }

    #[test]
    fn expand_all_opens_every_level_and_collapse_all_closes_them_without_touching_the_outline() {
        let mut tree = Tree::new();
        let a = tree.create_at(ROOT, 0, "A");
        let b = tree.create_at(a, 0, "B");
        let c = tree.create_at(b, 0, "C");
        let _leaf = tree.create_at(c, 0, "leaf");
        let mirror = tree.create_mirror(b, ROOT, 1).unwrap();
        tree.set_collapsed(a, true);

        let mut sidebar = OutlineSidebar::new();
        sidebar.expand_all(&tree);
        let rows = visible_outline_rows(&tree, &sidebar.expanded);
        let ids: Vec<NodeId> = rows.iter().map(|r| r.id).collect();
        assert_eq!(ids, vec![a, b, c, mirror, c], "every level shows, through mirrors too");
        assert!(rows.iter().all(|r| r.expanded == r.has_qualifying_children), "{rows:?}");

        sidebar.collapse_all();
        let rows = visible_outline_rows(&tree, &sidebar.expanded);
        assert_eq!(rows.iter().map(|r| r.id).collect::<Vec<_>>(), vec![a, mirror]);
        assert!(tree.node(a).collapsed && !tree.node(b).collapsed, "the outline's own folds stay as they were");
    }

    #[test]
    fn collapse_all_survives_redraw_but_navigation_and_workspace_reset_reveal_again() {
        let mut tree = Tree::new();
        let a = tree.create_at(ROOT, 0, "Tutorial");
        let b = tree.create_at(a, 0, "Labs");
        let c = tree.create_at(b, 0, "Lab 1");
        tree.create_at(c, 0, "leaf");
        let rev = tree.revision();
        let mut sidebar = OutlineSidebar::new();
        let rows = |sidebar: &mut OutlineSidebar, zoom| {
            sidebar
                .ensure_items(&tree, &[], zoom, "", Sections::default())
                .iter()
                .filter_map(|item| match item {
                    SidebarItem::Outline(row) => Some(row.id),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };

        assert_eq!(rows(&mut sidebar, c), [a, b, c]);
        sidebar.collapse_all();
        assert_eq!(rows(&mut sidebar, c), [a]);
        assert_eq!(rows(&mut sidebar, c), [a]);
        assert_eq!(rows(&mut sidebar, b), [a, b]);

        sidebar.clear_expanded();
        assert!(sidebar.cache.is_none());
        assert_eq!(rows(&mut sidebar, b), [a, b], "a new workspace can reuse the same page ID");
        assert_eq!(tree.revision(), rev);
    }

    #[test]
    fn each_section_folds_on_its_own() {
        let mut tree = Tree::new();
        let page = tree.create_at(ROOT, 0, "Page");
        tree.create_at(page, 0, "child");
        tree.set_star(page, "Page".into());
        let mut sidebar = OutlineSidebar::new();
        let saved = vec!["is:todo".to_string()];
        let kinds = |sidebar: &mut OutlineSidebar, sections: Sections| -> Vec<&'static str> {
            sidebar
                .ensure_items(&tree, &saved, ROOT, "", sections)
                .iter()
                .map(|item| match item {
                    SidebarItem::SectionHeader(SidebarSection::Starred) => "starred:",
                    SidebarItem::SectionHeader(SidebarSection::Outline) => "outline:",
                    SidebarItem::Starred(_) => "star",
                    SidebarItem::SavedSearch(_) => "saved",
                    SidebarItem::Home => "home",
                    SidebarItem::Outline(_) => "row",
                })
                .collect()
        };
        assert_eq!(kinds(&mut sidebar, Sections::default()), ["starred:", "star", "saved", "outline:", "home", "row"]);
        let starred = Sections { starred_collapsed: true, ..Sections::default() };
        assert_eq!(kinds(&mut sidebar, starred), ["starred:", "outline:", "home", "row"]);
        let outline = Sections { outline_collapsed: true, ..Sections::default() };
        assert_eq!(kinds(&mut sidebar, outline), ["starred:", "star", "saved", "outline:"]);
        let both = Sections { starred_collapsed: true, outline_collapsed: true };
        assert_eq!(kinds(&mut sidebar, both), ["starred:", "outline:"]);
    }

    #[test]
    fn projection_maps_items_neighbours_and_row_metrics_to_ui_rows() {
        use flowie_ui::ui::theme::{ThemeOptions, ThemeRegistry, UI_SIZES};

        for ui_size in UI_SIZES {
            let theme = ThemeRegistry::builtin().resolve(&ThemeOptions { ui_size, ..Default::default() });
            assert_eq!(SidebarRail::item_height(theme), drawer::item_height(theme));
        }

        let mut tree = Tree::new();
        let project = tree.create_at(ROOT, 0, "Project");
        let sub = tree.create_at(project, 0, "Tasks");
        tree.create_at(sub, 0, "Leaf");
        tree.set_star(sub, "Tasks".into());

        let mut sidebar = OutlineSidebar::new();
        let sections = Sections::default();
        let items = sidebar.ensure_items(&tree, &[], sub, "", sections);
        let trail = Rc::clone(&sidebar.cache.as_ref().unwrap().trail);
        let rows: Vec<RailRow> =
            (0..items.len()).map(|ix| project_row(&items, ix, sections, &trail, Some(4), |id| tree.node(id).text.clone())).collect();

        assert_eq!(
            rows[0],
            RailRow::Group(RailGroup {
                id: "outline-sidebar-starred-title",
                title: t!("sidebar.starred"),
                collapsed: false,
                has_actions: false,
                cursor: false,
            })
        );
        assert_eq!(
            rows[1],
            RailRow::Page(RailPage {
                key: page_key(*b"star", sub),
                position: 1,
                label: "Tasks".into(),
                marker: RailMarker::Favourite,
                current: false,
                ancestor: false,
                cursor: false,
            })
        );
        assert_eq!(
            rows[2],
            RailRow::Group(RailGroup {
                id: "outline-sidebar-outline-title",
                title: t!("sidebar.outline"),
                collapsed: false,
                has_actions: true,
                cursor: false,
            })
        );
        assert_eq!(
            rows[3],
            RailRow::Page(RailPage {
                key: "sidebar-home".into(),
                position: 3,
                label: t!("common.home").to_string(),
                marker: RailMarker::Home,
                current: false,
                ancestor: false,
                cursor: false,
            })
        );
        assert_eq!(
            rows[4],
            RailRow::Page(RailPage {
                key: page_key(*b"tree", project),
                position: 4,
                label: "Project".into(),
                marker: RailMarker::Tree(Branch { depth: 0, next_depth: 1, expandable: true, expanded: true, starred: false }),
                current: false,
                ancestor: true,
                cursor: true,
            })
        );
        assert_eq!(
            rows[5],
            RailRow::Page(RailPage {
                key: page_key(*b"tree", sub),
                position: 5,
                label: "Tasks".into(),
                marker: RailMarker::Tree(Branch { depth: 1, next_depth: 0, expandable: false, expanded: false, starred: true }),
                current: true,
                ancestor: false,
                cursor: false,
            })
        );
    }

    #[cfg(not(target_family = "wasm"))]
    #[gpui::test]
    fn main_app_sidebar_routes_panel_intents_resize_and_drawer_keys_end_to_end(cx: &mut gpui::TestAppContext) {
        use std::{collections::HashMap, path::PathBuf};

        use crate::services::config_store::ConfigStore;
        use crate::services::file_service::FileService;
        use flowie_doc::Workspace;
        use flowie_ui::platform;
        use flowie_ui::ui::theme::{Theme, ThemeRegistry};
        use gpui::{point, px, size, Modifiers, MouseButton, MouseDownEvent};

        cx.update(|cx| {
            platform::install_platform(platform::create_host(), cx);
            ThemeRegistry::with_custom(&[]).install(cx);
        });

        let mut tree = Tree::new();
        let project = tree.create_at(ROOT, 0, "Project");
        let tasks = tree.create_at(project, 0, "Tasks");
        tree.create_at(tasks, 0, "First task");
        tree.set_star(tasks, "Tasks".into());

        let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
        let mut cfg = AppConfig::default();
        cfg.fonts.ui_size = 13;
        cfg.sidebar_open = true;
        let config = cx.new(|_| ConfigStore::new(cfg));
        let (_tx, rx) = futures::channel::mpsc::unbounded();
        let files = cx.new(|cx| FileService::new(PathBuf::new(), None, config.clone(), rx, cx));

        let (host, vcx) =
            cx.add_window_view(|_, cx| PageHost::new(session.clone(), config.clone(), files, ROOT, HashMap::new(), false, None, cx));
        vcx.simulate_resize(size(px(1200.), px(720.)));
        vcx.update(|window, cx| window.draw(cx).clear(cx));

        let item_h = f32::from(SidebarRail::item_height(Theme::light()));
        let top_h = flowie_ui::components::page_chrome::CHROME_H_BASE;
        let list_top = top_h + f32::from(SidebarRail::search_box_outer_height(Theme::light())) + 4.;
        // Visible items at ROOT: 0=Starred header, 1=Starred(tasks), 2=Outline header, 3=Home, 4=Outline(project).
        // Click Starred header to fold Starred section in ConfigStore.
        vcx.simulate_click(point(px(60.), px(list_top + item_h * 0.5)), Modifiers::default());
        vcx.run_until_parked();
        assert!(config.read_with(vcx, |s, _| s.config().sidebar_starred_collapsed));
        vcx.update(|window, cx| window.draw(cx).clear(cx));

        // Now: 0=Starred header (folded), 1=Outline header, 2=Home, 3=Outline(project).
        // Click chevron on Outline(project) at row 3 to expand, then click row 4 (`Tasks`) to open page.
        vcx.simulate_click(point(px(24.), px(list_top + item_h * 3.5)), Modifiers::default());
        vcx.run_until_parked();
        host.read_with(vcx, |h, _| assert!(h.sidebar.is_expanded(project)));
        vcx.update(|window, cx| window.draw(cx).clear(cx));

        vcx.simulate_click(point(px(90.), px(list_top + item_h * 4.5)), Modifiers::default());
        vcx.run_until_parked();
        host.read_with(vcx, |h, cx| assert_eq!(h.current_zoom(cx), tasks));

        // Unfold Starred, add a saved search, and click it in the sidebar -> jumps to ROOT and filters whole library.
        config.update(vcx, |store, cx| store.toggle_sidebar_section(true, cx));
        session.update(vcx, |s, cx| s.toggle_saved_search("First", "", cx));
        vcx.update(|window, cx| window.draw(cx).clear(cx));
        // Visible items: 0=Starred header, 1=Starred(tasks), 2=SavedSearch("First"), ...
        vcx.simulate_click(point(px(90.), px(list_top + item_h * 2.5)), Modifiers::default());
        vcx.run_until_parked();
        host.read_with(vcx, |h, cx| {
            assert_eq!(h.current_zoom(cx), ROOT, "saved search must run on the whole library (ROOT)");
            assert_eq!(h.node_page.read(cx).model.query, "First");
        });
        // Re-zoom into tasks for the resize + drawer checks below.
        host.update_in(vcx, |h, window, cx| {
            h.node_page.update(cx, |np, cx| np.set_query(String::new(), cx));
            h.navigate(PageRoute::Node(tasks), Some(window), cx);
        });
        session.update(vcx, |s, cx| s.toggle_saved_search("First", "", cx));
        vcx.update(|window, cx| window.draw(cx).clear(cx));

        // Drag `#outline-sidebar-resize` from 240px to 310px, then double-click to reset to 0 (default).
        vcx.update(|window, cx| window.draw(cx).clear(cx));
        vcx.simulate_mouse_down(point(px(240.), px(200.)), MouseButton::Left, Modifiers::default());
        vcx.simulate_mouse_move(point(px(310.), px(200.)), MouseButton::Left, Modifiers::default());
        vcx.simulate_mouse_up(point(px(310.), px(200.)), MouseButton::Left, Modifiers::default());
        vcx.run_until_parked();
        assert_eq!(config.read_with(vcx, |s, _| s.config().sidebar_width), 310);

        vcx.update(|window, cx| window.draw(cx).clear(cx));
        vcx.simulate_event(MouseDownEvent {
            position: point(px(310.), px(200.)),
            button: MouseButton::Left,
            modifiers: Modifiers::default(),
            click_count: 2,
            first_mouse: false,
        });
        vcx.run_until_parked();
        assert_eq!(config.read_with(vcx, |s, _| s.config().sidebar_width), 0);

        // Shrink viewport into compact drawer mode: focus transfers to drawer and Escape dismisses it.
        vcx.simulate_resize(size(px(420.), px(720.)));
        vcx.update(|window, cx| window.draw(cx).clear(cx));
        vcx.simulate_keystrokes("up enter");
        vcx.run_until_parked();
        host.read_with(vcx, |h, cx| assert_eq!(h.current_zoom(cx), project));
        assert!(!config.read_with(vcx, |s, _| s.config().sidebar_open), "opening a page from the drawer closes it");
    }

    #[test]
    fn dock_update_projection_tracks_updater_states_and_respects_skipped_version() {
        use crate::services::updater::UpdateRelease;

        let rel = UpdateRelease {
            version: "1.3.0".into(),
            tag: "v1.3.0".into(),
            date: "2026-12-14".into(),
            prerelease: false,
            url: "https://flowie.org/changelog/#v1.3.0".into(),
            notes_en: "### Added\n- Dock update indicator".into(),
            notes_zh: "### 新增\n- 工具坞更新提示".into(),
            history: Vec::new(),
            asset: None,
        };

        assert_eq!(project_dock_update(&UpdateState::Idle, ""), None);
        assert_eq!(project_dock_update(&UpdateState::Checking, ""), None);
        assert_eq!(project_dock_update(&UpdateState::UpToDate { checked_manually: true }, ""), None);
        assert_eq!(project_dock_update(&UpdateState::Failed { message: "offline".into(), release: None }, ""), None);

        let avail = project_dock_update(&UpdateState::Available { release: rel.clone(), manual: false }, "").unwrap();
        assert_eq!(avail.kind, DockUpdateKind::Available);
        assert_eq!(avail.badge.as_deref(), Some("1.3.0"));
        assert!(avail.tooltip.contains("1.3.0"));

        // Skipped version stays hidden in the dock.
        assert_eq!(project_dock_update(&UpdateState::Available { release: rel.clone(), manual: false }, "1.3.0"), None);

        // Downloading reports progress percentage when total is known.
        let dl_pct = project_dock_update(&UpdateState::Downloading { release: rel.clone(), downloaded: 42, total: Some(100) }, "").unwrap();
        assert_eq!(dl_pct.kind, DockUpdateKind::Downloading);
        assert_eq!(dl_pct.badge.as_deref(), Some("42%"));

        let dl_indet = project_dock_update(&UpdateState::Downloading { release: rel.clone(), downloaded: 1024, total: None }, "").unwrap();
        assert_eq!(dl_indet.kind, DockUpdateKind::Downloading);
        assert_eq!(dl_indet.badge, None);

        let inst = project_dock_update(&UpdateState::Installing { release: rel.clone() }, "").unwrap();
        assert_eq!(inst.kind, DockUpdateKind::Installing);

        let failed = project_dock_update(&UpdateState::Failed { message: "checksum".into(), release: Some(rel) }, "").unwrap();
        assert_eq!(failed.kind, DockUpdateKind::Failed);
        assert_eq!(failed.badge.as_deref(), Some("1.3.0"));
    }
}
