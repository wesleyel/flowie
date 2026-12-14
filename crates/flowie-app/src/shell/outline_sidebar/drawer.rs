//! Transient focus and keyboard cursor for the same Outline list on narrow windows.
//! The desktop pane, cached rows, current zoom and expansion model stay shared.

use std::rc::Rc;

use super::{OutlineSidebar, PageHost, Sections, SidebarItem, SidebarSection};
use crate::services::config_store::ConfigStore;
use flowie_core::ROOT;
use flowie_ui::command_schema::DispatchTarget;
use flowie_ui::components::sidebar::{DrawerIntent, SidebarDrawer};
use flowie_ui::ui::theme::{ActiveTheme, Theme};
use gpui::{prelude::*, px, AnyElement, Context, Entity, FocusHandle, Pixels, ScrollStrategy, Subscription, WeakFocusHandle, Window};

pub(super) struct Drawer {
    focus: FocusHandle,
    previous: Option<WeakFocusHandle>,
    cursor: usize,
    items: Rc<Vec<SidebarItem>>,
    keyboard: bool,
    _keys: Subscription,
}

/// Find the same occurrence in a rebuilt list, or its last surviving parent.
/// A source and its mirror can display the same child ID under different paths.
fn retained_item(old: &[SidebarItem], cursor: usize, items: &[SidebarItem]) -> Option<usize> {
    let item = old.get(cursor)?;
    let SidebarItem::Outline(selected) = item else {
        return items.iter().position(|next| next == item);
    };
    let mut depth = selected.depth;
    let mut path = Vec::with_capacity(depth + 1);
    for item in old[..=cursor].iter().rev() {
        if let SidebarItem::Outline(row) = item {
            if row.depth == depth {
                path.push(row.id);
                if depth == 0 {
                    break;
                }
                depth -= 1;
            }
        }
    }
    let mut found = None;
    let mut level = 0;
    for (index, item) in items.iter().enumerate() {
        let SidebarItem::Outline(row) = item else { continue };
        if row.depth < level {
            break;
        }
        if row.depth == level && path.last() == Some(&row.id) {
            found = Some(index);
            path.pop();
            if path.is_empty() {
                break;
            }
            level += 1;
        }
    }
    found
}

#[derive(Debug, PartialEq, Eq)]
enum Horizontal {
    Stay,
    Move(usize),
    Toggle,
}

fn horizontal(items: &[SidebarItem], cursor: usize, sections: Sections, right: bool) -> Horizontal {
    match items.get(cursor) {
        Some(SidebarItem::SectionHeader(section)) if sections.collapsed(*section) == right => Horizontal::Toggle,
        Some(SidebarItem::Outline(row)) => {
            if row.has_qualifying_children && row.expanded != right {
                return Horizontal::Toggle;
            }
            if right && row.expanded && matches!(items.get(cursor + 1), Some(SidebarItem::Outline(next)) if next.depth == row.depth + 1) {
                return Horizontal::Move(cursor + 1);
            }
            if !right && row.depth > 0 {
                // Follow the displayed branch, not the source's document parent.
                if let Some(parent) = items[..cursor]
                    .iter()
                    .rposition(|item| matches!(item, SidebarItem::Outline(ancestor) if ancestor.depth + 1 == row.depth))
                {
                    return Horizontal::Move(parent);
                }
            }
            Horizontal::Stay
        }
        _ => Horizontal::Stay,
    }
}

/// The uniform list and Page Up/Down must agree even before the next layout.
pub(super) fn item_height(theme: Theme) -> Pixels {
    theme.control.large + px(2. * theme.ui_scale)
}

fn page_cursor(cursor: usize, count: usize, down: bool, viewport: Pixels, contents: Option<Pixels>, fixed: Pixels) -> Option<usize> {
    let last = count.checked_sub(1)?;
    // GPUI's ItemSize.item is the padded viewport, not one row. There is
    // no count on the measurement, so reject a stale total after folding
    // or zooming the UI instead of dividing it by a new row count.
    let height = contents
        .filter(|total| f32::from(*total - fixed * count).abs() < 0.5)
        .map_or(f32::from(fixed), |total| f32::from(total) / count as f32);
    let rows = (f32::from(viewport) / height.max(1.)).floor().max(1.) as usize;
    let next = if down { cursor.saturating_add(rows) } else { cursor.saturating_sub(rows) };
    Some(next.min(last))
}

impl OutlineSidebar {
    pub(super) fn prepare_drawer(
        &mut self,
        items: &Rc<Vec<SidebarItem>>,
        current: usize,
        config: &Entity<ConfigStore>,
        window: &mut Window,
        cx: &mut Context<PageHost>,
    ) -> Option<usize> {
        let drawer = self.drawer.get_or_insert_with(|| {
            let cursor = current;
            self.scroll.scroll_to_item(cursor, ScrollStrategy::Nearest);
            let focus = cx.focus_handle();
            let host = cx.weak_entity();
            let focused = focus.clone();
            let config = config.clone();
            // GPUI resolves bindings (e.g. Enter to split a bullet) *before* key-down
            // handlers. Intercept only list gestures, only while this drawer owns focus.
            let keys = cx.intercept_keystrokes(move |ev, window, cx| {
                let key = &ev.keystroke.key;
                let mods = ev.keystroke.modifiers;
                if !focused.is_focused(window) || mods.platform || mods.control || mods.alt {
                    return;
                }
                if !matches!(
                    key.as_str(),
                    "up" | "down"
                        | "tab"
                        | "home"
                        | "end"
                        | "left"
                        | "right"
                        | "enter"
                        | "space"
                        | "escape"
                        | "backspace"
                        | "delete"
                        | "pageup"
                        | "pagedown"
                ) {
                    return;
                }
                window.prevent_default();
                cx.stop_propagation();
                let _ = host.update(cx, |host, cx| {
                    if key == "escape" {
                        host.dismiss_sidebar_drawer(window, cx);
                        return;
                    }
                    let Some(selected) = host.sidebar.drawer_key(key, mods.shift, cx) else {
                        cx.notify();
                        return;
                    };
                    match selected {
                        SidebarItem::SectionHeader(section) => {
                            config.update(cx, |s, cx| s.toggle_sidebar_section(section == SidebarSection::Starred, cx))
                        }
                        SidebarItem::Outline(row) if matches!(key.as_str(), "left" | "right") => host.toggle_sidebar_node(row.id, cx),
                        SidebarItem::Outline(row) => host.open_sidebar_page(row.id, window, cx),
                        SidebarItem::Home => host.open_sidebar_page(ROOT, window, cx),
                        SidebarItem::Starred(id) => host.open_sidebar_page(id, window, cx),
                        SidebarItem::SavedSearch(query) => host.run_saved_search(query, window, cx),
                    }
                });
            });
            Drawer { focus, previous: None, cursor, items: Rc::clone(items), keyboard: false, _keys: keys }
        });
        // Do not seize focus from a palette or dialog opened before a resize.
        if !drawer.focus.is_focused(window) && !window.context_stack().iter().any(|context| context.contains("Modal")) {
            drawer.previous = window.focused(cx).map(|h| h.downgrade());
            window.focus(&drawer.focus, cx);
        }
        // No traversal on ordinary repaints. A collapsed section above us
        // may change every list index without changing the intended row.
        if !Rc::ptr_eq(&drawer.items, items) {
            drawer.cursor = retained_item(&drawer.items, drawer.cursor, items).unwrap_or(current);
            drawer.items = Rc::clone(items);
            self.scroll.scroll_to_item(drawer.cursor, ScrollStrategy::Nearest);
        }
        drawer.keyboard.then_some(drawer.cursor)
    }

    fn drawer_key(&mut self, key: &str, shift: bool, cx: &gpui::App) -> Option<SidebarItem> {
        let drawer = self.drawer.as_mut()?;
        let cache = self.cache.as_ref()?;
        let items = &cache.items;
        let count = items.len();
        let item = items.get(drawer.cursor)?;
        drawer.keyboard = true;
        let next = match key {
            "tab" if shift => (drawer.cursor + count - 1) % count,
            "tab" => (drawer.cursor + 1) % count,
            "up" => drawer.cursor.saturating_sub(1),
            "down" => (drawer.cursor + 1).min(count - 1),
            "home" => 0,
            "end" => count - 1,
            "pageup" | "pagedown" => {
                let scroll = self.scroll.0.borrow();
                page_cursor(
                    drawer.cursor,
                    count,
                    key == "pagedown",
                    scroll.base_handle.bounds().size.height,
                    scroll.last_item_size.map(|size| size.contents.height),
                    item_height(cx.theme()),
                )?
            }
            "enter" | "space" => return Some(item.clone()),
            "left" | "right" => match horizontal(items, drawer.cursor, cache.sections, key == "right") {
                Horizontal::Move(index) => index,
                Horizontal::Toggle => return Some(item.clone()),
                Horizontal::Stay => return None,
            },
            _ => return None,
        };
        drawer.cursor = next;
        self.scroll.scroll_to_item(next, ScrollStrategy::Nearest);
        None
    }

    pub(crate) fn release_drawer(&mut self, window: &mut Window, cx: &mut Context<PageHost>) -> bool {
        let Some(drawer) = self.drawer.take() else { return false };
        if drawer.focus.is_focused(window) {
            if let Some(previous) = drawer.previous.and_then(|h| h.upgrade()) {
                window.focus(&previous, cx);
            }
        }
        true
    }
}

impl Drawer {
    pub(super) fn wrap(&self, panel: AnyElement, progress: f32, drawer_width: f32, theme: Theme, cx: &mut Context<PageHost>) -> AnyElement {
        SidebarDrawer::new(theme)
            .with_progress(progress, drawer_width)
            .wrap(
                panel,
                &self.focus,
                cx.listener(|host, intent: &DrawerIntent, window, cx| match intent {
                    DrawerIntent::Dismiss => {
                        host.dismiss_sidebar_drawer(window, cx);
                    }
                }),
            )
            // Hand modified commands back to the ordinary dispatcher with the page
            // unobscured. The sidebar command itself must toggle exactly once.
            .on_action(cx.listener(|host, action: &DispatchTarget, window, cx| {
                if action.target.simple_command_id() != Some("nav.toggle_sidebar") {
                    host.dismiss_sidebar_drawer(window, cx);
                }
                if action.target.simple_command_id() != Some("search.escape") {
                    cx.propagate();
                }
            }))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::outline_sidebar::{PageIndex, SidebarRow};
    use flowie_core::{NodeId, Tree};

    #[test]
    fn page_keys_move_by_whole_visible_rows_and_clamp_at_both_ends() {
        let fixed = item_height(Theme::light());
        assert_eq!(fixed, px(30.));
        let jump = |cursor, down| page_cursor(cursor, 80, down, px(319.), Some(px(2400.)), fixed);
        assert_eq!(jump(0, true), Some(10));
        assert_eq!(jump(31, false), Some(21));
        assert_eq!(jump(4, false), Some(0));
        assert_eq!(jump(75, true), Some(79));
        assert_eq!(page_cursor(0, 0, true, px(300.), None, fixed), None);
        assert_eq!(page_cursor(0, 1, true, px(300.), None, fixed), Some(0));
        assert_eq!(page_cursor(2, 4, true, px(0.), None, fixed), Some(3));
    }

    #[test]
    fn page_keys_ignore_the_old_total_after_collapse_or_size_change() {
        let mut theme = Theme::light();
        let jump = |theme| page_cursor(12, 40, true, px(300.), Some(px(2400.)), item_height(theme));
        // The previous 80-row list still supplies its total.
        assert_eq!(jump(theme), Some(22));
        theme.ui_scale = 18. / 13.;
        theme.control = flowie_ui::ui::theme::ControlMetrics::from_ui_size(18.);
        assert_eq!(jump(theme), Some(19));
        assert_eq!(page_cursor(12, 80, false, px(300.), Some(px(2400.)), item_height(theme)), Some(5));
    }

    fn current_item(items: &[SidebarItem], zoom: NodeId, tree: &Tree) -> usize {
        PageIndex::new(tree, items).trail(tree, zoom, "").cursor
    }

    #[test]
    fn prefer_the_current_branch_to_the_starred_copy() {
        let tree = Tree::new();
        let id = NodeId::random();
        let row = SidebarRow { id, depth: 4, has_qualifying_children: false, expanded: false, starred: true };
        let rows = [SidebarItem::Starred(id), SidebarItem::Home, SidebarItem::Outline(row)];
        assert_eq!(current_item(&rows, ROOT, &tree), 1);
        assert_eq!(current_item(&rows, id, &tree), 2);
        assert_eq!(current_item(&rows[..2], id, &tree), 0);
    }

    fn row(id: NodeId, depth: usize, expandable: bool, expanded: bool) -> SidebarItem {
        SidebarItem::Outline(SidebarRow { id, depth, has_qualifying_children: expandable, expanded, starred: false })
    }

    #[test]
    fn an_unlisted_leaf_opens_at_its_nearest_visible_branch() {
        let mut tree = Tree::new();
        let tutorial = tree.create_at(ROOT, 0, "Tutorial");
        let quick = tree.create_at(tutorial, 0, "Quick start");
        let task = tree.create_at(quick, 0, "First task");
        let items = [
            SidebarItem::SectionHeader(SidebarSection::Starred),
            SidebarItem::Starred(tutorial),
            SidebarItem::SectionHeader(SidebarSection::Outline),
            SidebarItem::Home,
            row(tutorial, 0, true, true),
            row(quick, 1, false, false),
        ];
        assert_eq!(current_item(&items, task, &tree), 5);
        assert_eq!(current_item(&items[..5], task, &tree), 4);
        assert_eq!(current_item(&items[..4], task, &tree), 1);
        assert_eq!(current_item(&items[2..4], task, &tree), 1);
        assert_eq!(current_item(&items[..3], ROOT, &tree), 2);
    }

    #[test]
    fn right_opens_then_descends_left_returns_then_closes() {
        let section = Sections::default();
        let root = NodeId::random();
        let child = NodeId::random();
        let closed = [row(root, 0, true, false)];
        assert_eq!(horizontal(&closed, 0, section, true), Horizontal::Toggle);
        assert_eq!(horizontal(&closed, 0, section, false), Horizontal::Stay);
        let items = [row(root, 0, true, true), row(child, 1, false, false), row(NodeId::random(), 1, true, false)];
        assert_eq!(horizontal(&items, 0, section, true), Horizontal::Move(1));
        assert_eq!(horizontal(&items, 1, section, true), Horizontal::Stay);
        assert_eq!(horizontal(&items, 1, section, false), Horizontal::Move(0));
        assert_eq!(horizontal(&items, 2, section, false), Horizontal::Move(0));
        assert_eq!(horizontal(&items, 0, section, false), Horizontal::Toggle);
    }

    #[test]
    fn reordering_and_folding_retain_the_displayed_mirror_path_not_the_numeric_index() {
        let source = NodeId::random();
        let mirror = NodeId::random();
        let child = NodeId::random();
        let sibling = NodeId::random();
        let open = [
            SidebarItem::Starred(source),
            row(source, 0, true, true),
            row(child, 1, false, false),
            row(mirror, 0, true, true),
            row(child, 1, false, false),
            row(sibling, 0, false, false),
        ];
        assert_eq!(retained_item(&open, 4, &open[1..]), Some(3));
        let folded = [row(source, 0, true, true), row(child, 1, false, false), row(mirror, 0, true, false), row(sibling, 0, false, false)];
        assert_eq!(retained_item(&open, 4, &folded), Some(2));
        assert_eq!(horizontal(&open, 4, Sections::default(), false), Horizontal::Move(3));
    }
}
