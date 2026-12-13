//! Transient focus and keyboard cursor for the same Outline list on narrow windows.
//! The desktop pane, cached rows, current zoom and expansion model stay shared.

use super::{OutlineSidebar, PageHost, SidebarItem, SidebarSection};
use flowie_core::{NodeId, ROOT};
use flowie_ui::command_schema::DispatchTarget;
use flowie_ui::components::Scrim;
use flowie_ui::config::ConfigStore;
use flowie_ui::ui::icons::icon;
use flowie_ui::ui::theme::Theme;
use gpui::{
    div, prelude::*, px, AnyElement, Context, Entity, FocusHandle, MouseButton, ScrollStrategy, Subscription, WeakFocusHandle, Window,
};

pub(super) struct Drawer {
    focus: FocusHandle,
    previous: Option<WeakFocusHandle>,
    cursor: usize,
    keyboard: bool,
    _keys: Subscription,
}

fn current_item(items: &[SidebarItem], zoom: NodeId) -> usize {
    items
        .iter()
        .position(|item| match item {
            SidebarItem::Home => zoom == ROOT,
            SidebarItem::Outline(row) => row.id == zoom,
            _ => false,
        })
        .or_else(|| items.iter().position(|item| matches!(item, SidebarItem::Starred(id) if *id == zoom)))
        .unwrap_or(0)
}

impl OutlineSidebar {
    pub(super) fn prepare_drawer(
        &mut self,
        items: &[SidebarItem],
        zoom: NodeId,
        config: &Entity<ConfigStore>,
        window: &mut Window,
        cx: &mut Context<PageHost>,
    ) -> Option<usize> {
        let drawer = self.drawer.get_or_insert_with(|| {
            let cursor = current_item(items, zoom);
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
                    let Some(selected) = host.sidebar.drawer_key(key, mods.shift) else {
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
                    }
                });
            });
            Drawer { focus, previous: None, cursor, keyboard: false, _keys: keys }
        });
        // Do not seize focus from a palette or dialog opened before a resize.
        if !drawer.focus.is_focused(window) && !window.context_stack().iter().any(|context| context.contains("Modal")) {
            drawer.previous = window.focused(cx).map(|h| h.downgrade());
            window.focus(&drawer.focus, cx);
        }
        drawer.cursor = drawer.cursor.min(items.len().saturating_sub(1));
        drawer.keyboard.then_some(drawer.cursor)
    }

    fn drawer_key(&mut self, key: &str, shift: bool) -> Option<SidebarItem> {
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
                let rows = (f32::from(scroll.base_handle.bounds().size.height)
                    / scroll.last_item_size.map_or(30., |s| f32::from(s.item.height)).max(1.))
                .floor() as usize;
                if key == "pageup" {
                    drawer.cursor.saturating_sub(rows.max(1))
                } else {
                    (drawer.cursor + rows.max(1)).min(count - 1)
                }
            }
            "enter" | "space" => return Some(item.clone()),
            "left" | "right" => {
                let expanded = match item {
                    SidebarItem::SectionHeader(sec) => !cache.sections.collapsed(*sec),
                    SidebarItem::Outline(row) if row.has_qualifying_children => row.expanded,
                    _ => return None,
                };
                return (expanded != (key == "right")).then(|| item.clone());
            }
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
    pub(super) fn wrap(&self, panel: AnyElement, theme: Theme, cx: &mut Context<PageHost>) -> AnyElement {
        let backdrop = div()
            .id("outline-dismiss")
            .h_full()
            .flex_1()
            .min_w_0()
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, |_, window, cx| {
                window.prevent_default();
                cx.stop_propagation();
            })
            .on_click(cx.listener(|host, _, window, cx| {
                cx.stop_propagation();
                host.dismiss_sidebar_drawer(window, cx);
            }))
            .child(
                div()
                    .absolute()
                    .top(px(8.))
                    .right(px(8.))
                    .size(px(32.))
                    .rounded_full()
                    .flex()
                    .justify_center()
                    .items_center()
                    .bg(theme.colors.bg)
                    .child(icon("x", 16., theme.colors.text)),
            );
        div()
            .absolute()
            .inset_0()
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
            .child(Scrim::new().track_focus(&self.focus).justify_start().child(panel).child(backdrop))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::shell::outline_sidebar::SidebarRow;
    #[test]
    fn prefer_the_current_branch_to_the_starred_copy() {
        let id = NodeId::random();
        let row = SidebarRow { id, depth: 4, has_qualifying_children: false, expanded: false, starred: true };
        let rows = [SidebarItem::Starred(id), SidebarItem::Home, SidebarItem::Outline(row)];
        assert_eq!(current_item(&rows, ROOT), 1);
        assert_eq!(current_item(&rows, id), 2);
        assert_eq!(current_item(&rows[..2], id), 0);
    }
}
