//! Unified cross-page host and navigation history (`NodePage`, `TrashPage`, `WhatsNewPage`, `SettingsPage`).

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use flowie_core::{NodeId, Tree, ROOT};
use gpui::{
    div, prelude::*, px, AnyElement, App, Bounds, Context, Entity, EventEmitter, MouseButton, MouseMoveEvent, MouseUpEvent, Pixels, Render,
    Subscription, Window,
};

use crate::command_schema::{BindingTarget, CommandArgs, CommandId, CommandState, SettingsTabId};
use crate::outline::history::PageHistory;
use crate::outline::node_page::NodePage;
use crate::outline::trash::TrashPage;
use crate::outline::whats_new::WhatsNewPage;
use crate::page::{
    build_chrome_nav_props, Page, PageEvent, PageKeyContext, PageRoute, PageScroll, PageSidebarChrome, PageSlot, PageViewState,
    PaletteRequest,
};
use crate::services::config_store::{ConfigEvent, ConfigStore};
use crate::services::file_service::FileService;
use crate::services::session::{DocumentSession, SessionEvent};
use crate::services::updater::{UpdateEvent, UpdateService};
use crate::settings::SettingsPage;
use crate::shell::outline_sidebar::{build_dock_chrome, OutlineSidebar};
use flowie_ui::components::page_chrome::{render_sidebar_top_bar_with_nav_opacity, traffic_reserve, ChromeNavIntent};
use flowie_ui::components::sidebar::{wrap_sidebar_rail_motion, DockIntent, DrawerIntent, SidebarDrawer};
use flowie_ui::config::sidebar_drawer_width;
use flowie_ui::platform::prefers_reduced_motion;
use flowie_ui::ui::anim::{self, EnterAnim, ReversibleTween};
use flowie_ui::ui::theme::{set_active_theme, ActiveTheme, Theme, ThemeRegistry};

/// Resolve a `NodeId` target inside `tree`, falling back to its nearest live ancestor or `ROOT`
/// when the original node was deleted/trashed.
pub fn resolve_node_target(tree: &Tree, id: NodeId) -> NodeId {
    if id == ROOT {
        return ROOT;
    }
    let trashed = tree.trashed();
    let is_trashed = |nid: NodeId| trashed.iter().any(|&root| nid == root || tree.is_ancestor(root, nid));
    if tree.contains(id) && !is_trashed(id) {
        return id;
    }
    let mut cur = tree.parent(id);
    while cur != ROOT {
        if tree.contains(cur) && !is_trashed(cur) {
            return cur;
        }
        cur = tree.parent(cur);
    }
    ROOT
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SidebarMode {
    Outline,
    Settings,
}

#[derive(Clone, Debug)]
enum PendingRestore {
    FocusCurrent,
    ViewState(PageViewState),
    FocusNode { parent: NodeId, focus_node: NodeId },
}

pub struct PageHost {
    session: Entity<DocumentSession>,
    config: Entity<ConfigStore>,
    file_service: Entity<FileService>,
    pub node_page: Entity<NodePage>,
    pub sidebar: OutlineSidebar,
    sidebar_motion: ReversibleTween,
    sidebar_last_open: bool,
    sidebar_last_narrow: Option<bool>,
    sidebar_last_mode: SidebarMode,
    pending_sidebar_toggle: bool,
    active: Box<dyn PageSlot>,
    history: PageHistory,
    tray_available: bool,
    updater: Option<Entity<UpdateService>>,
    new_after_version: Option<String>,
    pending_restore: Option<PendingRestore>,
    top_banners: RefCell<Vec<AnyElement>>,
    modal_overlay_open: Cell<bool>,
    _node_sub: Subscription,
    _config_sub: Subscription,
    _session_sub: Subscription,
    _updater_sub: Option<Subscription>,
    aux_sub: Option<Subscription>,
}

impl EventEmitter<PageEvent> for PageHost {}

impl PageHost {
    pub fn new(
        session: Entity<DocumentSession>,
        config: Entity<ConfigStore>,
        file_service: Entity<FileService>,
        initial_zoom: NodeId,
        initial_scrolls: HashMap<NodeId, PageScroll>,
        tray_available: bool,
        new_after_version: Option<String>,
        cx: &mut Context<Self>,
    ) -> Self {
        let node_page = cx.new(|cx| {
            let mut np = NodePage::new(session.clone(), config.clone(), initial_zoom, initial_scrolls, cx);
            np.shares_host_sidebar = true;
            np
        });
        let host_weak = cx.weak_entity();
        let node_sub = cx.subscribe(&node_page, move |this, _, ev: &PageEvent, cx| {
            let _ = host_weak;
            this.handle_page_event(ev, cx);
        });
        let config_sub = cx.subscribe(&config, |this, _, ev: &ConfigEvent, cx| {
            if matches!(ev, ConfigEvent::Changed { .. } | ConfigEvent::ReloadedFromDisk) {
                if !this.config.read(cx).config().sidebar_open {
                    this.sidebar.cancel_resize();
                    this.clear_sidebar_inset_overrides(cx);
                }
                cx.notify();
            }
        });
        let session_sub = cx.subscribe(&session, |this, _, ev: &SessionEvent, cx| match ev {
            SessionEvent::WorkspaceReset => {
                this.sidebar.clear_expanded();
                cx.notify();
            }
            SessionEvent::TreeChanged { outcome, .. } | SessionEvent::HistoryApplied { outcome, .. } => {
                if this.needs_notify_for_outcome(outcome, cx) {
                    cx.notify();
                }
            }
            SessionEvent::DisplayPrefChanged | SessionEvent::SavedSearchesChanged => {
                cx.notify();
            }
            _ => {}
        });
        let mut sidebar = OutlineSidebar::new();
        sidebar.reveal_ancestors(&session.read(cx).ws.tree, initial_zoom);
        let initial_sidebar_open = config.read(cx).config().sidebar_open;
        let active: Box<dyn PageSlot> = Box::new(node_page.clone());
        Self {
            session,
            config,
            file_service,
            node_page,
            sidebar,
            sidebar_motion: ReversibleTween::settled(if initial_sidebar_open { 1.0 } else { 0.0 }),
            sidebar_last_open: initial_sidebar_open,
            sidebar_last_narrow: None,
            sidebar_last_mode: SidebarMode::Outline,
            pending_sidebar_toggle: false,
            active,
            history: PageHistory::default(),
            tray_available,
            updater: None,
            new_after_version,
            pending_restore: None,
            top_banners: RefCell::new(Vec::new()),
            modal_overlay_open: Cell::new(false),
            _node_sub: node_sub,
            _config_sub: config_sub,
            _session_sub: session_sub,
            _updater_sub: None,
            aux_sub: None,
        }
    }

    pub fn set_updater(&mut self, updater: Entity<UpdateService>, cx: &mut Context<Self>) {
        if let Some(settings) = self.active.as_any().downcast_ref::<Entity<SettingsPage>>() {
            let u = updater.clone();
            settings.update(cx, |s, cx| s.set_updater(u, cx));
        }
        if let Some(wn) = self.active.as_any().downcast_ref::<Entity<WhatsNewPage>>() {
            let u = updater.clone();
            wn.update(cx, |w, cx| w.set_updater(u, cx));
        }
        let u_node = updater.clone();
        self.node_page.update(cx, |np, cx| np.set_updater(u_node, cx));
        let sub = cx.subscribe(&updater, |_, _, ev: &UpdateEvent, cx| {
            if matches!(ev, UpdateEvent::StateChanged) {
                cx.notify();
            }
        });
        self._updater_sub = Some(sub);
        self.updater = Some(updater);
    }

    /// Stores transient app-level banners (load/save error, update available) so they render
    /// inside `main_pane` directly beneath the unified top chrome bar instead of overlapping
    /// the macOS traffic lights at `y = 0`.
    pub fn set_top_banners(&self, banners: Vec<AnyElement>) {
        *self.top_banners.borrow_mut() = banners;
    }

    /// Tracks whether `AppShell` currently displays an overlay above `PageHost`, so a narrow
    /// sidebar drawer avoids seizing focus from an open modal without querying GPUI's previous
    /// frame dispatch tree (which is empty before a window's first draw).
    pub fn set_modal_overlay_open(&self, open: bool) {
        self.modal_overlay_open.set(open);
    }

    pub fn active_route(&self, cx: &App) -> PageRoute {
        self.active.route(cx)
    }

    pub fn current_zoom(&self, cx: &App) -> NodeId {
        self.node_page.read(cx).model.zoom
    }

    pub fn active_node_page(&self, cx: &App) -> Option<Entity<NodePage>> {
        if matches!(self.active.route(cx), PageRoute::Node(_)) {
            Some(self.node_page.clone())
        } else {
            self.active.as_any().downcast_ref::<Entity<WhatsNewPage>>().map(|wn| wn.read(cx).node_page.clone())
        }
    }

    pub fn active_session(&self, cx: &App) -> Entity<DocumentSession> {
        self.active
            .as_any()
            .downcast_ref::<Entity<WhatsNewPage>>()
            .map(|wn| wn.read(cx).session.clone())
            .unwrap_or_else(|| self.session.clone())
    }

    pub fn active_zoom(&self, cx: &App) -> NodeId {
        self.active_node_page(cx).map_or(ROOT, |np| np.read(cx).model.zoom)
    }

    pub fn is_node_active(&self, cx: &App) -> bool {
        matches!(self.active.route(cx), PageRoute::Node(_))
    }

    fn active_settings(&self) -> Option<Entity<SettingsPage>> {
        self.active.as_any().downcast_ref::<Entity<SettingsPage>>().cloned()
    }

    #[cfg(target_arch = "wasm32")]
    pub(super) fn refresh_bundled_font_names(&mut self, cx: &mut Context<Self>) {
        if let Some(settings) = self.active_settings() {
            settings.update(cx, |s, cx| s.refresh_bundled_font_names(cx));
        }
    }

    fn active_trash(&self) -> Option<Entity<TrashPage>> {
        self.active.as_any().downcast_ref::<Entity<TrashPage>>().cloned()
    }

    fn active_whats_new(&self) -> Option<Entity<WhatsNewPage>> {
        self.active.as_any().downcast_ref::<Entity<WhatsNewPage>>().cloned()
    }

    fn sidebar_mode(&self, cx: &App) -> SidebarMode {
        match self.active.route(cx) {
            PageRoute::Settings(_) => SidebarMode::Settings,
            PageRoute::Node(_) | PageRoute::Trash | PageRoute::WhatsNew => SidebarMode::Outline,
        }
    }

    fn set_sidebar_inset_overrides(&self, width: Option<f32>, invalidate_heights: bool, cx: &mut Context<Self>) {
        self.node_page.update(cx, |np, cx| {
            np.sidebar_inset_override = width;
            if invalidate_heights {
                np.heights.invalidate();
                cx.notify();
            }
        });
        if let Some(wn) = self.active_whats_new() {
            let wn_np = wn.read(cx).node_page.clone();
            wn_np.update(cx, |np, cx| {
                np.sidebar_inset_override = width;
                if invalidate_heights {
                    np.heights.invalidate();
                    cx.notify();
                }
            });
        }
    }

    fn clear_sidebar_inset_overrides(&self, cx: &mut Context<Self>) {
        self.set_sidebar_inset_overrides(None, false, cx);
    }

    pub fn is_settings_sidebar_open(&self, window: &Window, cx: &App) -> bool {
        let narrow = SettingsPage::is_narrow(window, cx);
        self.active_settings().is_some_and(|s| s.read(cx).is_sidebar_open(narrow))
    }

    fn show_sidebar_update_dot(&self, desktop_sidebar_visible: bool, cx: &App) -> bool {
        !desktop_sidebar_visible
            && flowie_ui::platform::host(cx).capabilities().supports_desktop_update_badge()
            && self.updater.as_ref().is_some_and(|u| u.read(cx).indicator_release(cx).is_some())
    }

    fn needs_notify_for_outcome(&self, outcome: &flowie_doc::Outcome, cx: &App) -> bool {
        if !self.is_node_active(cx) || outcome.structure_changed {
            return true;
        }
        if outcome.changed_ids.is_empty() {
            return false;
        }
        let cfg = self.config.read(cx).config();
        if cfg.sync.enabled {
            return true;
        }
        let sidebar_open = cfg.sidebar_open;
        let zoom = self.current_zoom(cx);
        if zoom != ROOT && self.node_page.read(cx).title_collapsed > 0. {
            return true;
        }
        if !sidebar_open && zoom == ROOT {
            return false;
        }
        let tree = &self.session.read(cx).ws.tree;
        let zoom_src = (zoom != ROOT).then(|| tree.source(zoom));
        outcome.changed_ids.iter().any(|&id| {
            if sidebar_open && crate::shell::outline_sidebar::is_qualifying(tree, id) {
                return true;
            }
            if let Some(zsrc) = zoom_src {
                let src = tree.source(id);
                if id == zoom || src == zsrc || tree.is_ancestor(id, zoom) || tree.is_ancestor(src, zsrc) {
                    return true;
                }
            }
            false
        })
    }

    pub(crate) fn dismiss_sidebar_drawer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if !self.sidebar.release_drawer(window, cx) {
            return false;
        }
        self.config.update(cx, |store, cx| {
            if store.config().sidebar_open {
                store.toggle_sidebar(cx);
            }
        });
        cx.notify();
        true
    }

    pub(crate) fn dismiss_active_drawer(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match self.sidebar_mode(cx) {
            SidebarMode::Settings => {
                let dismissed = self.active_settings().is_some_and(|s| s.update(cx, |s, cx| s.dismiss_drawer(window, cx)));
                if dismissed {
                    cx.notify();
                }
                dismissed
            }
            SidebarMode::Outline => self.dismiss_sidebar_drawer(window, cx),
        }
    }

    pub(crate) fn toggle_active_sidebar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        match self.sidebar_mode(cx) {
            SidebarMode::Settings => {
                let open = self.active_settings().is_some_and(|s| s.update(cx, |s, cx| s.toggle_sidebar(window, cx)));
                cx.notify();
                open
            }
            SidebarMode::Outline => {
                if self.dismiss_sidebar_drawer(window, cx) {
                    false
                } else {
                    self.config.update(cx, |store, cx| store.toggle_sidebar(cx))
                }
            }
        }
    }

    pub(crate) fn handle_dock_intent(&mut self, dock_intent: DockIntent, window: &mut Window, cx: &mut Context<Self>) {
        self.dismiss_active_drawer(window, cx);
        match dock_intent {
            DockIntent::OpenSettings => {
                if matches!(self.active.route(cx), PageRoute::Settings(_)) {
                    self.active.focus_in(window, cx);
                } else {
                    self.navigate(PageRoute::Settings(SettingsTabId::remembered()), Some(window), cx);
                }
            }
            DockIntent::OpenTrash => {
                if matches!(self.active.route(cx), PageRoute::Trash) {
                    self.active.focus_in(window, cx);
                } else {
                    self.navigate(PageRoute::Trash, Some(window), cx);
                }
            }
            DockIntent::OpenToday => cx.emit(PageEvent::Dispatch(BindingTarget::simple("nav.today"))),
            DockIntent::OpenCommands => cx.emit(PageEvent::OpenPalette(PaletteRequest::Commands)),
            DockIntent::OpenUpdate => cx.emit(PageEvent::Dispatch(BindingTarget::simple("app.check_updates"))),
        }
    }

    pub(crate) fn open_sidebar_page(&mut self, id: NodeId, window: &mut Window, cx: &mut Context<Self>) {
        self.dismiss_sidebar_drawer(window, cx);
        self.navigate(PageRoute::Node(id), Some(window), cx);
        self.sidebar.keep_place(&self.session.read(cx).ws.tree, id);
    }

    /// Re-run a saved search across the entire outline (Home / `ROOT`).
    pub(crate) fn run_saved_search(&mut self, query: String, window: &mut Window, cx: &mut Context<Self>) {
        self.dismiss_sidebar_drawer(window, cx);
        self.navigate(PageRoute::Node(ROOT), Some(window), cx);
        self.sidebar.keep_place(&self.session.read(cx).ws.tree, ROOT);
        self.node_page.update(cx, |np, cx| np.search_for(&query, window, cx));
        cx.notify();
    }

    pub(crate) fn toggle_sidebar_node(&mut self, id: NodeId, cx: &mut Context<Self>) {
        self.sidebar.toggle_expanded(id);
        cx.notify();
    }

    pub(crate) fn start_sidebar_resize(&mut self, start_x: f32, start_width_px: f32, cx: &mut Context<Self>) {
        self.sidebar.begin_resize(start_x, start_width_px);
        self.set_sidebar_inset_overrides(Some(start_width_px), false, cx);
        cx.notify();
    }

    /// The sidebar's Expand all / Collapse all.
    pub(crate) fn set_sidebar_expanded_all(&mut self, expand: bool, cx: &mut Context<Self>) {
        if expand {
            self.sidebar.expand_all(&self.session.read(cx).ws.tree);
        } else {
            self.sidebar.collapse_all();
        }
        cx.notify();
    }

    pub(crate) fn reset_sidebar_width(&mut self, cx: &mut Context<Self>) {
        self.sidebar.cancel_resize();
        self.clear_sidebar_inset_overrides(cx);
        self.config.update(cx, |store, cx| store.set_sidebar_width(0, cx));
        cx.notify();
    }

    fn finish_sidebar_resize(&mut self, ui_scale: f32, cx: &mut Context<Self>) {
        let Some(unscaled) = self.sidebar.finish_resize(ui_scale) else { return };
        self.clear_sidebar_inset_overrides(cx);
        self.config.update(cx, |store, cx| store.set_sidebar_width(unscaled, cx));
        cx.notify();
    }

    pub fn can_back(&self) -> bool {
        self.history.can_back()
    }

    pub fn can_forward(&self) -> bool {
        self.history.can_forward()
    }

    pub fn title(&self, cx: &App) -> String {
        let session = self.session.read(cx);
        self.active.title(session, cx)
    }

    pub fn resolve_theme(&self, base: Theme, cx: &App) -> Theme {
        self.active.resolve_theme(base, cx)
    }

    pub fn key_contexts(&self, cx: &App) -> PageKeyContext {
        self.active.key_contexts(cx)
    }

    pub fn command_state(&self, id: &CommandId, args: &CommandArgs, cx: &App) -> CommandState {
        if id.as_str() == "nav.toggle_sidebar" && matches!(self.active.route(cx), PageRoute::Settings(_)) {
            let checked = self.active_settings().is_some_and(|s| {
                let page = s.read(cx);
                if self.sidebar_last_narrow == Some(true) {
                    page.compact_navigation_open
                } else {
                    page.desktop_sidebar_open
                }
            });
            return CommandState { enabled: true, checked, label_override: None };
        }
        self.active.command_state(id, args, cx)
    }

    pub fn run_command(&mut self, id: &CommandId, args: &CommandArgs, window: &mut Window, cx: &mut Context<Self>) -> Result<bool, String> {
        if id.as_str() == "nav.toggle_sidebar" && matches!(self.active.route(cx), PageRoute::Settings(_)) {
            return Ok(self.toggle_active_sidebar(window, cx));
        }
        self.active.handle_command(id, args, window, cx)
    }

    pub fn set_tray_available(&mut self, available: bool, cx: &mut Context<Self>) {
        self.tray_available = available;
        if let Some(settings) = self.active.as_any().downcast_ref::<Entity<SettingsPage>>() {
            settings.update(cx, |s, cx| s.set_tray_available(available, cx));
        }
    }

    /// Open a dropdown on the Settings page (screenshot mode).
    pub fn shot_open_settings_select(&mut self, id: &'static str, cx: &mut Context<Self>) {
        if let Some(settings) = self.active.as_any().downcast_ref::<Entity<SettingsPage>>() {
            settings.update(cx, |s, cx| s.open_select(id, cx));
        }
    }

    /// Restore a trashed subtree from the open Trash page (screenshot mode).
    pub fn shot_restore_trash(&mut self, root: Option<NodeId>, cx: &mut Context<Self>) -> Result<NodeId, String> {
        let trash =
            self.active.as_any().downcast_ref::<Entity<TrashPage>>().cloned().ok_or_else(|| "Trash page is not open".to_string())?;
        let target =
            root.or_else(|| self.session.read(cx).ws.tree.trashed().into_iter().next()).ok_or_else(|| "Trash is empty".to_string())?;
        trash.update(cx, |t, cx| t.restore(target, cx));
        Ok(target)
    }

    pub fn clear_history(&mut self) {
        self.history.clear();
    }

    #[cfg(test)]
    pub(crate) fn active_settings_page(&self) -> Option<Entity<SettingsPage>> {
        self.active.as_any().downcast_ref::<Entity<SettingsPage>>().cloned()
    }

    pub fn try_capture_settings_mouse(&mut self, dir: gpui::NavigationDirection, cx: &mut Context<Self>) -> bool {
        if let Some(settings) = self.active.as_any().downcast_ref::<Entity<SettingsPage>>() {
            settings.update(cx, |s, cx| s.try_capture_mouse(dir, cx))
        } else {
            false
        }
    }

    /// External links name an exact stored row. Never substitute its parent or Home.
    #[cfg(not(target_family = "wasm"))]
    pub(crate) fn open_node_link(
        &mut self,
        id: NodeId,
        expand: crate::page::NodeLinkExpansion,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        use flowie_ui::i18n::t;

        if id == ROOT || id.is_virtual() || !self.session.read(cx).ws.tree.contains(id) {
            cx.emit(PageEvent::Toast(t!("toast.node_link_missing").to_string()));
            return false;
        }
        // Windowless navigation can leave an editor suspended behind an auxiliary page.
        let busy =
            |p: &NodePage| p.is_composing() || p.search_field.read(cx).is_composing() || p.capsule_panel.is_some() || p.math_bar.is_some();
        if busy(self.node_page.read(cx))
            || self.active_whats_new().is_some_and(|notes| busy(notes.read(cx).node_page.read(cx)))
            || self.active_settings().is_some_and(|settings| settings.read(cx).has_pending_input(window, cx))
        {
            cx.emit(PageEvent::Toast(t!("toast.node_link_busy").to_string()));
            return false;
        }

        let current = self.active.route(cx);
        if current != PageRoute::Node(id) {
            self.history.push(current, self.active.capture_view_state(cx));
        }
        self.dismiss_active_drawer(window, cx);
        if !self.is_node_active(cx) {
            self.active.on_deactivate(window, cx);
        }
        self.pending_restore = None;
        self.aux_sub = None;
        self.activate_node(id, cx);
        self.node_page.update(cx, |np, cx| np.open_node_link(id, expand, window, cx));
        cx.emit(PageEvent::StateInvalidated);
        cx.notify();
        true
    }

    fn activate_node(&mut self, id: NodeId, cx: &App) {
        self.sidebar.reveal_ancestors(&self.session.read(cx).ws.tree, id);
        self.active = Box::new(self.node_page.clone());
    }

    pub fn navigate(&mut self, route: PageRoute, window: Option<&mut Window>, cx: &mut Context<Self>) {
        let resolved = self.resolve_route(route, cx);
        let current = self.active.route(cx);

        if resolved == current {
            if let PageRoute::Node(id) = resolved {
                self.node_page.update(cx, |np, cx| {
                    if np.model.zoom != id {
                        if let Some(w) = window.as_deref() {
                            let _ = w;
                        }
                        np.model.zoom = id;
                    }
                    let _ = cx;
                });
            }
            if let Some(w) = window {
                self.active.focus_in(w, cx);
            } else {
                self.pending_restore = Some(PendingRestore::FocusCurrent);
            }
            cx.notify();
            return;
        }

        // Switching tabs inside already-open Settings updates tab in place without polluting cross-page history.
        if let (PageRoute::Settings(_), PageRoute::Settings(new_tab)) = (current, resolved) {
            if let Some(settings) = self.active.as_any().downcast_ref::<Entity<SettingsPage>>() {
                settings.update(cx, |s, cx| s.set_tab(new_tab, cx));
                if let Some(w) = window {
                    self.active.focus_in(w, cx);
                } else {
                    self.pending_restore = Some(PendingRestore::FocusCurrent);
                }
                cx.emit(PageEvent::StateInvalidated);
                cx.notify();
                return;
            }
        }

        let from_state = self.active.capture_view_state(cx);
        self.history.push(current, from_state);
        self.activate_route(resolved, None, window, cx);
        cx.emit(PageEvent::StateInvalidated);
        cx.notify();
    }

    pub fn go_back(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) -> bool {
        let current = self.active.route(cx);
        let cur_state = self.active.capture_view_state(cx);
        let Some(entry) = self.history.go_back(current, cur_state) else {
            return false;
        };
        let resolved = self.resolve_route(entry.route, cx);
        self.activate_route(resolved, Some(entry.view_state), window, cx);
        cx.emit(PageEvent::StateInvalidated);
        cx.notify();
        true
    }

    pub fn go_forward(&mut self, window: Option<&mut Window>, cx: &mut Context<Self>) -> bool {
        let current = self.active.route(cx);
        let cur_state = self.active.capture_view_state(cx);
        let Some(entry) = self.history.go_forward(current, cur_state) else {
            return false;
        };
        let resolved = self.resolve_route(entry.route, cx);
        self.activate_route(resolved, Some(entry.view_state), window, cx);
        cx.emit(PageEvent::StateInvalidated);
        cx.notify();
        true
    }

    pub fn focus_restore_and_open(&mut self, parent: NodeId, focus_node: NodeId, window: Option<&mut Window>, cx: &mut Context<Self>) {
        let target_parent = resolve_node_target(&self.session.read(cx).ws.tree, parent);
        let current = self.active.route(cx);
        if current != PageRoute::Node(target_parent) {
            let from_state = self.active.capture_view_state(cx);
            self.history.push(current, from_state);
            self.activate_route(PageRoute::Node(target_parent), None, None, cx);
        }
        if let Some(w) = window {
            self.apply_focus_node(target_parent, focus_node, w, cx);
        } else {
            self.pending_restore = Some(PendingRestore::FocusNode { parent: target_parent, focus_node });
        }
        cx.emit(PageEvent::StateInvalidated);
        cx.notify();
    }

    fn apply_focus_node(&mut self, parent: NodeId, focus_node: NodeId, window: &mut Window, cx: &mut Context<Self>) {
        self.node_page.update(cx, |np, cx| {
            np.open_and_locate(parent, focus_node, window, cx);
        });
    }

    fn resolve_route(&self, route: PageRoute, cx: &App) -> PageRoute {
        match route {
            PageRoute::Node(id) => PageRoute::Node(resolve_node_target(&self.session.read(cx).ws.tree, id)),
            other => other,
        }
    }

    fn activate_route(
        &mut self,
        route: PageRoute,
        restore_state: Option<PageViewState>,
        mut window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) {
        if let Some(w) = window.as_deref_mut() {
            self.dismiss_active_drawer(w, cx);
            self.active.on_deactivate(w, cx);
        }
        self.aux_sub = None;

        // No preceding layout means this is the startup page (including What's New).
        // Start after constructing each destination. Its own view samples the fade,
        // not the host with its header, banners, sidebar and input handlers.
        let entering = self.sidebar_last_narrow.is_some() && restore_state.is_none();
        let page_motion = |cx: &App| EnterAnim::start_with(anim::PAGE, !entering || prefers_reduced_motion(cx));

        match route {
            PageRoute::Node(id) => {
                self.activate_node(id, cx);
                if let Some(w) = window {
                    if let Some(st) = restore_state {
                        self.node_page.update(cx, |np, cx| {
                            np.open_zoom(id, false, w, cx);
                            Page::restore_view_state(np, &st, w, cx);
                        });
                    } else {
                        self.node_page.update(cx, |np, cx| np.open_zoom(id, true, w, cx));
                    }
                } else {
                    self.pending_restore = Some(match restore_state {
                        Some(st) => PendingRestore::ViewState(st),
                        None => PendingRestore::FocusNode { parent: id, focus_node: id },
                    });
                    // Ensure NodePage knows target zoom before render, keeping what
                    // `open_zoom` needs to restore the page being left.
                    self.node_page.update(cx, |np, cx| np.prepare_zoom(id, cx));
                }
            }
            PageRoute::Trash => {
                self.sidebar.cancel_resize();
                self.clear_sidebar_inset_overrides(cx);
                let trash = cx.new(|cx| {
                    let mut page = TrashPage::new(self.session.clone(), self.config.clone(), cx);
                    page.body_motion = page_motion(cx);
                    page
                });
                self.aux_sub = Some(cx.subscribe(&trash, |this, _, ev: &PageEvent, cx| this.handle_page_event(ev, cx)));
                self.active = Box::new(trash);
                self.finish_activation(restore_state, window, cx);
            }
            PageRoute::WhatsNew => {
                self.sidebar.cancel_resize();
                self.clear_sidebar_inset_overrides(cx);
                let after = self.new_after_version.clone();
                let updater = self.updater.clone();
                let wn = cx.new(|cx| {
                    let mut page = WhatsNewPage::new(self.config.clone(), after, cx);
                    if let Some(u) = updater {
                        page.set_updater(u, cx);
                    }
                    page.body_motion = page_motion(cx);
                    page
                });
                self.aux_sub = Some(cx.subscribe(&wn, |this, _, ev: &PageEvent, cx| this.handle_page_event(ev, cx)));
                self.active = Box::new(wn);
                self.finish_activation(restore_state, window, cx);
            }
            PageRoute::Settings(tab) => {
                self.sidebar.cancel_resize();
                self.clear_sidebar_inset_overrides(cx);
                let effective_tab = restore_state.as_ref().and_then(|s| s.settings_tab).unwrap_or(tab);
                let settings = cx.new(|cx| {
                    let mut page = SettingsPage::new(
                        effective_tab,
                        self.session.clone(),
                        self.config.clone(),
                        self.file_service.clone(),
                        self.tray_available,
                        cx,
                    );
                    if let Some(u) = self.updater.clone() {
                        page.set_updater(u, cx);
                    }
                    page.body_motion = page_motion(cx);
                    page
                });
                self.aux_sub = Some(cx.subscribe(&settings, |this, _, ev: &PageEvent, cx| this.handle_page_event(ev, cx)));
                self.active = Box::new(settings);
                self.finish_activation(restore_state, window, cx);
            }
        }
    }

    fn finish_activation(&mut self, restore_state: Option<PageViewState>, window: Option<&mut Window>, cx: &mut Context<Self>) {
        if let Some(w) = window {
            if let Some(st) = restore_state {
                self.active.restore_view_state(&st, w, cx);
            } else {
                self.active.focus_in(w, cx);
            }
        } else {
            self.pending_restore = Some(match restore_state {
                Some(st) => PendingRestore::ViewState(st),
                None => PendingRestore::FocusCurrent,
            });
        }
    }

    /// Snap sidebar, drawer and page body motion for deterministic headless screenshots.
    pub fn settle_motion(&mut self, cx: &mut Context<Self>) {
        if let Some(settings) = self.active_settings() {
            settings.update(cx, |s, _| s.settle_motion());
        }
        if let Some(trash) = self.active_trash() {
            trash.update(cx, |t, _| t.body_motion.finish());
        }
        let mode = self.sidebar_mode(cx);
        let narrow = self.sidebar_last_narrow == Some(true);
        let want_open = match mode {
            SidebarMode::Outline => self.config.read(cx).config().sidebar_open,
            SidebarMode::Settings => self.active_settings().is_some_and(|s| s.read(cx).is_sidebar_open(narrow)),
        };
        self.sidebar_motion.snap(if want_open { 1.0 } else { 0.0 });
        self.sidebar_last_open = want_open;
        self.sidebar_last_mode = mode;
        self.node_page.update(cx, |np, _| {
            np.sidebar_motion_width = None;
            np.sidebar_visual_width = None;
        });
        if let Some(wn) = self.active_whats_new() {
            let wn_np = wn.update(cx, |w, _| {
                w.body_motion.finish();
                w.node_page.clone()
            });
            wn_np.update(cx, |np, _| {
                np.sidebar_motion_width = None;
                np.sidebar_visual_width = None;
            });
        }
    }

    pub fn is_sidebar_animating(&self) -> bool {
        self.sidebar_motion.is_running()
    }

    pub fn calendar_button_bounds(&self, cx: &App) -> Option<Rc<Cell<Option<Bounds<Pixels>>>>> {
        self.is_node_active(cx).then(|| self.node_page.read(cx).calendar_button_bounds.clone())
    }

    pub fn focus_active(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.active.focus_in(window, cx);
    }

    pub fn flush_pending_restore(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pending) = self.pending_restore.take() else { return };
        match pending {
            PendingRestore::FocusCurrent => self.active.focus_in(window, cx),
            PendingRestore::ViewState(st) => {
                if let PageRoute::Node(id) = self.active.route(cx) {
                    self.node_page.update(cx, |np, cx| {
                        np.open_zoom(id, false, window, cx);
                        Page::restore_view_state(np, &st, window, cx);
                    });
                } else {
                    self.active.restore_view_state(&st, window, cx);
                }
            }
            PendingRestore::FocusNode { parent, focus_node } => {
                if focus_node == parent {
                    self.node_page.update(cx, |np, cx| np.open_zoom(parent, true, window, cx));
                } else {
                    self.apply_focus_node(parent, focus_node, window, cx);
                }
            }
        }
    }

    fn handle_page_event(&mut self, ev: &PageEvent, cx: &mut Context<Self>) {
        match ev {
            PageEvent::Navigate(route) => self.navigate(*route, None, cx),
            PageEvent::GoBack => {
                self.go_back(None, cx);
            }
            PageEvent::GoForward => {
                self.go_forward(None, cx);
            }
            PageEvent::FocusRestoreAndOpen { parent, focus_node } => {
                self.focus_restore_and_open(*parent, *focus_node, None, cx);
            }
            PageEvent::Dispatch(bt) if bt.simple_command_id() == Some("nav.toggle_sidebar") => {
                self.pending_sidebar_toggle = true;
                cx.notify();
            }
            other => {
                cx.emit(other.clone());
            }
        }
    }
}

impl Render for PageHost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.flush_pending_restore(window, cx);
        if self.pending_sidebar_toggle {
            self.pending_sidebar_toggle = false;
            self.toggle_active_sidebar(window, cx);
        }

        let base = ThemeRegistry::global(cx).resolve(&self.config.read(cx).theme_options(window.appearance()));
        let scoped = self.resolve_theme(base, cx);
        set_active_theme(scoped, cx);

        let route = self.active.route(cx);
        let mode = self.sidebar_mode(cx);
        let is_node = self.is_node_active(cx);
        let win_w = f32::from(window.viewport_size().width);
        let win_h = f32::from(window.viewport_size().height);
        let narrow_drawer_width = sidebar_drawer_width(scoped.ui_scale, win_w);
        let narrow = narrow_drawer_width.is_some();

        if mode == SidebarMode::Settings && !narrow {
            if let Some(settings) = self.active_settings() {
                if settings.read(cx).compact_navigation_open {
                    settings.update(cx, |s, _| s.finish_navigation(true));
                }
            }
        }

        let show_sidebar = match mode {
            SidebarMode::Outline => self.config.read(cx).config().sidebar_open,
            SidebarMode::Settings => self.active_settings().is_some_and(|s| s.read(cx).is_sidebar_open(narrow)),
        };

        // Crossing the narrow/desktop breakpoint or switching between the shared
        // outline sidebar and the Settings sidebar snaps cleanly without a spurious slide.
        if self.sidebar_last_mode != mode || self.sidebar_last_narrow.is_some_and(|was| was != narrow) {
            self.sidebar_motion.snap(if show_sidebar { 1.0 } else { 0.0 });
        } else if show_sidebar != self.sidebar_last_open {
            let spec = if show_sidebar {
                if narrow {
                    anim::RAIL_MOTION.drawer
                } else {
                    anim::RAIL_MOTION.open
                }
            } else {
                anim::RAIL_MOTION.close
            };
            self.sidebar_motion.animate_to(if show_sidebar { 1.0 } else { 0.0 }, spec, prefers_reduced_motion(cx));
        }
        self.sidebar_last_open = show_sidebar;
        self.sidebar_last_narrow = Some(narrow);
        self.sidebar_last_mode = mode;

        let motion_p = self.sidebar_motion.sample(window, cx);
        let animating = self.sidebar_motion.is_running();
        let mount_sidebar = show_sidebar || motion_p > 0.001;
        let drawer_width = narrow_drawer_width.filter(|_| mount_sidebar);
        if mode != SidebarMode::Outline || !show_sidebar || !narrow {
            self.sidebar.release_drawer(window, cx);
        }
        if (!show_sidebar || narrow) && self.sidebar.is_resizing() {
            // Crossing the breakpoint mid-drag must not commit the narrow width.
            self.sidebar.cancel_resize();
            self.clear_sidebar_inset_overrides(cx);
        }

        let desktop_full_w = self.sidebar.current_width(self.config.read(cx).config(), scoped.ui_scale, win_w);
        let desktop_vis_w = if !narrow && mount_sidebar { (desktop_full_w * motion_p).round() } else { 0.0 };
        let visual_tween_w = (!narrow && (animating || (!show_sidebar && desktop_vis_w > 0.0))).then_some(desktop_vis_w);
        let desktop_sidebar_visible = show_sidebar && !narrow;
        let badge_dot = self.show_sidebar_update_dot(desktop_sidebar_visible, cx);
        let page_chrome = PageSidebarChrome {
            has_sidebar: true,
            sidebar_open: show_sidebar,
            desktop_sidebar_visible,
            sidebar_badge_dot: badge_dot,
            desktop_sidebar_width: desktop_full_w,
            sidebar_visual_width: visual_tween_w,
        };

        if !is_node {
            self.node_page.read(cx).calendar_button_bounds.set(None);
        }

        if mode == SidebarMode::Outline {
            let (motion_pane_w, visual_w) = if let Some(vis_w) = visual_tween_w {
                let target_sidebar_w = if show_sidebar { desktop_full_w } else { 0.0 };
                (Some((win_w - target_sidebar_w).max(160.0)), Some(vis_w))
            } else {
                (None, None)
            };
            self.node_page.update(cx, |np, _| {
                np.sidebar_motion_width = motion_pane_w;
                np.sidebar_visual_width = visual_w;
            });
            if let Some(trash) = self.active_trash() {
                trash.update(cx, |t, _| t.sidebar_chrome = page_chrome);
            }
            if let Some(wn) = self.active_whats_new() {
                let wn_np = wn.read(cx).node_page.clone();
                wn.update(cx, |w, _| w.sidebar_chrome = page_chrome);
                wn_np.update(cx, |np, _| {
                    np.sidebar_motion_width = motion_pane_w;
                    np.sidebar_visual_width = visual_w;
                });
            }
        } else if let Some(settings) = self.active_settings() {
            settings.update(cx, |s, _| s.sidebar_chrome = page_chrome);
        }

        let fallback_zoom = self.current_zoom(cx);
        let active_zoom = is_node.then_some(fallback_zoom);
        let active_query = if is_node { self.node_page.read(cx).model.query.clone() } else { String::new() };
        let active_outline_dock = (route == PageRoute::Trash).then_some(DockIntent::OpenTrash);
        let can_back = self.can_back();
        let can_forward = self.can_forward();
        let mut sidebar = mount_sidebar.then(|| {
            let width_px = drawer_width.unwrap_or(desktop_full_w);
            let vis_w = if narrow { width_px * motion_p } else { desktop_vis_w };
            let left_pad = traffic_reserve(window, scoped.ui_scale);
            let nav = build_chrome_nav_props(self.config.read(cx).config(), true, show_sidebar, can_back, can_forward, scoped.ui_scale);
            let nav_offset_x = (width_px - vis_w).max(0.0);
            let nav_opacity = ((vis_w - (left_pad + 8.0)) / 72.0).clamp(0.0, 1.0);
            let top_bar = render_sidebar_top_bar_with_nav_opacity(
                width_px,
                left_pad,
                nav_opacity,
                nav_offset_x,
                nav,
                cx,
                cx.listener(|this, intent: &ChromeNavIntent, window, cx| match intent {
                    ChromeNavIntent::ToggleSidebar => {
                        this.toggle_active_sidebar(window, cx);
                    }
                    ChromeNavIntent::GoBack => {
                        this.go_back(Some(window), cx);
                    }
                    ChromeNavIntent::GoForward => {
                        this.go_forward(Some(window), cx);
                    }
                }),
            );
            let drawer_motion = drawer_width.map(|_| (motion_p, !show_sidebar));
            match mode {
                SidebarMode::Outline => {
                    let el = self.sidebar.render(
                        top_bar,
                        &self.session,
                        &self.config,
                        self.updater.as_ref(),
                        active_zoom,
                        fallback_zoom,
                        &active_query,
                        active_outline_dock,
                        drawer_motion,
                        self.modal_overlay_open.get(),
                        window,
                        cx,
                    );
                    if drawer_width.is_some() {
                        el
                    } else {
                        wrap_sidebar_rail_motion(el, desktop_full_w, desktop_vis_w)
                    }
                }
                SidebarMode::Settings => {
                    let Some(settings) = self.active_settings() else {
                        return div().into_any_element();
                    };
                    let dock = build_dock_chrome(
                        width_px,
                        win_h,
                        scoped.ui_scale,
                        Some(DockIntent::OpenSettings),
                        self.config.read(cx).config(),
                        self.updater.as_ref(),
                        cx,
                    );
                    let host_weak = cx.weak_entity();
                    let panel = settings
                        .update(cx, |s, cx| {
                            s.render_sidebar(width_px, dock, window, cx, move |dock_intent, window, app| {
                                let _ = host_weak.update(app, |host, cx| host.handle_dock_intent(dock_intent, window, cx));
                            })
                        })
                        .into_any_element();
                    let column = div()
                        .flex_none()
                        .w(px(width_px.max(0.)))
                        .h_full()
                        .flex()
                        .flex_col()
                        .bg(scoped.colors.sidebar_bg)
                        .child(top_bar)
                        .child(div().flex_1().min_h_0().w_full().child(panel))
                        .into_any_element();
                    if drawer_width.is_some() {
                        if !show_sidebar {
                            SidebarDrawer::new(scoped).with_progress(motion_p, width_px).wrap_closing(column).into_any_element()
                        } else {
                            let drawer_focus = settings.read(cx).drawer_focus.clone();
                            SidebarDrawer::new(scoped)
                                .with_progress(motion_p, width_px)
                                .wrap(
                                    column,
                                    &drawer_focus,
                                    cx.listener(|host, intent: &DrawerIntent, window, cx| match intent {
                                        DrawerIntent::Dismiss => {
                                            host.dismiss_active_drawer(window, cx);
                                        }
                                    }),
                                )
                                .on_key_down(cx.listener(|host, ev: &gpui::KeyDownEvent, window, cx| {
                                    let ks = &ev.keystroke;
                                    let m = &ks.modifiers;
                                    if !(m.platform || m.control || m.alt || m.shift)
                                        && ks.key == "escape"
                                        && host.dismiss_active_drawer(window, cx)
                                    {
                                        cx.stop_propagation();
                                    }
                                }))
                                .on_action(cx.listener(|host, action: &flowie_ui::command_schema::DispatchTarget, window, cx| {
                                    let cmd = action.target.simple_command_id();
                                    if !matches!(cmd, Some("nav.toggle_sidebar" | "search.escape" | "search.find")) {
                                        host.dismiss_active_drawer(window, cx);
                                    }
                                    cx.propagate();
                                }))
                                .into_any_element()
                        }
                    } else {
                        wrap_sidebar_rail_motion(column, desktop_full_w, desktop_vis_w)
                    }
                }
            }
        });
        let drawer = drawer_width.and_then(|_| sidebar.take());
        let resize_handle = (show_sidebar && !narrow && !animating && sidebar.is_some())
            .then(|| self.sidebar.render_resize_handle(&self.config, window, cx));
        let header = self.active.render_header(can_back, can_forward, window, cx);
        let banners: Vec<AnyElement> = self.top_banners.borrow_mut().drain(..).collect();
        let body = self.active.render_body();
        let main_pane = div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            .child(header)
            .children(banners)
            .child(div().flex_1().min_h_0().flex().flex_col().child(body));

        div()
            .relative()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_row()
            .bg(scoped.colors.bg)
            .text_color(scoped.colors.text)
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, window, cx| {
                if !this.sidebar.is_resizing() {
                    return;
                }
                let k = cx.theme().ui_scale;
                if ev.pressed_button == Some(MouseButton::Left) {
                    let win_w = f32::from(window.viewport_size().width);
                    if let Some(w) = this.sidebar.update_resize(f32::from(ev.position.x), k, win_w) {
                        this.set_sidebar_inset_overrides(Some(w), true, cx);
                        cx.notify();
                    }
                } else {
                    this.finish_sidebar_resize(k, cx);
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    if this.sidebar.is_resizing() {
                        let k = cx.theme().ui_scale;
                        this.finish_sidebar_resize(k, cx);
                    }
                }),
            )
            .children(sidebar)
            .child(main_pane)
            .children(resize_handle)
            .children(drawer)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cross_page_back_and_forward_preserves_order_and_view_state() {
        let mut h = PageHistory::default();
        assert!(!h.can_back());
        assert!(!h.can_forward());

        let (n1, n2, n10) = (NodeId::random(), NodeId::random(), NodeId::random());
        let (_, anchor) = PageScroll::decode(&format!("{n1}:{n10}:12")).unwrap();
        let edit = crate::page::SavedEdit { target: flowie_editor::Target::Note(n10), selection: 4..9, reversed: true };
        h.push(
            PageRoute::Node(n1),
            PageViewState { scroll_y: 120.0, anchor: Some(anchor.clone()), edit: Some(edit.clone()), ..Default::default() },
        );
        h.push(PageRoute::Node(n2), PageViewState { scroll_y: 45.0, ..Default::default() });
        h.push(PageRoute::Trash, PageViewState { scroll_y: 80.0, ..Default::default() });
        h.push(
            PageRoute::Settings(crate::command_schema::SettingsTabId::Appearance),
            PageViewState { scroll_y: 20.0, settings_tab: Some(crate::command_schema::SettingsTabId::Appearance), ..Default::default() },
        );

        let cur_route = PageRoute::WhatsNew;
        let cur_state = PageViewState { scroll_y: 10.0, ..Default::default() };

        let e1 = h.go_back(cur_route, cur_state).unwrap();
        assert_eq!(e1.route, PageRoute::Settings(crate::command_schema::SettingsTabId::Appearance));
        assert_eq!(e1.view_state.settings_tab, Some(crate::command_schema::SettingsTabId::Appearance));

        let e2 = h.go_back(e1.route, e1.view_state).unwrap();
        assert_eq!(e2.route, PageRoute::Trash);

        let e3 = h.go_back(e2.route, e2.view_state).unwrap();
        assert_eq!(e3.route, PageRoute::Node(n2));
        assert_eq!(e3.view_state.scroll_y, 45.0);

        let e4 = h.go_back(e3.route, e3.view_state).unwrap();
        assert_eq!(e4.route, PageRoute::Node(n1));
        assert_eq!(e4.view_state.edit, Some(edit));
        assert_eq!(e4.view_state.anchor, Some(anchor));
        assert!(!h.can_back());

        let f1 = h.go_forward(e4.route, e4.view_state).unwrap();
        assert_eq!(f1.route, PageRoute::Node(n2));
        let f2 = h.go_forward(f1.route, f1.view_state).unwrap();
        assert_eq!(f2.route, PageRoute::Trash);
        let f3 = h.go_forward(f2.route, f2.view_state).unwrap();
        assert_eq!(f3.route, PageRoute::Settings(crate::command_schema::SettingsTabId::Appearance));
        let f4 = h.go_forward(f3.route, f3.view_state).unwrap();
        assert_eq!(f4.route, PageRoute::WhatsNew);
        assert!(!h.can_forward());
    }

    #[test]
    fn resolve_node_target_falls_back_from_deleted_node() {
        let mut tree = Tree::new();
        let parent = tree.create_at(ROOT, 0, "parent");
        let child = tree.create_at(parent, 0, "child");
        tree.trash(child);
        assert_eq!(resolve_node_target(&tree, child), parent);
        tree.trash(parent);
        assert_eq!(resolve_node_target(&tree, child), ROOT);
    }

    #[gpui::test]
    fn outline_sidebar_scopes_to_node_route_and_preserves_local_expansion(cx: &mut gpui::TestAppContext) {
        use crate::config::AppConfig;
        use flowie_doc::Workspace;
        use flowie_ui::platform;

        cx.update(|cx| {
            platform::install_platform(platform::create_host(), cx);
            ThemeRegistry::with_custom(&[]).install(cx);
        });

        let mut tree = Tree::new();
        let proj = tree.create_at(ROOT, 0, "Project");
        let sub = tree.create_at(proj, 0, "Sub");
        let deep = tree.create_at(sub, 0, "Deep");
        let _leaf = tree.create_at(deep, 0, "Leaf");
        tree.set_collapsed(proj, true);

        let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
        let mut cfg = AppConfig::default();
        cfg.sidebar_open = true;
        let config = cx.new(|_| ConfigStore::new(cfg));
        let (_tx, rx) = futures::channel::mpsc::unbounded();
        let file_service = cx.new(|cx| FileService::new(std::path::PathBuf::from("/tmp/settings.json"), None, config.clone(), rx, cx));

        let (host, vcx) =
            cx.add_window_view(|_, cx| PageHost::new(session.clone(), config.clone(), file_service, ROOT, HashMap::new(), false, None, cx));
        vcx.run_until_parked();

        // Starts on Home with default 1-level expansion (`proj` visible, not expanded yet).
        host.read_with(vcx, |h, cx| {
            assert!(h.is_node_active(cx));
            assert!(!h.sidebar.is_expanded(proj));
        });

        // Navigating to a deep page auto-expands ancestors locally without touching `node.collapsed`.
        host.update(vcx, |h, cx| h.navigate(PageRoute::Node(deep), None, cx));
        vcx.run_until_parked();
        host.read_with(vcx, |h, cx| {
            assert!(h.sidebar.is_expanded(proj));
            assert!(h.sidebar.is_expanded(sub));
            assert!(h.session.read(cx).ws.tree.node(proj).collapsed);
        });

        // Navigating to auxiliary pages leaves node route (no double sidebar) and keeps expansion intact.
        for aux in [PageRoute::Settings(crate::command_schema::SettingsTabId::General), PageRoute::Trash, PageRoute::WhatsNew] {
            host.update(vcx, |h, cx| h.navigate(aux, None, cx));
            vcx.run_until_parked();
            host.read_with(vcx, |h, cx| {
                assert!(!h.is_node_active(cx));
                assert!(h.sidebar.is_expanded(proj));
            });
        }

        // Returning to Node restores sidebar with expansion state intact.
        host.update(vcx, |h, cx| h.navigate(PageRoute::Node(ROOT), None, cx));
        vcx.run_until_parked();
        host.read_with(vcx, |h, cx| {
            assert!(h.is_node_active(cx));
            assert!(h.sidebar.is_expanded(proj));
            assert!(h.sidebar.is_expanded(sub));
        });
    }

    #[cfg(not(target_family = "wasm"))]
    #[gpui::test]
    fn node_link_targets_exact_pages_and_projects_folds_without_editing(cx: &mut gpui::TestAppContext) {
        use crate::config::AppConfig;
        use crate::page::NodeLinkExpansion::{All, Keep, None as Closed};
        use flowie_core::tree::virtual_id;
        use flowie_doc::Workspace;
        use flowie_editor::Target;
        use flowie_ui::platform;
        use gpui::{px, size, EntityInputHandler as _};

        cx.update(|cx| {
            platform::install_platform(platform::create_host(), cx);
            ThemeRegistry::with_custom(&[]).install(cx);
        });
        let mut tree = Tree::new();
        let parent = tree.create_at(ROOT, 0, "父项");
        let page = tree.create_at(parent, 0, "页面");
        let child = tree.create_at(page, 0, "子项");
        let grandchild = tree.create_at(child, 0, "孙项");
        let leaf = tree.create_at(grandchild, 0, "末项");
        let done = tree.create_at(page, 1, "已完成");
        tree.set_completed(done, true);
        tree.set_collapsed(parent, true);
        tree.set_collapsed(grandchild, true);
        let mirror = tree.create_mirror(page, ROOT, 1).unwrap();
        let trash = tree.create_at(ROOT, 2, "废纸篓");
        let gone = tree.create_at(trash, 0, "不可达");
        tree.trash(trash);
        tree.take_journal();
        let revision = tree.revision();
        let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
        session.update(cx, |s, _| s.hide_completed = true);
        let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
        let (_tx, rx) = futures::channel::mpsc::unbounded();
        let files = cx.new(|cx| FileService::new(Default::default(), None, config.clone(), rx, cx));
        let (host, cx) = cx.add_window_view(|_, cx| PageHost::new(session.clone(), config, files, ROOT, HashMap::new(), false, None, cx));
        cx.simulate_resize(size(px(1280.), px(800.)));
        cx.run_until_parked();
        let outline = host.read_with(cx, |h, _| h.node_page.clone());
        let open = |cx: &mut gpui::VisualTestContext, id, expand, expected: &[NodeId]| {
            host.update_in(cx, |h, w, cx| assert!(h.open_node_link(id, expand, w, cx)));
            cx.run_until_parked();
            cx.update(|window, cx| {
                let h = host.read(cx);
                assert_eq!(h.active_route(cx), PageRoute::Node(id));
                let np = outline.read(cx);
                assert!(np.focus.is_focused(window));
                assert!(np.model.query.is_empty());
                assert_eq!(np.list.logical_scroll_top().item_ix, 0);
                assert_eq!(np.model.rows.iter().map(|r| r.id).collect::<Vec<_>>(), expected);
                let ws = &session.read(cx).ws;
                assert_eq!(ws.tree.revision(), revision);
                assert!(ws.tree.journal().is_empty() && !ws.history.can_undo());
                assert!(ws.tree.node(parent).collapsed && ws.tree.node(grandchild).collapsed);
                assert!(!ws.tree.node(child).collapsed);
            });
        };

        open(cx, page, Keep, &[child, grandchild]);
        outline.update(cx, |p, cx| p.set_query("不存在".into(), cx));
        open(cx, page, All, &[child, grandchild, leaf]);
        open(cx, page, Closed, &[child]);
        open(cx, page, Keep, &[child, grandchild]);
        let a = virtual_id(mirror, child);
        let b = virtual_id(a, grandchild);
        let c = virtual_id(b, leaf);
        open(cx, mirror, All, &[a, b, c]);
        for invalid in [ROOT, NodeId::random(), trash, gone, a] {
            host.update_in(cx, |h, w, cx| {
                assert!(!h.open_node_link(invalid, Closed, w, cx));
                assert_eq!(h.active_route(cx), PageRoute::Node(mirror));
                assert_eq!(outline.read(cx).model.rows.len(), 3);
            });
        }
        open(cx, mirror, Closed, &[a]);
        open(cx, leaf, Keep, &[]);
        outline.update_in(cx, |p, window, cx| {
            p.start_edit(Target::Text(leaf), 0, window, cx);
            p.replace_and_mark_text_in_range(None, "pin", None, window, cx);
        });
        host.update_in(cx, |h, w, cx| {
            assert!(!h.open_node_link(page, All, w, cx));
            assert_eq!(h.active_route(cx), PageRoute::Node(leaf));
            assert!(outline.read(cx).is_composing());
            assert_eq!(session.read(cx).ws.tree.node(leaf).text, "末项");
        });
        outline.update_in(cx, |p, window, cx| p.cancel_composition(Some(window), cx));
        host.update_in(cx, |h, w, cx| {
            assert!(h.go_back(Some(w), cx));
            assert_eq!(h.active_route(cx), PageRoute::Node(mirror));
            assert_eq!(outline.read(cx).model.rows.len(), 2);
        });
        open(cx, page, All, &[child, grandchild, leaf]);
        // Collapse what looked open: if already saved folded, there is no new edit to undo.
        outline.update_in(cx, |p, w, cx| p.click_fold_arrow(grandchild, w, cx));
        assert_eq!(outline.read_with(cx, |p, _| p.model.rows.len()), 2);
        assert!(!session.read_with(cx, |s, _| s.ws.history.can_undo()));
        open(cx, page, All, &[child, grandchild, leaf]);
        outline.update_in(cx, |p, w, cx| p.click_fold_arrow(child, w, cx));
        assert_eq!(outline.read_with(cx, |p, _| p.model.rows.len()), 1);
        session.update(cx, |s, cx| assert!(s.undo(cx).is_some()));
        cx.run_until_parked();
        assert_eq!(outline.read_with(cx, |p, _| p.model.rows.len()), 2);
        assert!(!session.read_with(cx, |s, _| s.ws.tree.node(child).collapsed || s.ws.history.can_undo()));
    }

    #[gpui::test]
    fn desktop_history_buttons_restore_a_reversed_note_and_drop_the_old_branch(cx: &mut gpui::TestAppContext) {
        use crate::config::AppConfig;
        use crate::page::SavedEdit;
        use flowie_doc::Workspace;
        use flowie_editor::Target;
        use flowie_ui::{config::ContentWidth, platform};
        use gpui::{point, px, size};
        use std::{cell::Cell, path::PathBuf, rc::Rc};

        cx.update(|cx| {
            platform::install_platform(platform::create_host(), cx);
            ThemeRegistry::with_custom(&[]).install(cx);
        });
        let mut tree = Tree::new();
        let a = tree.create_at(ROOT, 0, "First");
        tree.set_note(a, "abcde");
        tree.create_at(a, 0, "First child");
        let b = tree.create_at(ROOT, 1, "Second");
        tree.create_at(b, 0, "Second child");
        drop(tree.take_journal());
        let revision = tree.revision();
        let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
        let mut cfg = AppConfig::default();
        cfg.fonts.ui_size = 13;
        cfg.content_width = ContentWidth::Medium;
        cfg.sidebar_open = false;
        let config = cx.new(|_| ConfigStore::new(cfg));
        // No settings file or database. Configure the in-memory store before subscribing.
        let (_tx, rx) = futures::channel::mpsc::unbounded();
        let files = cx.new(|cx| FileService::new(PathBuf::new(), None, config.clone(), rx, cx));
        let (host, cx) = cx.add_window_view(|_, cx| PageHost::new(session, config, files, ROOT, HashMap::new(), false, None, cx));
        cx.simulate_resize(size(px(1280.), px(800.)));
        cx.run_until_parked();
        let page = host.read_with(cx, |h, _| h.node_page.clone());
        // A disabled arrow must not even emit an event the empty stack would swallow.
        let events = Rc::new(Cell::new((0, 0)));
        let seen = events.clone();
        let _sub = cx.update(|_, app| {
            app.subscribe(&page, move |_, event: &PageEvent, _| {
                let (back, forward) = seen.get();
                match event {
                    PageEvent::GoBack => seen.set((back + 1, forward)),
                    PageEvent::GoForward => seen.set((back, forward + 1)),
                    _ => {}
                }
            })
        });
        let home = SavedEdit { target: Target::Note(a), selection: 1..4, reversed: true };
        page.update_in(cx, |p, window, cx| {
            p.start_edit(home.target, 1, window, cx);
            let edit = p.edit.as_mut().unwrap();
            edit.sel = home.selection.clone();
            edit.reversed = true;
            cx.notify();
        });

        let check = |cx: &mut gpui::VisualTestContext, id, directions, expected_events| {
            cx.run_until_parked();
            cx.update(|window, app| {
                let h = host.read(app);
                assert_eq!(h.active_route(app), PageRoute::Node(id));
                assert!(h.pending_restore.is_none());
                assert_eq!((h.can_back(), h.can_forward()), directions);
                assert_eq!(events.get(), expected_events);
                assert!(page.read(app).focus.is_focused(window));
                let ws = &h.session.read(app).ws;
                assert_eq!(ws.tree.revision(), revision);
                assert_eq!(ws.tree.node(a).note, "abcde");
                assert!(!ws.history.can_undo());
                h.active.capture_view_state(app).edit.unwrap()
            })
        };
        // Standalone PageHost has no menu bar. With `sidebar_open = false`,
        // `[sidebar-toggle, page-back, page-forward]` sits after `traffic_reserve`.
        let left_pad = flowie_ui::components::page_chrome::traffic_reserve_for(cfg!(target_os = "macos"), false, 1.0);
        let back = point(px(left_pad + 30. + 14.), px(19.));
        let forward = point(px(left_pad + 60. + 14.), px(19.));
        assert_eq!(check(cx, ROOT, (false, false), (0, 0)), home);
        cx.simulate_click(back, Default::default());
        assert_eq!(check(cx, ROOT, (false, false), (0, 0)), home);
        page.update_in(cx, |p, window, cx| p.zoom_to(a, window, cx));
        let first = check(cx, a, (true, false), (0, 0));
        cx.simulate_click(back, Default::default());
        assert_eq!(check(cx, ROOT, (false, true), (1, 0)), home);
        cx.simulate_click(forward, Default::default());
        assert_eq!(check(cx, a, (true, false), (1, 1)), first);
        cx.simulate_click(back, Default::default());
        assert_eq!(check(cx, ROOT, (false, true), (2, 1)), home);

        page.update_in(cx, |p, window, cx| p.zoom_to(b, window, cx));
        let second = check(cx, b, (true, false), (2, 1));
        cx.simulate_click(forward, Default::default());
        assert_eq!(check(cx, b, (true, false), (2, 1)), second);
        cx.simulate_click(back, Default::default());
        assert_eq!(check(cx, ROOT, (false, true), (3, 1)), home);
        cx.simulate_click(forward, Default::default());
        assert_eq!(check(cx, b, (true, false), (3, 2)), second);
    }

    #[gpui::test]
    fn sidebar_clicks_expand_locally_navigate_and_return_focus_from_the_drawer(cx: &mut gpui::TestAppContext) {
        use crate::config::AppConfig;
        use flowie_doc::Workspace;
        use flowie_ui::platform;
        use gpui::{point, px, size};

        cx.update(|cx| {
            platform::install_platform(platform::create_host(), cx);
            ThemeRegistry::with_custom(&[]).install(cx);
        });
        let mut tree = Tree::new();
        let project = tree.create_at(ROOT, 0, "Project");
        let tasks = tree.create_at(project, 0, "Tasks");
        tree.create_at(tasks, 0, "Leaf");
        tree.set_collapsed(project, true);
        drop(tree.take_journal());
        let revision = tree.revision();
        let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
        let mut cfg = AppConfig::default();
        cfg.fonts.ui_size = 13;
        cfg.sidebar_open = true;
        let config = cx.new(|_| ConfigStore::new(cfg));
        // Closing the drawer changes only the host's in-memory config. Never
        // route that event to the file service's persistence subscription.
        let idle = cx.new(|_| ConfigStore::new(AppConfig::default()));
        let (_tx, rx) = futures::channel::mpsc::unbounded();
        let files = cx.new(|cx| FileService::new(std::path::PathBuf::new(), None, idle, rx, cx));
        let (host, cx) = cx.add_window_view(|_, cx| PageHost::new(session, config, files, ROOT, HashMap::new(), false, None, cx));
        let check = |cx: &mut gpui::VisualTestContext, route, expanded, open| {
            cx.run_until_parked();
            cx.update(|window, app| {
                let h = host.read(app);
                assert_eq!(h.active_route(app), PageRoute::Node(route));
                assert_eq!(h.sidebar.is_expanded(project), expanded);
                assert_eq!(h.config.read(app).config().sidebar_open, open);
                let ws = &h.session.read(app).ws;
                assert!(ws.tree.node(project).collapsed);
                assert_eq!(ws.tree.revision(), revision);
                assert!(!ws.history.can_undo());
                h.node_page.read(app).focus.is_focused(window)
            })
        };

        // Standalone host at UI 13: 38px unified sidebar top bar + search box
        // + 4px list inset, followed by 30px rows: Outline, Home, Project, then Tasks.
        let top_h = flowie_ui::components::page_chrome::CHROME_H_BASE;
        let list_top = top_h + f32::from(flowie_ui::components::sidebar::SidebarRail::search_box_outer_height(Theme::light())) + 4.;
        let item_h = f32::from(flowie_ui::components::sidebar::SidebarRail::item_height(Theme::light()));
        cx.simulate_resize(size(px(1280.), px(800.)));
        check(cx, ROOT, false, true);
        cx.simulate_click(point(px(24.), px(list_top + item_h * 2.5)), Default::default());
        check(cx, ROOT, true, true);
        assert!(!host.read_with(cx, |h, _| h.can_back()), "the chevron must not open the row");
        cx.simulate_click(point(px(90.), px(list_top + item_h * 3.5)), Default::default());
        assert!(check(cx, tasks, true, true));
        assert!(host.read_with(cx, |h, _| h.can_back()));

        cx.simulate_resize(size(px(390.), px(844.)));
        assert!(!check(cx, tasks, true, true), "the drawer must own focus while open");
        assert!(cx.update(|window, app| window.focused(app).is_some()));
        cx.simulate_click(point(px(90.), px(list_top + item_h * 1.5)), Default::default());
        assert!(check(cx, ROOT, true, false), "Home should dismiss the drawer and focus the page");
    }

    #[gpui::test]
    fn desktop_sidebar_motion_locks_outline_column_and_respects_reduced_motion(cx: &mut gpui::TestAppContext) {
        use crate::config::AppConfig;
        use flowie_doc::Workspace;
        use flowie_ui::config::ContentWidth;
        use flowie_ui::platform;
        use gpui::{px, size};

        cx.update(|cx| {
            platform::install_platform(platform::create_host(), cx);
            ThemeRegistry::with_custom(&[]).install(cx);
        });

        let mut tree = Tree::new();
        let proj = tree.create_at(ROOT, 0, "Project with a long line that wraps when the column changes width");
        tree.create_at(proj, 0, "Child bullet inside project");
        let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
        let mut cfg = AppConfig::default();
        cfg.content_width = ContentWidth::Full;
        cfg.sidebar_open = false;
        let config = cx.new(|_| ConfigStore::new(cfg));
        let (_tx, rx) = futures::channel::mpsc::unbounded();
        let files = cx.new(|cx| FileService::new(std::path::PathBuf::new(), None, config.clone(), rx, cx));

        let (host, vcx) = cx.add_window_view(|_, cx| PageHost::new(session, config.clone(), files, ROOT, HashMap::new(), false, None, cx));
        vcx.simulate_resize(size(px(960.), px(640.)));
        vcx.update(|window, cx| window.draw(cx).clear(cx));

        // Initial settled state: zero animation running, no motion width lock.
        host.read_with(vcx, |h, cx| {
            assert!(!h.is_sidebar_animating());
            assert!(h.node_page.read(cx).sidebar_motion_width.is_none());
        });

        // Opening desktop sidebar locks outline target pane width immediately on Frame 0 so text does not reflow per frame.
        vcx.update(|_, cx| {
            config.update(cx, |s, cx| s.toggle_sidebar(cx));
        });
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        let locked_w = host.read_with(vcx, |h, cx| {
            assert!(h.is_sidebar_animating(), "desktop sidebar open should animate");
            h.node_page.read(cx).sidebar_motion_width
        });
        let expected_w = 960.0 - config.read_with(vcx, |s, _| s.config().effective_sidebar_width(1.0, 960.0));
        assert_eq!(locked_w, Some(expected_w), "outline pane width must lock to settled target during tween");

        // Drawing another frame keeps the exact same locked width without churning heights.column.
        let col_frame_0 = host.read_with(vcx, |h, cx| h.node_page.read(cx).heights.column);
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        let col_frame_1 = host.read_with(vcx, |h, cx| h.node_page.read(cx).heights.column);
        assert_eq!(col_frame_0, col_frame_1, "outline column must not reflow between tween frames");

        // Reduced motion snaps immediately with zero running tween.
        vcx.update(|_, cx| cx.set_reduce_motion(true));
        vcx.update(|_, cx| {
            config.update(cx, |s, cx| s.toggle_sidebar(cx));
        });
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        host.read_with(vcx, |h, cx| {
            assert!(!h.is_sidebar_animating(), "reduced motion must snap desktop sidebar immediately");
            assert!(h.node_page.read(cx).sidebar_motion_width.is_none());
        });
    }

    #[gpui::test]
    fn narrow_drawer_owns_focus_on_frame_zero_and_returns_it_on_close(cx: &mut gpui::TestAppContext) {
        use crate::config::AppConfig;
        use flowie_doc::Workspace;
        use flowie_ui::platform;
        use gpui::{px, size};

        cx.update(|cx| {
            platform::install_platform(platform::create_host(), cx);
            ThemeRegistry::with_custom(&[]).install(cx);
        });

        let mut tree = Tree::new();
        let proj = tree.create_at(ROOT, 0, "Project");
        tree.create_at(proj, 0, "Leaf");
        let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
        let mut cfg = AppConfig::default();
        cfg.sidebar_open = false;
        let config = cx.new(|_| ConfigStore::new(cfg));
        let (_tx, rx) = futures::channel::mpsc::unbounded();
        let files = cx.new(|cx| FileService::new(std::path::PathBuf::new(), None, config.clone(), rx, cx));

        let (host, vcx) = cx.add_window_view(|_, cx| PageHost::new(session, config.clone(), files, ROOT, HashMap::new(), false, None, cx));
        vcx.simulate_resize(size(px(480.), px(720.)));
        vcx.update(|window, cx| {
            host.update(cx, |h, cx| h.focus_active(window, cx));
            window.draw(cx).clear(cx);
        });
        assert!(vcx.update(|window, cx| host.read(cx).node_page.read(cx).focus.is_focused(window)));

        // Open narrow drawer -> Frame 0 is already animating AND owns focus immediately.
        vcx.update(|_, cx| {
            config.update(cx, |s, cx| s.toggle_sidebar(cx));
        });
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        host.read_with(vcx, |h, _| {
            assert!(h.is_sidebar_animating(), "narrow drawer open should animate");
        });
        let drawer_focused =
            vcx.update(|window, cx| !host.read(cx).node_page.read(cx).focus.is_focused(window) && window.focused(cx).is_some());
        assert!(drawer_focused, "frame 0 of narrow drawer open must already move focus to the drawer");

        // Escape on Frame 0 must not be swallowed — it dismisses the drawer and restores focus to the outline immediately.
        vcx.simulate_keystrokes("escape");
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });
        assert!(!config.read_with(vcx, |s, _| s.config().sidebar_open));
        let outline_focused = vcx.update(|window, cx| host.read(cx).node_page.read(cx).focus.is_focused(window));
        assert!(outline_focused, "frame 0 of narrow drawer close must immediately return focus to the outline");
    }

    #[gpui::test]
    fn sidebar_toggle_update_dot_shows_only_on_desktop_when_collapsed_or_narrow(cx: &mut gpui::TestAppContext) {
        use crate::config::AppConfig;
        use crate::services::updater::{UpdateRelease, UpdateState};
        use flowie_doc::Workspace;
        use flowie_ui::config::sidebar_drawer_width;
        use flowie_ui::platform::{self, UpdateKind};

        cx.update(|cx| {
            platform::install_platform(platform::create_host(), cx);
            ThemeRegistry::with_custom(&[]).install(cx);
        });
        assert!(!platform::PlatformCapabilities { update_kind: UpdateKind::Web, ..platform::create_host().capabilities().clone() }
            .supports_desktop_update_badge());
        assert!(platform::PlatformCapabilities { update_kind: UpdateKind::Desktop, ..platform::create_host().capabilities().clone() }
            .supports_desktop_update_badge());

        let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
        let mut cfg = AppConfig::default();
        cfg.sidebar_open = true;
        let config = cx.new(|_| ConfigStore::new(cfg));
        let (_tx, rx) = futures::channel::mpsc::unbounded();
        let files = cx.new(|cx| FileService::new(std::path::PathBuf::new(), None, config.clone(), rx, cx));
        let updater = cx.new(|_| UpdateService::new(config.clone()));
        let (host, vcx) = cx.add_window_view(|_, cx| {
            let mut h = PageHost::new(session, config.clone(), files, ROOT, HashMap::new(), false, None, cx);
            h.set_updater(updater.clone(), cx);
            h
        });
        vcx.run_until_parked();

        let dot_for = |win_w: f32, vcx: &gpui::VisualTestContext| {
            host.read_with(vcx, |h, cx| {
                let open = h.config.read(cx).config().sidebar_open;
                let in_drawer = sidebar_drawer_width(1.0, win_w).is_some();
                let desktop_visible = open && !in_drawer;
                h.node_page.read(cx).show_sidebar_update_dot(desktop_visible, cx)
            })
        };

        // Idle -> no dot anywhere.
        assert!(!dot_for(1280.0, vcx));
        assert!(!dot_for(390.0, vcx));

        // Available update -> hidden while wide sidebar is open, shown in narrow-window mode or when collapsed.
        updater.update(vcx, |u, cx| {
            u.state = UpdateState::Available {
                release: UpdateRelease {
                    version: "9.9.0".into(),
                    tag: "v9.9.0".into(),
                    date: "2026-12-14".into(),
                    prerelease: false,
                    url: "https://flowie.org/changelog/#v9.9.0".into(),
                    notes_en: String::new(),
                    notes_zh: String::new(),
                    history: Vec::new(),
                    asset: None,
                },
                manual: false,
            };
            cx.emit(UpdateEvent::StateChanged);
            cx.notify();
        });
        vcx.run_until_parked();

        assert!(!dot_for(1280.0, vcx), "wide open sidebar already shows the dock update pill");
        assert!(dot_for(390.0, vcx), "narrow-window mode must show update dot on top-bar sidebar toggle");

        config.update(vcx, |store, cx| store.toggle_sidebar(cx));
        vcx.run_until_parked();
        assert!(dot_for(1280.0, vcx), "collapsed wide sidebar must show update dot on top-bar sidebar toggle");

        // Skipping that release clears the dot.
        updater.update(vcx, |u, cx| u.skip_version("9.9.0".into(), cx));
        vcx.run_until_parked();
        assert!(!dot_for(1280.0, vcx));
        assert!(!dot_for(390.0, vcx));
    }

    #[gpui::test]
    fn settings_sidebar_auto_expands_reuses_rail_and_preserves_home_sidebar_state(cx: &mut gpui::TestAppContext) {
        use crate::command_schema::SettingsTabId;
        use crate::config::AppConfig;
        use flowie_doc::Workspace;
        use flowie_ui::platform;
        use gpui::{point, px, size};

        cx.update(|cx| {
            platform::install_platform(platform::create_host(), cx);
            ThemeRegistry::with_custom(&[]).install(cx);
        });

        let mut tree = Tree::new();
        let proj = tree.create_at(ROOT, 0, "Project");
        let sub = tree.create_at(proj, 0, "Sub");
        tree.create_at(sub, 0, "Leaf");

        let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
        let mut cfg = AppConfig::default();
        cfg.fonts.ui_size = 13;
        cfg.sidebar_open = false;
        let config = cx.new(|_| ConfigStore::new(cfg));
        let (_tx, rx) = futures::channel::mpsc::unbounded();
        let files = cx.new(|cx| FileService::new(std::path::PathBuf::new(), None, config.clone(), rx, cx));

        let (host, vcx) = cx.add_window_view(|_, cx| PageHost::new(session, config.clone(), files, sub, HashMap::new(), false, None, cx));
        vcx.simulate_resize(size(px(1200.), px(760.)));
        vcx.run_until_parked();

        // Home starts with outline sidebar closed (`sidebar_open = false`) and `proj` locally expanded.
        host.read_with(vcx, |h, cx| {
            assert!(!h.config.read(cx).config().sidebar_open);
            assert!(h.sidebar.is_expanded(proj));
        });

        // Opening Settings auto-expands the Settings navigation sidebar without mutating `config.sidebar_open`.
        host.update_in(vcx, |h, window, cx| {
            h.navigate(PageRoute::Settings(SettingsTabId::General), Some(window), cx);
        });
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            let h = host.read(cx);
            assert!(h.is_settings_sidebar_open(window, cx), "Settings sidebar must auto-expand on desktop");
            assert!(!h.config.read(cx).config().sidebar_open, "Home sidebar preference must remain false");
            let settings = h.active_settings().unwrap();
            assert!(settings.read(cx).sidebar_chrome.desktop_sidebar_visible);
            assert_eq!(settings.read(cx).sidebar_chrome.desktop_sidebar_width, 240.0);
        });

        // Click Appearance in the Paper Settings sidebar (row 2: 0=Options heading, 1=General, 2=Appearance).
        let top_h = flowie_ui::components::page_chrome::CHROME_H_BASE;
        let search_h = f32::from(Theme::light().control.row()) + 12.0;
        let item_h = f32::from(flowie_ui::components::sidebar::SidebarRail::item_height(Theme::light()));
        let list_top = top_h + search_h + 4.0;
        vcx.simulate_click(point(px(90.), px(list_top + item_h * 2.5)), Default::default());
        vcx.run_until_parked();
        host.read_with(vcx, |h, cx| {
            assert_eq!(h.active_route(cx), PageRoute::Settings(SettingsTabId::Appearance));
        });

        // Clicking Settings in the bottom dock while already in Settings keeps the current tab without duplicate navigation.
        vcx.simulate_click(point(px(21.), px(760. - 18.)), Default::default());
        vcx.run_until_parked();
        host.read_with(vcx, |h, cx| {
            assert_eq!(h.active_route(cx), PageRoute::Settings(SettingsTabId::Appearance));
        });

        // Returning to the outline keeps `sidebar_open = false` and `proj` expanded.
        host.update_in(vcx, |h, window, cx| {
            assert!(h.go_back(Some(window), cx));
        });
        vcx.run_until_parked();
        host.read_with(vcx, |h, cx| {
            assert_eq!(h.active_route(cx), PageRoute::Node(sub));
            assert!(!h.config.read(cx).config().sidebar_open);
            assert!(h.sidebar.is_expanded(proj));
        });

        // Conversely, if Home had `sidebar_open = true` and the user collapses Settings's sidebar,
        // returning to Home preserves `sidebar_open = true`.
        config.update(vcx, |s, cx| {
            s.toggle_sidebar(cx);
        });
        vcx.run_until_parked();
        host.update_in(vcx, |h, window, cx| {
            h.navigate(PageRoute::Settings(SettingsTabId::General), Some(window), cx);
            let open = h.run_command(&CommandId::new("nav.toggle_sidebar"), &CommandArgs::default(), window, cx).unwrap();
            assert!(!open);
            h.settle_motion(cx);
        });
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            let h = host.read(cx);
            assert!(!h.is_settings_sidebar_open(window, cx));
            assert!(h.config.read(cx).config().sidebar_open, "collapsing Settings sidebar must not collapse Home sidebar");
        });
        host.update_in(vcx, |h, window, cx| {
            assert!(h.go_back(Some(window), cx));
        });
        vcx.run_until_parked();
        host.read_with(vcx, |h, cx| {
            assert!(h.is_node_active(cx));
            assert!(h.config.read(cx).config().sidebar_open);
            assert!(h.sidebar.is_expanded(proj));
        });
    }

    #[gpui::test]
    fn settings_sidebar_narrow_drawer_opens_navigates_and_dismisses_cleanly(cx: &mut gpui::TestAppContext) {
        use crate::command_schema::SettingsTabId;
        use crate::config::AppConfig;
        use flowie_doc::Workspace;
        use flowie_ui::platform;
        use gpui::{point, px, size};

        cx.update(|cx| {
            platform::install_platform(platform::create_host(), cx);
            ThemeRegistry::with_custom(&[]).install(cx);
        });

        let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
        let mut cfg = AppConfig::default();
        cfg.fonts.ui_size = 13;
        let config = cx.new(|_| ConfigStore::new(cfg));
        let (_tx, rx) = futures::channel::mpsc::unbounded();
        let files = cx.new(|cx| FileService::new(std::path::PathBuf::new(), None, config, rx, cx));

        let (host, vcx) = cx.add_window_view(|_, cx| {
            PageHost::new(session, cx.new(|_| ConfigStore::new(AppConfig::default())), files, ROOT, HashMap::new(), false, None, cx)
        });
        vcx.simulate_resize(size(px(390.), px(680.)));
        vcx.run_until_parked();

        host.update_in(vcx, |h, window, cx| {
            h.navigate(PageRoute::Settings(SettingsTabId::General), Some(window), cx);
        });
        vcx.run_until_parked();

        // Narrow window leaves the form unobscured initially, with `[sidebar-toggle, back, forward]` in the top bar.
        vcx.update(|window, cx| {
            let h = host.read(cx);
            assert!(!h.is_settings_sidebar_open(window, cx));
            let settings = h.active_settings().unwrap();
            assert!(!settings.read(cx).sidebar_chrome.desktop_sidebar_visible);
        });

        // Clicking top-bar `sidebar-toggle` opens the narrow Settings drawer and focuses search.
        let left_pad = flowie_ui::components::page_chrome::traffic_reserve_for(cfg!(target_os = "macos"), false, 1.0);
        vcx.simulate_click(point(px(left_pad + 14.), px(19.)), Default::default());
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            let h = host.read(cx);
            assert!(h.is_settings_sidebar_open(window, cx));
            let settings = h.active_settings().unwrap();
            assert!(settings.read(cx).search_field.read(cx).is_focused(window));
        });

        // Arrow down + Enter selects Appearance, dismisses the narrow drawer, and returns focus to Settings.
        vcx.simulate_keystrokes("down");
        vcx.run_until_parked();
        vcx.simulate_keystrokes("enter");
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            let h = host.read(cx);
            assert_eq!(h.active_route(cx), PageRoute::Settings(SettingsTabId::Appearance));
            assert!(!h.is_settings_sidebar_open(window, cx));
        });

        // Re-opening via `search.find`, previewing Editor, and pressing Escape cancels back to Appearance without leaving Settings.
        host.update_in(vcx, |h, window, cx| {
            h.run_command(&CommandId::new("search.find"), &CommandArgs::default(), window, cx).unwrap();
        });
        vcx.run_until_parked();
        vcx.simulate_keystrokes("down");
        vcx.run_until_parked();
        host.update_in(vcx, |h, window, cx| {
            h.run_command(&CommandId::new("search.escape"), &CommandArgs::default(), window, cx).unwrap();
        });
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            let h = host.read(cx);
            assert_eq!(h.active_route(cx), PageRoute::Settings(SettingsTabId::Appearance));
            assert!(!h.is_settings_sidebar_open(window, cx));
        });
    }

    #[gpui::test]
    fn auxiliary_motion_only_enters_new_pages_and_never_delays_focus(cx: &mut gpui::TestAppContext) {
        use crate::config::AppConfig;
        use flowie_doc::Workspace;
        use flowie_ui::platform;

        cx.update(|cx| {
            platform::install_platform(platform::create_host(), cx);
            ThemeRegistry::with_custom(&[]).install(cx);
        });
        let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
        let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
        let (_tx, rx) = futures::channel::mpsc::unbounded();
        let files = cx.new(|cx| FileService::new(std::path::PathBuf::new(), None, config.clone(), rx, cx));
        let (host, vcx) = cx.add_window_view(|window, cx| {
            let mut h = PageHost::new(session, config, files, ROOT, HashMap::new(), false, None, cx);
            h.navigate(PageRoute::WhatsNew, Some(window), cx);
            assert!(h.active_whats_new().unwrap().read(cx).body_motion.sample_at(0.0, false).is_settled());
            h
        });
        vcx.update(|window, cx| window.draw(cx).clear(cx));
        host.update_in(vcx, |h, window, cx| {
            // Inspect the requested transition before the next paint, independent of wall time.
            let reduced = prefers_reduced_motion(cx);
            let first = anim::PAGE.enter_frame(0.0, reduced);
            h.navigate(PageRoute::Trash, Some(window), cx);
            let trash = h.active_trash().unwrap();
            assert_eq!(trash.read(cx).body_motion.sample_at(0.0, false), first);
            let focus = window.focused(cx).expect("Trash takes focus on activation");
            h.settle_motion(cx);
            h.navigate(PageRoute::Trash, Some(window), cx);
            assert!(trash.read(cx).body_motion.sample_at(0.0, false).is_settled());
            assert!(focus.is_focused(window));

            h.navigate(PageRoute::WhatsNew, None, cx);
            h.flush_pending_restore(window, cx);
            let notes = h.active_whats_new().unwrap();
            assert_eq!(notes.read(cx).body_motion.sample_at(0.0, false), first);
            h.settle_motion(cx);
            assert!(notes.read(cx).body_motion.sample_at(0.0, false).is_settled());

            h.navigate(PageRoute::Settings(SettingsTabId::General), Some(window), cx);
            let settings = h.active_settings().unwrap();
            assert_eq!(settings.read(cx).body_motion.sample_at(0.0, false), first);
            h.navigate(PageRoute::Settings(SettingsTabId::Editor), Some(window), cx);
            assert_eq!(settings.read(cx).body_motion.sample_at(0.0, false), anim::TAB.enter_frame(0.0, reduced));
            assert!(h.go_back(Some(window), cx));
            assert!(h.active_whats_new().unwrap().read(cx).body_motion.sample_at(0.0, false).is_settled());
            assert!(h.go_forward(Some(window), cx));
            assert_eq!(h.active_route(cx), PageRoute::Settings(SettingsTabId::Editor));
            assert!(h.active_settings().unwrap().read(cx).body_motion.sample_at(0.0, false).is_settled());

            cx.set_reduce_motion(true);
            h.navigate(PageRoute::Trash, Some(window), cx);
            assert!(h.active_trash().unwrap().read(cx).body_motion.sample_at(0.0, false).is_settled());
        });
    }

    #[gpui::test]
    fn sidebar_scrolls_to_a_page_opened_elsewhere_but_not_to_its_own_rows(cx: &mut gpui::TestAppContext) {
        use crate::config::AppConfig;
        use flowie_doc::Workspace;
        use flowie_ui::platform;
        use gpui::{px, size};

        cx.update(|cx| {
            platform::install_platform(platform::create_host(), cx);
            ThemeRegistry::with_custom(&[]).install(cx);
        });
        let mut tree = Tree::new();
        let pages: Vec<NodeId> = (0..60)
            .map(|ix| {
                let page = tree.create_at(ROOT, ix, &format!("Page {ix}"));
                tree.create_at(page, 0, "Child");
                page
            })
            .collect();
        tree.set_star(pages[59], "Page 59".into());
        let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
        let mut cfg = AppConfig::default();
        cfg.sidebar_open = true;
        let config = cx.new(|_| ConfigStore::new(cfg));
        let (_tx, rx) = futures::channel::mpsc::unbounded();
        let files = cx.new(|cx| FileService::new(std::path::PathBuf::new(), None, config.clone(), rx, cx));
        let (host, cx) = cx.add_window_view(|_, cx| PageHost::new(session, config, files, pages[0], HashMap::new(), false, None, cx));
        cx.simulate_resize(size(px(1200.), px(640.)));
        let settle = |cx: &mut gpui::VisualTestContext| {
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));
            host.read_with(cx, |h, _| h.sidebar.scroll_handle().0.borrow().base_handle.offset().y)
        };
        assert_eq!(settle(cx), px(0.));

        // A favourite is already under the pointer, though the same page is far below in the outline.
        host.update_in(cx, |h, window, cx| h.open_sidebar_page(pages[59], window, cx));
        assert_eq!(settle(cx), px(0.));

        host.update_in(cx, |h, window, cx| h.navigate(PageRoute::Node(pages[40]), Some(window), cx));
        let followed = settle(cx);
        assert!(followed < px(-100.), "the current page is out of view: {followed:?}");
        // A page already in view leaves the list alone, and so does scrolling away by hand.
        host.update_in(cx, |h, window, cx| h.navigate(PageRoute::Node(pages[38]), Some(window), cx));
        assert_eq!(settle(cx), followed);
        host.read_with(cx, |h, _| h.sidebar.scroll_handle().scroll_to_item(0, gpui::ScrollStrategy::Top));
        host.update(cx, |_, cx| cx.notify());
        assert_eq!(settle(cx), px(0.));
    }

    #[gpui::test]
    fn builtin_pages_share_outline_sidebar_across_open_closed_width_scroll_and_navigation(cx: &mut gpui::TestAppContext) {
        use crate::command_schema::SettingsTabId;
        use crate::config::AppConfig;
        use flowie_doc::Workspace;
        use flowie_ui::platform;
        use gpui::{point, px, size, Modifiers, MouseButton, ScrollStrategy};

        cx.update(|cx| {
            platform::install_platform(platform::create_host(), cx);
            ThemeRegistry::with_custom(&[]).install(cx);
        });

        let mut tree = Tree::new();
        let starred_page = tree.create_at(ROOT, 0, "Starred target");
        tree.create_at(starred_page, 0, "Starred child");
        tree.set_star(starred_page, "Starred target".into());

        let project = tree.create_at(ROOT, 1, "Project");
        let tasks = tree.create_at(project, 0, "Tasks");
        tree.create_at(tasks, 0, "Task leaf");

        for ix in 0..28 {
            let folder = tree.create_at(ROOT, 2 + ix, &format!("Folder {ix}"));
            tree.create_at(folder, 0, "Child");
        }

        let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
        let mut cfg = AppConfig::default();
        cfg.fonts.ui_size = 13;
        cfg.sidebar_open = true;
        cfg.sidebar_width = 276;
        let config = cx.new(|_| ConfigStore::new(cfg));
        let (_tx, rx) = futures::channel::mpsc::unbounded();
        let files = cx.new(|cx| FileService::new(std::path::PathBuf::new(), None, config.clone(), rx, cx));

        let (host, vcx) =
            cx.add_window_view(|_, cx| PageHost::new(session.clone(), config.clone(), files, tasks, HashMap::new(), false, None, cx));
        vcx.simulate_resize(size(px(1200.), px(640.)));
        vcx.update(|window, cx| window.draw(cx).clear(cx));

        // Scroll the outline sidebar down and record its exact offset before entering built-in pages.
        host.read_with(vcx, |h, _| {
            h.sidebar.scroll_handle().scroll_to_item(18, ScrollStrategy::Top);
        });
        vcx.update(|window, cx| window.draw(cx).clear(cx));
        let saved_scroll_y = host.read_with(vcx, |h, _| h.sidebar.scroll_handle().0.borrow().base_handle.offset().y);
        assert!(saved_scroll_y < px(-100.), "outline sidebar should have a non-zero scroll offset: {saved_scroll_y:?}");

        // Enter Trash and What's New: open state, width, tree expansion, and scroll offset stay intact,
        // and What's New never replaces the user's outline in the sidebar or overlaps content.
        for route in [PageRoute::Trash, PageRoute::WhatsNew] {
            host.update_in(vcx, |h, window, cx| h.navigate(route, Some(window), cx));
            vcx.run_until_parked();
            vcx.update(|window, cx| window.draw(cx).clear(cx));
            vcx.update(|window, cx| {
                let h = host.read(cx);
                assert_eq!(h.active_route(cx), route);
                assert!(h.config.read(cx).config().sidebar_open);
                assert_eq!(h.config.read(cx).config().sidebar_width, 276);
                assert!(h.sidebar.is_expanded(project));
                assert_eq!(h.sidebar.scroll_handle().0.borrow().base_handle.offset().y, saved_scroll_y);
                if let Some(trash) = h.active_trash() {
                    assert!(trash.read(cx).sidebar_chrome.desktop_sidebar_visible);
                    assert_eq!(trash.read(cx).sidebar_chrome.desktop_sidebar_width, 276.0);
                }
                if let Some(wn) = h.active_whats_new() {
                    assert!(wn.read(cx).sidebar_chrome.desktop_sidebar_visible);
                    let wn_np = wn.read(cx).node_page.clone();
                    assert_ne!(wn.read(cx).session.entity_id(), h.session.entity_id(), "What's New owns an isolated tree");
                    assert_eq!(f32::from(window.viewport_size().width) - 276.0, 924.0);
                    assert!(wn_np.read(cx).shares_host_sidebar);
                }
            });
        }

        // Drag resize handle on What's New from 276px to 304px -> commits width across pages.
        vcx.simulate_mouse_down(point(px(276.), px(220.)), MouseButton::Left, Modifiers::default());
        vcx.simulate_mouse_move(point(px(304.), px(220.)), MouseButton::Left, Modifiers::default());
        vcx.simulate_mouse_up(point(px(304.), px(220.)), MouseButton::Left, Modifiers::default());
        vcx.run_until_parked();
        assert_eq!(config.read_with(vcx, |s, _| s.config().sidebar_width), 304);

        // Scroll sidebar back to top so rows 0..6 are visible:
        // 0=Starred header, 1=Starred(starred_page), 2=Outline header, 3=Home, 4=Starred target, 5=Project, 6=Tasks.
        host.read_with(vcx, |h, _| {
            h.sidebar.scroll_handle().scroll_to_item(0, ScrollStrategy::Top);
        });
        vcx.update(|window, cx| window.draw(cx).clear(cx));

        let top_h = flowie_ui::components::page_chrome::CHROME_H_BASE;
        let list_top = top_h + f32::from(flowie_ui::components::sidebar::SidebarRail::search_box_outer_height(Theme::light())) + 4.;
        let item_h = f32::from(flowie_ui::components::sidebar::SidebarRail::item_height(Theme::light()));

        // Clicking the SAME node (`Tasks`, row 6) while on What's New exits What's New back to `Node(tasks)`.
        vcx.simulate_click(point(px(90.), px(list_top + item_h * 6.5)), Modifiers::default());
        vcx.run_until_parked();
        host.read_with(vcx, |h, cx| {
            assert_eq!(h.active_route(cx), PageRoute::Node(tasks));
        });

        // Back returns to What's New; clicking Starred item (row 1) exits What's New to `Node(starred_page)`.
        host.update_in(vcx, |h, window, cx| assert!(h.go_back(Some(window), cx)));
        vcx.run_until_parked();
        host.read_with(vcx, |h, cx| assert_eq!(h.active_route(cx), PageRoute::WhatsNew));
        vcx.simulate_click(point(px(90.), px(list_top + item_h * 1.5)), Modifiers::default());
        vcx.run_until_parked();
        host.read_with(vcx, |h, cx| assert_eq!(h.active_route(cx), PageRoute::Node(starred_page)));

        // Navigate to Trash; clicking Home (row 3) exits Trash to `Node(ROOT)`.
        host.update_in(vcx, |h, window, cx| h.navigate(PageRoute::Trash, Some(window), cx));
        vcx.run_until_parked();
        vcx.simulate_click(point(px(90.), px(list_top + item_h * 3.5)), Modifiers::default());
        vcx.run_until_parked();
        host.read_with(vcx, |h, cx| assert_eq!(h.active_route(cx), PageRoute::Node(ROOT)));

        // Back to Trash -> toggle sidebar closed (`sidebar_open = false`): closed state persists across Trash, What's New, and Node,
        // while Settings still auto-expands its categories independently.
        host.update_in(vcx, |h, window, cx| assert!(h.go_back(Some(window), cx)));
        vcx.run_until_parked();
        host.update_in(vcx, |h, window, cx| {
            h.toggle_active_sidebar(window, cx);
            h.settle_motion(cx);
        });
        vcx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(!config.read_with(vcx, |s, _| s.config().sidebar_open));
        host.read_with(vcx, |h, cx| {
            assert!(!h.active_trash().unwrap().read(cx).sidebar_chrome.desktop_sidebar_visible);
        });

        host.update_in(vcx, |h, window, cx| h.navigate(PageRoute::Settings(SettingsTabId::General), Some(window), cx));
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            let h = host.read(cx);
            assert!(h.is_settings_sidebar_open(window, cx), "Settings still auto-expands its section rail");
            assert!(!h.config.read(cx).config().sidebar_open, "shared outline sidebar remains closed");
        });

        host.update_in(vcx, |h, window, cx| assert!(h.go_back(Some(window), cx)));
        vcx.run_until_parked();
        host.read_with(vcx, |h, cx| {
            assert_eq!(h.active_route(cx), PageRoute::Trash);
            assert!(!h.config.read(cx).config().sidebar_open);
            assert_eq!(h.config.read(cx).config().sidebar_width, 304);
            assert!(h.sidebar.is_expanded(project));
        });
    }

    #[gpui::test]
    fn builtin_pages_share_narrow_drawer_open_dismiss_and_exit_navigation(cx: &mut gpui::TestAppContext) {
        use crate::config::AppConfig;
        use flowie_doc::Workspace;
        use flowie_ui::platform;
        use gpui::{point, px, size};

        cx.update(|cx| {
            platform::install_platform(platform::create_host(), cx);
            ThemeRegistry::with_custom(&[]).install(cx);
        });

        let mut tree = Tree::new();
        let proj = tree.create_at(ROOT, 0, "Project");
        tree.create_at(proj, 0, "Child");
        let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
        let mut cfg = AppConfig::default();
        cfg.fonts.ui_size = 13;
        cfg.sidebar_open = false;
        let config = cx.new(|_| ConfigStore::new(cfg));
        let idle = cx.new(|_| ConfigStore::new(AppConfig::default()));
        let (_tx, rx) = futures::channel::mpsc::unbounded();
        let files = cx.new(|cx| FileService::new(std::path::PathBuf::new(), None, idle, rx, cx));

        let (host, vcx) = cx.add_window_view(|_, cx| PageHost::new(session, config.clone(), files, proj, HashMap::new(), false, None, cx));
        vcx.simulate_resize(size(px(420.), px(720.)));
        vcx.run_until_parked();

        host.update_in(vcx, |h, window, cx| h.navigate(PageRoute::Trash, Some(window), cx));
        vcx.run_until_parked();

        // Click top-bar `sidebar-toggle` on Trash -> opens narrow OutlineSidebar drawer.
        let left_pad = flowie_ui::components::page_chrome::traffic_reserve_for(cfg!(target_os = "macos"), false, 1.0);
        vcx.simulate_click(point(px(left_pad + 14.), px(19.)), Default::default());
        vcx.run_until_parked();
        assert!(config.read_with(vcx, |s, _| s.config().sidebar_open));

        // Escape dismisses the narrow drawer without leaving Trash.
        vcx.simulate_keystrokes("escape");
        vcx.run_until_parked();
        host.read_with(vcx, |h, cx| {
            assert_eq!(h.active_route(cx), PageRoute::Trash);
            assert!(!h.config.read(cx).config().sidebar_open);
        });

        // Draining the executor does not advance the closing slide. Finish it
        // and redraw so the old drawer cannot intercept the next page's click.
        host.update(vcx, |h, cx| h.settle_motion(cx));
        vcx.update(|window, cx| window.draw(cx).clear(cx));

        // Open narrow drawer on What's New, settle slide animation, and click Home -> dismisses drawer and exits What's New to `Node(ROOT)`.
        host.update_in(vcx, |h, window, cx| h.navigate(PageRoute::WhatsNew, Some(window), cx));
        vcx.run_until_parked();
        vcx.simulate_click(point(px(left_pad + 14.), px(19.)), Default::default());
        vcx.run_until_parked();
        assert!(config.read_with(vcx, |s, _| s.config().sidebar_open));
        host.update(vcx, |h, cx| h.settle_motion(cx));
        vcx.update(|window, cx| window.draw(cx).clear(cx));

        let top_h = flowie_ui::components::page_chrome::CHROME_H_BASE;
        let list_top = top_h + f32::from(flowie_ui::components::sidebar::SidebarRail::search_box_outer_height(Theme::light())) + 4.;
        let item_h = f32::from(flowie_ui::components::sidebar::SidebarRail::item_height(Theme::light()));
        vcx.simulate_click(point(px(90.), px(list_top + item_h * 1.5)), Default::default());
        vcx.run_until_parked();
        host.read_with(vcx, |h, cx| {
            assert_eq!(h.active_route(cx), PageRoute::Node(ROOT));
            assert!(!h.config.read(cx).config().sidebar_open);
        });
    }

    #[gpui::test]
    fn narrow_window_starting_with_open_drawer_draws_first_frame_and_respects_modal_focus(cx: &mut gpui::TestAppContext) {
        use crate::config::AppConfig;
        use flowie_doc::Workspace;
        use flowie_ui::platform;
        use gpui::{px, size};

        cx.update(|cx| {
            platform::install_platform(platform::create_host(), cx);
            ThemeRegistry::with_custom(&[]).install(cx);
        });

        let mut tree = Tree::new();
        let proj = tree.create_at(ROOT, 0, "Project");
        tree.create_at(proj, 0, "Child");
        let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
        let mut cfg = AppConfig::default();
        cfg.fonts.ui_size = 13;
        cfg.sidebar_open = true;
        let config = cx.new(|_| ConfigStore::new(cfg));
        let idle = cx.new(|_| ConfigStore::new(AppConfig::default()));
        let (_tx, rx) = futures::channel::mpsc::unbounded();
        let files = cx.new(|cx| FileService::new(std::path::PathBuf::new(), None, idle, rx, cx));

        // Mount directly inside a narrow window (`460x760`) before any frame has ever drawn.
        let modal_focus = cx.update(|cx| cx.focus_handle());
        let win = cx.open_window(size(px(460.), px(760.)), |window, cx| {
            let mut host = PageHost::new(session, config.clone(), files, ROOT, HashMap::new(), false, None, cx);
            host.navigate(PageRoute::Trash, Some(window), cx);
            host
        });
        let host = cx.update(|cx| win.entity(cx).unwrap());
        let mut vcx = gpui::VisualTestContext::from_window(win.into(), cx);
        vcx.run_until_parked();

        // When a modal overlay owns focus, redrawing the narrow drawer must not steal focus away.
        host.update_in(&mut vcx, |host, window, cx| {
            host.sidebar.release_drawer(window, cx);
            host.set_modal_overlay_open(true);
            window.focus(&modal_focus, cx);
        });
        vcx.update(|window, cx| {
            window.draw(cx).clear(cx);
            assert!(modal_focus.is_focused(window));
        });
    }
}
