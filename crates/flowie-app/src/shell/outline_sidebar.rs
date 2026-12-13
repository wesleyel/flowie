//! Toggleable Outline sidebar ordered from Home (`ROOT`).
//!
//! Lists only qualifying pages — items with children (`tree.has_children(tree.source(id))`)
//! and starred pages (`tree.is_starred(tree.source(id))`) — plus an optional top Starred
//! section when non-empty. Expansion state is purely local (`HashSet<NodeId>`) and never
//! mutates `node.collapsed`, undo history, or sync state.

mod drawer;

use std::collections::HashSet;
use std::rc::Rc;

use flowie_core::{NodeId, NodeIdSet, Tree, ROOT};
use gpui::{
    div, prelude::*, px, uniform_list, AnyElement, Context, FontWeight, MouseButton, MouseDownEvent, SharedString, UniformListScrollHandle,
    Window,
};

use crate::services::session::DocumentSession;
use crate::shell::page_host::PageHost;
use flowie_ui::components::{IconButton, PaperRow, ScrollArea};
use flowie_ui::config::{clamp_sidebar_width, AppConfig, MAX_SIDEBAR_WIDTH, MIN_SIDEBAR_WIDTH};
use flowie_ui::i18n::t;
use flowie_ui::ui::icons::icon;
use flowie_ui::ui::styled::h_flex;
use flowie_ui::ui::theme::{ActiveTheme, ControlSize, Theme};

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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SidebarSection {
    Starred,
    Outline,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum SidebarItem {
    SectionHeader(SidebarSection),
    Starred(NodeId),
    Home,
    Outline(SidebarRow),
}

struct SidebarCache {
    tree_id: u64,
    structure_rev: u64,
    content_rev: u64,
    expanded_gen: u64,
    sections: Sections,
    starred_set: NodeIdSet,
    items: Rc<Vec<SidebarItem>>,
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

#[derive(Clone, Copy, Debug)]
struct ResizeDrag {
    start_x: f32,
    start_width_px: f32,
    live_width_px: f32,
}

/// Persistent UI state for the outline sidebar owned by `PageHost`.
pub struct OutlineSidebar {
    expanded: HashSet<NodeId>,
    expanded_gen: u64,
    scroll: UniformListScrollHandle,
    resize_drag: Option<ResizeDrag>,
    last_revealed_zoom: NodeId,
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
            resize_drag: None,
            last_revealed_zoom: ROOT,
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

    pub fn clear_expanded(&mut self) {
        if !self.expanded.is_empty() {
            self.expanded.clear();
            self.expanded_gen = self.expanded_gen.wrapping_add(1);
        }
        self.last_revealed_zoom = ROOT;
        self.cache = None;
    }

    fn ensure_items(&mut self, tree: &Tree, zoom: NodeId, sections: Sections) -> Rc<Vec<SidebarItem>> {
        self.sync_revealed_zoom(tree, zoom);
        let tree_id = tree.instance_id();
        let structure_rev = tree.structure_rev();
        let content_rev = tree.content_rev();
        let expanded_gen = self.expanded_gen;

        if let Some(cache) = &mut self.cache {
            if cache.tree_id == tree_id
                && cache.structure_rev == structure_rev
                && cache.expanded_gen == expanded_gen
                && cache.sections == sections
            {
                if cache.content_rev == content_rev {
                    return Rc::clone(&cache.items);
                }
                if let Some(mut changed) = tree.recent_records_since(cache.content_rev) {
                    let stars_unchanged = changed.all(|id| {
                        let now_starred = tree.contains(id) && tree.is_starred(id);
                        now_starred == cache.starred_set.contains(&id)
                    });
                    if stars_unchanged {
                        cache.content_rev = content_rev;
                        return Rc::clone(&cache.items);
                    }
                }
            }
        }

        let starred: Vec<NodeId> = tree.starred().collect();
        let starred_set: NodeIdSet = starred.iter().copied().collect();
        let outline = if sections.outline_collapsed { Vec::new() } else { visible_outline_rows(tree, &self.expanded) };

        let mut items = Vec::with_capacity(starred.len() + outline.len() + 3);
        if !starred.is_empty() {
            items.push(SidebarItem::SectionHeader(SidebarSection::Starred));
            if !sections.starred_collapsed {
                items.extend(starred.into_iter().map(SidebarItem::Starred));
            }
        }
        items.push(SidebarItem::SectionHeader(SidebarSection::Outline));
        if !sections.outline_collapsed {
            items.push(SidebarItem::Home);
            items.extend(outline.into_iter().map(SidebarItem::Outline));
        }

        let rc = Rc::new(items);
        self.cache = Some(SidebarCache { tree_id, structure_rev, content_rev, expanded_gen, sections, starred_set, items: Rc::clone(&rc) });
        rc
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
        config: &gpui::Entity<flowie_ui::config::ConfigStore>,
        zoom: NodeId,
        window: &mut Window,
        cx: &mut Context<PageHost>,
    ) -> AnyElement {
        let theme = cx.theme();
        let k = theme.ui_scale;
        let win_w = f32::from(window.viewport_size().width);
        let overlay = flowie_ui::config::sidebar_drawer_width(k, win_w);
        let width_px = overlay.unwrap_or_else(|| self.current_width(config.read(cx).config(), k, win_w));
        let sections = Sections::from_config(config.read(cx).config());
        let items = {
            let sess = session.read(cx);
            self.ensure_items(&sess.ws.tree, zoom, sections)
        };
        let cursor = overlay.and_then(|_| self.prepare_drawer(&items, zoom, config, window, cx));
        let config_handle = config.clone();

        let item_count = items.len();
        let session_handle = session.clone();
        let host_entity = cx.entity();
        let item_h = theme.control.large + px(2. * k);

        let scroll_list = uniform_list("outline-sidebar-list", item_count, move |range, _window, cx| {
            let config = config_handle.clone();
            let labels: Vec<String> = {
                let sess = session_handle.read(cx);
                range
                    .clone()
                    .map(|ix| match &items[ix] {
                        SidebarItem::Starred(id) => sess.node_label(*id),
                        SidebarItem::Outline(row) => sess.node_label(row.id),
                        SidebarItem::SectionHeader(_) | SidebarItem::Home => String::new(),
                    })
                    .collect()
            };
            host_entity.update(cx, |_host, cx| {
                range
                    .zip(labels)
                    .map(|(ix, label)| {
                        let inner = match &items[ix] {
                            SidebarItem::SectionHeader(sec) => {
                                let title = match sec {
                                    SidebarSection::Starred => t!("sidebar.starred"),
                                    SidebarSection::Outline => t!("sidebar.outline"),
                                };
                                let collapsed = sections.collapsed(*sec);
                                let actions =
                                    (matches!(sec, SidebarSection::Outline) && !collapsed).then(|| render_outline_actions(theme, cx));
                                let title = render_section_title(*sec, title, collapsed, theme, config.clone());
                                div()
                                    .h(theme.control.large)
                                    .px(px(8. * k))
                                    .pb(px(3. * k))
                                    .flex()
                                    .items_end()
                                    .justify_between()
                                    .text_size(theme.font_size.caption)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.colors.muted)
                                    .child(title)
                                    .children(actions)
                                    .into_any_element()
                            }
                            SidebarItem::Starred(id) => render_starred_row(ix, *id, label, zoom == *id, theme, cx),
                            SidebarItem::Home => render_home_row(zoom == ROOT, theme, cx),
                            SidebarItem::Outline(row) => render_outline_row(ix, row.clone(), label, zoom == row.id, width_px, theme, cx),
                        };
                        div()
                            .relative()
                            .w_full()
                            .h(item_h)
                            .py(px(1. * k))
                            .child(inner)
                            .when(cursor == Some(ix), |d| {
                                d.child(div().absolute().inset_0().rounded(theme.radius.md).border_1().border_color(theme.colors.accent))
                            })
                            .into_any_element()
                    })
                    .collect::<Vec<AnyElement>>()
            })
        })
        .absolute()
        .inset_0()
        .px(px(8. * k))
        .py(px(8. * k))
        .track_scroll(&self.scroll);

        let base_scroll = self.scroll.0.borrow().base_handle.clone();

        let panel = div()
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
            .child(ScrollArea::new("outline-sidebar-bar", &base_scroll, scroll_list).flex_1().min_h_0())
            .into_any_element();
        if let Some(drawer) = self.drawer.as_ref() {
            drawer.wrap(panel, theme, cx)
        } else {
            panel
        }
    }

    pub fn render_resize_handle(
        &self,
        config: &gpui::Entity<flowie_ui::config::ConfigStore>,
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

/// Expand all / Collapse all for the Outline section: they change only what the sidebar
/// shows, never the outline's own folds.
/// A section's name, which folds or unfolds the section when clicked.
fn render_section_title(
    sec: SidebarSection,
    title: impl Into<SharedString>,
    collapsed: bool,
    theme: Theme,
    config: gpui::Entity<flowie_ui::config::ConfigStore>,
) -> AnyElement {
    let glyph = if collapsed { "chevron-right" } else { "chevron-down" };
    h_flex()
        .id(match sec {
            SidebarSection::Starred => "outline-sidebar-starred-title",
            SidebarSection::Outline => "outline-sidebar-outline-title",
        })
        .gap(px(2. * theme.ui_scale))
        .cursor_pointer()
        .hover(|s| s.text_color(theme.colors.text))
        .child(title.into())
        .child(icon(glyph, flowie_ui::ui::icons::KEY, theme.colors.faint))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_, _, cx| {
            config.update(cx, |store, cx| store.toggle_sidebar_section(matches!(sec, SidebarSection::Starred), cx));
        })
        .into_any_element()
}

fn render_outline_actions(theme: Theme, cx: &mut Context<PageHost>) -> AnyElement {
    let button = |id: &'static str, glyph: &'static str, expand: bool, cx: &mut Context<PageHost>| {
        let host = cx.entity();
        IconButton::new(id, glyph).control_size(ControlSize::Small).color(theme.colors.muted).on_click(move |_, _, cx| {
            host.update(cx, |host, cx| {
                host.set_sidebar_expanded_all(expand, cx);
            })
        })
    };
    h_flex()
        .gap(px(2. * theme.ui_scale))
        .child(button("outline-sidebar-expand-all", "list-chevrons-up-down", true, cx))
        .child(button("outline-sidebar-collapse-all", "list-chevrons-down-up", false, cx))
        .into_any_element()
}

fn render_starred_row(ix: usize, id: NodeId, label: String, active: bool, theme: Theme, cx: &mut Context<PageHost>) -> AnyElement {
    let k = theme.ui_scale;
    let icon_sz = 14. * k;
    PaperRow::new(("sidebar-starred", ix), active)
        .px(px(8. * k))
        .gap(px(6. * k))
        .child(h_flex().flex_none().size(px(16. * k)).justify_center().child(icon("star", icon_sz, theme.colors.star)))
        .child(div().flex_1().min_w_0().truncate().child(label))
        .on_click(cx.listener(move |host, _, window, cx| {
            host.open_sidebar_page(id, window, cx);
        }))
        .into_any_element()
}

fn render_home_row(active: bool, theme: Theme, cx: &mut Context<PageHost>) -> AnyElement {
    let k = theme.ui_scale;
    let icon_sz = 14. * k;
    let icon_color = if active { theme.colors.accent } else { theme.colors.muted };
    PaperRow::new("sidebar-home", active)
        .px(px(8. * k))
        .gap(px(6. * k))
        .child(h_flex().flex_none().size(px(16. * k)).justify_center().child(icon("house", icon_sz, icon_color)))
        .child(div().flex_1().min_w_0().truncate().child(t!("common.home")))
        .on_click(cx.listener(|host, _, window, cx| {
            host.open_sidebar_page(ROOT, window, cx);
        }))
        .into_any_element()
}

// A deeply nested branch must leave room for its name, including the star
// after a disclosure. Keep the usual step until the pane runs out of room.
fn sidebar_indent(depth: usize, width: f32, scale: f32, trailing_star: bool) -> f32 {
    // Outer insets + leading icon + gap + right pad, plus five em for the title.
    let reserve = (16. + 16. + 6. + 8. + 65. + if trailing_star { 20. } else { 0. }) * scale;
    let first = 8. * scale;
    let preferred = first + depth.min(MAX_VISUAL_DEPTH) as f32 * 16. * scale;
    preferred.min((width - reserve).max(first))
}

fn render_outline_row(
    ix: usize,
    row: SidebarRow,
    label: String,
    active: bool,
    width: f32,
    theme: Theme,
    cx: &mut Context<PageHost>,
) -> AnyElement {
    let k = theme.ui_scale;
    let id = row.id;
    let indent = px(sidebar_indent(row.depth, width, k, row.has_qualifying_children && row.starred));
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

    PaperRow::new(SharedString::from(format!("sidebar-node-{ix}")), active)
        .pl(indent)
        .pr(px(8. * k))
        .gap(px(6. * k))
        .child(leading)
        .child(div().flex_1().min_w_0().truncate().child(label))
        .when(row.has_qualifying_children && row.starred, |d| {
            d.child(h_flex().flex_none().size(px(14. * k)).justify_center().child(icon("star", chevron_sz, theme.colors.star)))
        })
        .on_click(cx.listener(move |host, _, window, cx| {
            host.open_sidebar_page(id, window, cx);
        }))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidebar_keeps_titles_visible_in_the_narrowest_tree() {
        for scale in [11. / 13., 1., 18. / 13.] {
            let pane = MIN_SIDEBAR_WIDTH * scale;
            assert_eq!(sidebar_indent(0, pane, scale, true), 8. * scale);
            assert!((sidebar_indent(1, pane, scale, true) - 24. * scale).abs() < 0.001);
            let inset = sidebar_indent(80, pane, scale, true);
            assert!(inset + (16. + 16. + 6. + 8. + 20. + 65.) * scale <= pane + 0.001);
            assert!(inset < sidebar_indent(80, pane, scale, false));
        }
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
        let first = sidebar.ensure_items(&tree, ROOT, Sections::default());
        assert_eq!(first.len(), 3); // Outline header + Home + Project A

        // Typing into a node changes content_rev without changing star membership -> reuses Rc.
        tree.set_text(a, "Project A renamed");
        let second = sidebar.ensure_items(&tree, ROOT, Sections::default());
        assert!(Rc::ptr_eq(&first, &second));

        // Starring Leaf B changes star membership -> rebuilds cache with Starred section + Leaf B.
        tree.set_star(b, "Leaf B".into());
        let third = sidebar.ensure_items(&tree, ROOT, Sections::default());
        assert!(!Rc::ptr_eq(&second, &third));
        assert_eq!(third.len(), 6); // Starred header + Leaf B + Outline header + Home + Project A + Leaf B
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

        sidebar.clear_expanded();
        let rows = visible_outline_rows(&tree, &sidebar.expanded);
        assert_eq!(rows.iter().map(|r| r.id).collect::<Vec<_>>(), vec![a, mirror]);
        assert!(tree.node(a).collapsed && !tree.node(b).collapsed, "the outline's own folds stay as they were");
    }

    #[test]
    fn each_section_folds_on_its_own() {
        let mut tree = Tree::new();
        let page = tree.create_at(ROOT, 0, "Page");
        tree.create_at(page, 0, "child");
        tree.set_star(page, "Page".into());
        let mut sidebar = OutlineSidebar::new();
        let kinds = |sidebar: &mut OutlineSidebar, sections: Sections| -> Vec<&'static str> {
            sidebar
                .ensure_items(&tree, ROOT, sections)
                .iter()
                .map(|item| match item {
                    SidebarItem::SectionHeader(SidebarSection::Starred) => "starred:",
                    SidebarItem::SectionHeader(SidebarSection::Outline) => "outline:",
                    SidebarItem::Starred(_) => "star",
                    SidebarItem::Home => "home",
                    SidebarItem::Outline(_) => "row",
                })
                .collect()
        };
        assert_eq!(kinds(&mut sidebar, Sections::default()), ["starred:", "star", "outline:", "home", "row"]);
        let starred = Sections { starred_collapsed: true, ..Sections::default() };
        assert_eq!(kinds(&mut sidebar, starred), ["starred:", "outline:", "home", "row"]);
        let outline = Sections { outline_collapsed: true, ..Sections::default() };
        assert_eq!(kinds(&mut sidebar, outline), ["starred:", "star", "outline:"]);
        let both = Sections { starred_collapsed: true, outline_collapsed: true };
        assert_eq!(kinds(&mut sidebar, both), ["starred:", "outline:"]);
    }
}
