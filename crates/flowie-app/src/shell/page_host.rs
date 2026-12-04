//! Unified cross-page host and navigation history (`NodePage`, `TrashPage`, `WhatsNewPage`, `SettingsPage`).

use std::collections::HashMap;

use flowie_core::{NodeId, Tree, ROOT};
use gpui::{div, prelude::*, App, Context, Entity, EventEmitter, Render, Subscription, Window};

use crate::command_schema::{CommandArgs, CommandId};
use crate::commands::CommandState;
use crate::config::ConfigStore;
use crate::pages::node_page::navigation::PageScroll;
use crate::pages::node_page::NodePage;
use crate::pages::settings::SettingsPage;
use crate::pages::trash::TrashPage;
use crate::pages::whats_new::WhatsNewPage;
use crate::pages::{Page, PageEvent, PageKeyContext, PageRoute, PageSlot, PageViewState};
use crate::services::file_service::FileService;
use crate::services::session::DocumentSession;
use crate::ui::theme::{set_active_theme, Theme, ThemeRegistry};

#[derive(Clone, Debug)]
pub struct HistoryEntry {
    pub route: PageRoute,
    pub view_state: PageViewState,
}

#[derive(Clone, Debug, Default)]
pub struct PageHistory {
    back: Vec<HistoryEntry>,
    forward: Vec<HistoryEntry>,
}

impl PageHistory {
    pub fn can_back(&self) -> bool {
        !self.back.is_empty()
    }

    pub fn can_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    pub fn push(&mut self, from_route: PageRoute, from_state: PageViewState) {
        self.back.push(HistoryEntry { route: from_route, view_state: from_state });
        self.forward.clear();
    }

    pub fn go_back(&mut self, current_route: PageRoute, current_state: PageViewState) -> Option<HistoryEntry> {
        let entry = self.back.pop()?;
        self.forward.push(HistoryEntry { route: current_route, view_state: current_state });
        Some(entry)
    }

    pub fn go_forward(&mut self, current_route: PageRoute, current_state: PageViewState) -> Option<HistoryEntry> {
        let entry = self.forward.pop()?;
        self.back.push(HistoryEntry { route: current_route, view_state: current_state });
        Some(entry)
    }

    pub fn clear(&mut self) {
        self.back.clear();
        self.forward.clear();
    }
}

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
    active: Box<dyn PageSlot>,
    history: PageHistory,
    tray_available: bool,
    new_after_version: Option<String>,
    pending_restore: Option<PendingRestore>,
    _node_sub: Subscription,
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
        let node_page = cx.new(|cx| NodePage::new(session.clone(), config.clone(), initial_zoom, initial_scrolls, cx));
        let host_weak = cx.weak_entity();
        let node_sub = cx.subscribe(&node_page, move |this, _, ev: &PageEvent, cx| {
            let _ = host_weak;
            this.handle_page_event(ev, cx);
        });
        let active: Box<dyn PageSlot> = Box::new(node_page.clone());
        Self {
            session,
            config,
            file_service,
            node_page,
            active,
            history: PageHistory::default(),
            tray_available,
            new_after_version,
            pending_restore: None,
            _node_sub: node_sub,
            aux_sub: None,
        }
    }

    pub fn active_route(&self, cx: &App) -> PageRoute {
        self.active.route(cx)
    }

    pub fn current_zoom(&self, cx: &App) -> NodeId {
        self.node_page.read(cx).zoom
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
        self.active_node_page(cx).map_or(ROOT, |np| np.read(cx).zoom)
    }

    pub fn settings_can_mobile_back(&self, cx: &App) -> bool {
        self.active.as_any().downcast_ref::<Entity<SettingsPage>>().is_some_and(|s| s.read(cx).mobile_detail)
    }

    pub fn settings_mobile_back(&mut self, cx: &mut App) -> bool {
        if let Some(settings) = self.active.as_any().downcast_ref::<Entity<SettingsPage>>().cloned() {
            let mut backed = false;
            settings.update(cx, |s, cx| {
                if s.mobile_detail {
                    s.mobile_detail = false;
                    backed = true;
                    cx.notify();
                }
            });
            return backed;
        }
        false
    }

    pub fn is_node_active(&self, cx: &App) -> bool {
        matches!(self.active.route(cx), PageRoute::Node(_))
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
        self.active.command_state(id, args, cx)
    }

    pub fn run_command(&mut self, id: &CommandId, args: &CommandArgs, window: &mut Window, cx: &mut Context<Self>) -> Result<bool, String> {
        self.active.handle_command(id, args, window, cx)
    }

    pub fn set_tray_available(&mut self, available: bool, cx: &mut Context<Self>) {
        self.tray_available = available;
        if let Some(settings) = self.active.as_any().downcast_ref::<Entity<SettingsPage>>() {
            settings.update(cx, |s, cx| s.set_tray_available(available, cx));
        }
    }

    /// Open a dropdown on the Settings page (screenshot mode).
    #[cfg(feature = "screenshots")]
    pub fn shot_open_settings_select(&mut self, id: &'static str, cx: &mut Context<Self>) {
        if let Some(settings) = self.active.as_any().downcast_ref::<Entity<SettingsPage>>() {
            settings.update(cx, |s, cx| {
                s.open_select = Some(id);
                cx.notify();
            });
        }
    }

    pub fn clear_history(&mut self) {
        self.history.clear();
    }

    pub fn try_capture_settings_mouse(&mut self, dir: gpui::NavigationDirection, cx: &mut Context<Self>) -> bool {
        if let Some(settings) = self.active.as_any().downcast_ref::<Entity<SettingsPage>>() {
            settings.update(cx, |s, cx| s.try_capture_mouse(dir, cx))
        } else {
            false
        }
    }

    pub fn set_new_after_version(&mut self, ver: Option<String>) {
        self.new_after_version = ver;
    }

    pub fn navigate(&mut self, route: PageRoute, window: Option<&mut Window>, cx: &mut Context<Self>) {
        let resolved = self.resolve_route(route, cx);
        let current = self.active.route(cx);

        if resolved == current {
            if let PageRoute::Node(id) = resolved {
                self.node_page.update(cx, |np, cx| {
                    if np.zoom != id {
                        if let Some(w) = window.as_deref() {
                            let _ = w;
                        }
                        np.zoom = id;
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
            np.open_zoom(parent, false, window, cx);
            np.reveal(focus_node);
            np.set_edit_only(None, cx);
            if np.session.read(cx).ws.tree.contains(focus_node) {
                let len = np.session.read(cx).ws.tree.node(focus_node).text.len();
                np.start_edit(crate::pages::node_page::Target::Text(focus_node), len, window, cx);
            } else {
                window.focus(&np.focus, cx);
            }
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
            self.active.on_deactivate(w, cx);
        }
        self.aux_sub = None;

        match route {
            PageRoute::Node(id) => {
                self.active = Box::new(self.node_page.clone());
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
                let trash = cx.new(|cx| TrashPage::new(self.session.clone(), self.config.clone(), cx));
                self.aux_sub = Some(cx.subscribe(&trash, |this, _, ev: &PageEvent, cx| this.handle_page_event(ev, cx)));
                self.active = Box::new(trash);
                self.finish_activation(restore_state, window, cx);
            }
            PageRoute::WhatsNew => {
                let after = self.new_after_version.clone();
                let wn = cx.new(|cx| WhatsNewPage::new(self.config.clone(), after, cx));
                self.aux_sub = Some(cx.subscribe(&wn, |this, _, ev: &PageEvent, cx| this.handle_page_event(ev, cx)));
                self.active = Box::new(wn);
                self.finish_activation(restore_state, window, cx);
            }
            PageRoute::Settings(tab) => {
                let effective_tab = restore_state.as_ref().and_then(|s| s.settings_tab).unwrap_or(tab);
                let settings = cx.new(|cx| {
                    SettingsPage::new(
                        effective_tab,
                        self.session.clone(),
                        self.config.clone(),
                        self.file_service.clone(),
                        self.tray_available,
                        cx,
                    )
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
            other => {
                cx.emit(other.clone());
            }
        }
    }
}

impl Render for PageHost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.flush_pending_restore(window, cx);

        let base = ThemeRegistry::global(cx).resolve(&self.config.read(cx).config().theme_options(window.appearance()));
        let scoped = self.resolve_theme(base, cx);
        set_active_theme(scoped, cx);

        let header = self.active.render_header(self.can_back(), self.can_forward(), window, cx);
        let body = self.active.render_body();
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .bg(scoped.colors.bg)
            .text_color(scoped.colors.text)
            .child(header)
            .child(div().flex_1().min_h_0().flex().flex_col().child(body))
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
        let anchor = PageScroll { top_row: n10, offset: gpui::px(12.) };
        h.push(
            PageRoute::Node(n1),
            PageViewState {
                scroll_y: 120.0,
                anchor: Some(anchor),
                focus_node: Some(n10),
                caret: Some(4),
                in_note: true,
                ..Default::default()
            },
        );
        h.push(PageRoute::Node(n2), PageViewState { scroll_y: 45.0, focus_node: None, caret: None, ..Default::default() });
        h.push(PageRoute::Trash, PageViewState { scroll_y: 80.0, ..Default::default() });
        h.push(
            PageRoute::Settings(crate::commands::SettingsTabId::Appearance),
            PageViewState { scroll_y: 20.0, settings_tab: Some(crate::commands::SettingsTabId::Appearance), ..Default::default() },
        );

        let cur_route = PageRoute::WhatsNew;
        let cur_state = PageViewState { scroll_y: 10.0, ..Default::default() };

        let e1 = h.go_back(cur_route, cur_state).unwrap();
        assert_eq!(e1.route, PageRoute::Settings(crate::commands::SettingsTabId::Appearance));
        assert_eq!(e1.view_state.settings_tab, Some(crate::commands::SettingsTabId::Appearance));

        let e2 = h.go_back(e1.route, e1.view_state).unwrap();
        assert_eq!(e2.route, PageRoute::Trash);

        let e3 = h.go_back(e2.route, e2.view_state).unwrap();
        assert_eq!(e3.route, PageRoute::Node(n2));
        assert_eq!(e3.view_state.scroll_y, 45.0);

        let e4 = h.go_back(e3.route, e3.view_state).unwrap();
        assert_eq!(e4.route, PageRoute::Node(n1));
        assert_eq!(e4.view_state.focus_node, Some(n10));
        assert_eq!(e4.view_state.caret, Some(4));
        assert!(e4.view_state.in_note);
        assert_eq!(e4.view_state.anchor, Some(anchor));
        assert!(!h.can_back());

        let f1 = h.go_forward(e4.route, e4.view_state).unwrap();
        assert_eq!(f1.route, PageRoute::Node(n2));
        let f2 = h.go_forward(f1.route, f1.view_state).unwrap();
        assert_eq!(f2.route, PageRoute::Trash);
        let f3 = h.go_forward(f2.route, f2.view_state).unwrap();
        assert_eq!(f3.route, PageRoute::Settings(crate::commands::SettingsTabId::Appearance));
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
}
