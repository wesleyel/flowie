//! Toggleable Outline sidebar ordered from Home (`ROOT`).
//!
//! Lists only qualifying pages — items with children (`tree.has_children(tree.source(id))`)
//! and starred pages (`tree.is_starred(tree.source(id))`) — plus an optional top Starred
//! section when non-empty. Expansion state is purely local (`HashSet<NodeId>`) and never
//! mutates `node.collapsed`, undo history, or sync state.

use std::collections::HashSet;

use flowie_core::{NodeId, Tree, ROOT};
use gpui::{div, prelude::*, px, AnyElement, Context, FontWeight, MouseButton, MouseDownEvent, ScrollHandle, SharedString, Window};

use crate::components::{NavSection, ScrollArea};
use crate::config::{clamp_sidebar_width, AppConfig, MAX_SIDEBAR_WIDTH, MIN_SIDEBAR_WIDTH};
use crate::i18n::t;
use crate::pages::PageRoute;
use crate::services::session::DocumentSession;
use crate::shell::page_host::PageHost;
use crate::ui::icons::icon;
use crate::ui::styled::{h_flex, v_flex};
use crate::ui::theme::{ActiveTheme, Theme};

const MAX_VISUAL_DEPTH: usize = 10;

/// One flattened row in the sidebar's Outline tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SidebarRow {
    pub id: NodeId,
    pub depth: usize,
    pub has_qualifying_children: bool,
    pub expanded: bool,
    pub starred: bool,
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

#[derive(Clone, Copy, Debug)]
struct ResizeDrag {
    start_x: f32,
    start_width_px: f32,
    live_width_px: f32,
}

/// Persistent UI state for the outline sidebar owned by `PageHost`.
pub struct OutlineSidebar {
    expanded: HashSet<NodeId>,
    scroll: ScrollHandle,
    resize_drag: Option<ResizeDrag>,
    last_revealed_zoom: NodeId,
}

impl Default for OutlineSidebar {
    fn default() -> Self {
        Self::new()
    }
}

impl OutlineSidebar {
    pub fn new() -> Self {
        Self { expanded: HashSet::new(), scroll: ScrollHandle::new(), resize_drag: None, last_revealed_zoom: ROOT }
    }

    pub fn is_expanded(&self, id: NodeId) -> bool {
        self.expanded.contains(&id)
    }

    pub fn toggle_expanded(&mut self, id: NodeId) {
        if !self.expanded.remove(&id) {
            self.expanded.insert(id);
        }
    }

    /// Auto-expand ancestors of `zoom` in local state so navigating to a deep page reveals it.
    pub fn reveal_ancestors(&mut self, tree: &Tree, zoom: NodeId) {
        self.last_revealed_zoom = zoom;
        if zoom == ROOT || !tree.contains(zoom) {
            return;
        }
        for anc in tree.ancestors(zoom) {
            self.expanded.insert(anc);
        }
    }

    pub fn sync_revealed_zoom(&mut self, tree: &Tree, zoom: NodeId) {
        if zoom != self.last_revealed_zoom {
            self.reveal_ancestors(tree, zoom);
        }
    }

    pub fn clear_expanded(&mut self) {
        self.expanded.clear();
        self.last_revealed_zoom = ROOT;
    }

    pub fn is_resizing(&self) -> bool {
        self.resize_drag.is_some()
    }

    pub fn begin_resize(&mut self, start_x: f32, start_width_px: f32) {
        self.resize_drag = Some(ResizeDrag { start_x, start_width_px, live_width_px: start_width_px });
    }

    pub fn update_resize(&mut self, cur_x: f32, ui_scale: f32, window_width: f32) -> Option<f32> {
        let drag = self.resize_drag.as_mut()?;
        let next = clamp_sidebar_width(drag.start_width_px + (cur_x - drag.start_x), ui_scale, window_width);
        drag.live_width_px = next;
        Some(next)
    }

    pub fn finish_resize(&mut self, ui_scale: f32) -> Option<u16> {
        let drag = self.resize_drag.take()?;
        let unscaled = (drag.live_width_px / ui_scale.max(0.5)).round().clamp(MIN_SIDEBAR_WIDTH, MAX_SIDEBAR_WIDTH);
        Some(unscaled as u16)
    }

    pub fn cancel_resize(&mut self) {
        self.resize_drag = None;
    }

    pub fn current_width(&self, cfg: &AppConfig, ui_scale: f32, window_width: f32) -> f32 {
        match self.resize_drag {
            Some(drag) => clamp_sidebar_width(drag.live_width_px, ui_scale, window_width),
            None => cfg.effective_sidebar_width(ui_scale, window_width),
        }
    }

    pub fn render(
        &mut self,
        session: &gpui::Entity<DocumentSession>,
        config: &gpui::Entity<crate::config::ConfigStore>,
        zoom: NodeId,
        window: &mut Window,
        cx: &mut Context<PageHost>,
    ) -> AnyElement {
        let theme = cx.theme();
        let k = theme.ui_scale;
        let win_w = f32::from(window.viewport_size().width);
        let width_px = self.current_width(config.read(cx).config(), k, win_w);
        let (starred_items, outline_items) = {
            let session = session.read(cx);
            let tree = &session.ws.tree;
            self.sync_revealed_zoom(tree, zoom);
            let starred: Vec<(NodeId, String)> = tree.starred().map(|id| (id, session.node_label(id))).collect();
            let outline: Vec<(SidebarRow, String)> =
                visible_outline_rows(tree, &self.expanded).into_iter().map(|row| (row.clone(), session.node_label(row.id))).collect();
            (starred, outline)
        };

        let mut content: Vec<AnyElement> = Vec::new();
        let has_starred = !starred_items.is_empty();

        if has_starred {
            content.push(NavSection::new(t!("sidebar.starred")).pt(px(4. * k)).into_any_element());
            for (ix, (id, label)) in starred_items.into_iter().enumerate() {
                let active = zoom == id;
                content.push(render_starred_row(ix, id, label, active, theme, cx));
            }
        }

        let outline_header = NavSection::new(t!("sidebar.outline"));
        let outline_header = if has_starred { outline_header } else { outline_header.pt(px(4. * k)) };
        content.push(outline_header.into_any_element());

        // Pinned Home row
        content.push(render_home_row(zoom == ROOT, theme, cx));

        for (ix, (row, label)) in outline_items.into_iter().enumerate() {
            let active = zoom == row.id;
            content.push(render_outline_row(ix, row, label, active, theme, cx));
        }

        let scroll_list = div()
            .id("outline-sidebar-list")
            .absolute()
            .inset_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .px(px(8. * k))
            .py(px(8. * k))
            .child(v_flex().gap(px(2. * k)).children(content));

        div()
            .id("outline-sidebar")
            .relative()
            .flex_none()
            .w(px(width_px))
            .h_full()
            .flex()
            .flex_col()
            .bg(theme.colors.input_bg)
            .border_r_1()
            .border_color(theme.colors.divider)
            .font_family(theme.fonts.ui)
            .text_size(theme.font_size.body)
            .text_color(theme.colors.text)
            .child(ScrollArea::new("outline-sidebar-bar", &self.scroll, scroll_list).flex_1().min_h_0())
            .into_any_element()
    }

    pub fn render_resize_handle(
        &self,
        config: &gpui::Entity<crate::config::ConfigStore>,
        window: &Window,
        cx: &mut Context<PageHost>,
    ) -> AnyElement {
        let theme = cx.theme();
        let k = theme.ui_scale;
        let win_w = f32::from(window.viewport_size().width);
        let width_px = self.current_width(config.read(cx).config(), k, win_w);
        let resizing = self.is_resizing();
        div()
            .id("outline-sidebar-resize")
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(width_px - 3.))
            .w(px(6.))
            .cursor_col_resize()
            .flex()
            .justify_center()
            .child(
                div()
                    .w(px(2.))
                    .h_full()
                    .when(resizing, |d| d.bg(theme.colors.accent.opacity(0.6)))
                    .when(!resizing, |d| d.hover(|s| s.bg(theme.colors.accent.opacity(0.45)))),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |host, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    if ev.click_count >= 2 {
                        host.reset_sidebar_width(cx);
                    } else {
                        host.start_sidebar_resize(f32::from(ev.position.x), width_px, cx);
                    }
                }),
            )
            .into_any_element()
    }
}

fn render_starred_row(ix: usize, id: NodeId, label: String, active: bool, theme: Theme, cx: &mut Context<PageHost>) -> AnyElement {
    let k = theme.ui_scale;
    let icon_sz = 14. * k;
    h_flex()
        .id(("sidebar-starred", ix))
        .flex_none()
        .h(theme.control.large)
        .px(px(8. * k))
        .gap(px(6. * k))
        .rounded(theme.radius.md)
        .cursor_pointer()
        .when(active, |d| d.bg(theme.colors.row_selected).font_weight(FontWeight::MEDIUM))
        .when(!active, |d| d.hover(|s| s.bg(theme.colors.hover)))
        .child(h_flex().flex_none().size(px(16. * k)).justify_center().child(icon("star", icon_sz, theme.colors.star)))
        .child(div().flex_1().min_w_0().truncate().child(label))
        .on_click(cx.listener(move |host, _, window, cx| {
            host.navigate(PageRoute::Node(id), Some(window), cx);
        }))
        .into_any_element()
}

fn render_home_row(active: bool, theme: Theme, cx: &mut Context<PageHost>) -> AnyElement {
    let k = theme.ui_scale;
    let icon_sz = 14. * k;
    let icon_color = if active { theme.colors.accent } else { theme.colors.muted };
    h_flex()
        .id("sidebar-home")
        .flex_none()
        .h(theme.control.large)
        .px(px(8. * k))
        .gap(px(6. * k))
        .rounded(theme.radius.md)
        .cursor_pointer()
        .when(active, |d| d.bg(theme.colors.row_selected).font_weight(FontWeight::MEDIUM))
        .when(!active, |d| d.hover(|s| s.bg(theme.colors.hover)))
        .child(h_flex().flex_none().size(px(16. * k)).justify_center().child(icon("house", icon_sz, icon_color)))
        .child(div().flex_1().min_w_0().truncate().child(t!("common.home")))
        .on_click(cx.listener(|host, _, window, cx| {
            host.navigate(PageRoute::Node(ROOT), Some(window), cx);
        }))
        .into_any_element()
}

fn render_outline_row(ix: usize, row: SidebarRow, label: String, active: bool, theme: Theme, cx: &mut Context<PageHost>) -> AnyElement {
    let k = theme.ui_scale;
    let id = row.id;
    let indent = px((8. + row.depth.min(MAX_VISUAL_DEPTH) as f32 * 16.) * k);
    let chevron_sz = f32::from(theme.control.icon_small);

    let leading: AnyElement = if row.has_qualifying_children {
        let chevron_name = if row.expanded { "chevron-down" } else { "chevron-right" };
        h_flex()
            .id(("sidebar-toggle", ix))
            .flex_none()
            .size(px(16. * k))
            .justify_center()
            .rounded(theme.radius.sm)
            .hover(|s| s.bg(theme.colors.hover))
            .child(icon(chevron_name, chevron_sz, theme.colors.muted))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |host, _, _, cx| {
                cx.stop_propagation();
                host.toggle_sidebar_node(id, cx);
            }))
            .into_any_element()
    } else if row.starred {
        h_flex().flex_none().size(px(16. * k)).justify_center().child(icon("star", 14. * k, theme.colors.star)).into_any_element()
    } else {
        let dot_color = if active { theme.colors.accent } else { theme.colors.bullet };
        h_flex()
            .flex_none()
            .size(px(16. * k))
            .justify_center()
            .child(div().size(px(5. * k)).rounded_full().bg(dot_color))
            .into_any_element()
    };

    h_flex()
        .id(SharedString::from(format!("sidebar-node-{ix}")))
        .flex_none()
        .h(theme.control.large)
        .pl(indent)
        .pr(px(8. * k))
        .gap(px(6. * k))
        .rounded(theme.radius.md)
        .cursor_pointer()
        .when(active, |d| d.bg(theme.colors.row_selected).font_weight(FontWeight::MEDIUM))
        .when(!active, |d| d.hover(|s| s.bg(theme.colors.hover)))
        .child(leading)
        .child(div().flex_1().min_w_0().truncate().child(label))
        .when(row.has_qualifying_children && row.starred, |d| {
            d.child(h_flex().flex_none().size(px(14. * k)).justify_center().child(icon("star", chevron_sz, theme.colors.star)))
        })
        .on_click(cx.listener(move |host, _, window, cx| {
            host.navigate(PageRoute::Node(id), Some(window), cx);
        }))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
