//! Standalone modal palette for quick jump, move-to, mirror-to, link-to, and import destination.

use flowie_core::{markup, NodeId, ROOT};
use gpui::{div, prelude::*, px, App, Context, Entity, EventEmitter, FocusHandle, Render, ScrollHandle, Window};

use crate::components::list::{detail_color, icon_color};
use crate::components::{IconSlot, ListRow, Overline, Scrim, ScrollArea, Sheet, TextField, TextFieldEvent};
use crate::i18n::t;
use crate::services::session::DocumentSession;
use crate::ui::icons::MD;
use crate::ui::styled::StyledExt;
use crate::ui::theme::ActiveTheme;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaletteMode {
    Jump,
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
}

#[derive(Debug, Clone)]
pub struct PaletteEntry {
    pub label: String,
    pub detail: String,
    pub icon: &'static str,
    pub choice: PaletteChoice,
}

#[derive(Clone, Debug)]
pub enum PaletteEvent {
    Selected { mode: PaletteMode, choice: PaletteChoice },
    Closed,
}

pub struct PaletteModal {
    session: Entity<DocumentSession>,
    pub mode: PaletteMode,
    pub query_field: Entity<TextField>,
    pub selected: usize,
    pub entries: Vec<PaletteEntry>,
    pub scroll: ScrollHandle,
    focus: FocusHandle,
    _subscriptions: Vec<gpui::Subscription>,
}

impl EventEmitter<PaletteEvent> for PaletteModal {}

fn path_label(session: &DocumentSession, id: NodeId) -> String {
    let parts: Vec<String> = session
        .ws
        .tree
        .ancestors(id)
        .into_iter()
        .map(|a| markup::plain_text(&session.ws.tree.node(session.ws.tree.source(a)).text).chars().take(24).collect::<String>())
        .collect();
    if parts.is_empty() {
        t!("common.home").into()
    } else {
        parts.join(" › ")
    }
}

impl PaletteModal {
    pub fn new(mode: PaletteMode, session: Entity<DocumentSession>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        let entity = cx.entity();
        let query_field = cx.new(|cx| {
            let entity_for_key = entity.clone();
            TextField::new(cx).with_placeholder(t!("palette.placeholder")).with_embedded(true).on_key_intercept(move |ev, _window, cx| {
                let ks = &ev.keystroke;
                if !ks.modifiers.platform && !ks.modifiers.control && !ks.modifiers.alt {
                    match ks.key.as_str() {
                        "up" => {
                            entity_for_key.update(cx, |this, cx| this.move_selection(-1, cx));
                            return true;
                        }
                        "down" => {
                            entity_for_key.update(cx, |this, cx| this.move_selection(1, cx));
                            return true;
                        }
                        "pageup" => {
                            entity_for_key.update(cx, |this, cx| this.page_selection(-1, cx));
                            return true;
                        }
                        "pagedown" => {
                            entity_for_key.update(cx, |this, cx| this.page_selection(1, cx));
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

        query_field.update(cx, |f, cx| f.focus(window, cx));

        let mut modal = Self {
            session,
            mode,
            query_field,
            selected: 0,
            entries: Vec::new(),
            scroll: ScrollHandle::new(),
            focus,
            _subscriptions: vec![sub],
        };
        modal.refresh(cx);
        modal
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

    pub fn move_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        let n = self.entries.len() as isize;
        if n > 0 {
            self.selected = ((self.selected as isize + delta).rem_euclid(n)) as usize;
            self.scroll.scroll_to_item(self.selected);
        }
        cx.notify();
    }

    pub fn page_selection(&mut self, dir: isize, cx: &mut Context<Self>) {
        const PAGE: isize = 8;
        if !self.entries.is_empty() {
            let max = self.entries.len() as isize - 1;
            self.selected = (self.selected as isize + dir * PAGE).clamp(0, max) as usize;
            self.scroll.scroll_to_item(self.selected);
        }
        cx.notify();
    }

    pub fn confirm(&mut self, cx: &mut Context<Self>) {
        let Some(entry) = self.entries.get(self.selected).cloned() else {
            cx.emit(PaletteEvent::Closed);
            return;
        };
        cx.emit(PaletteEvent::Selected { mode: self.mode.clone(), choice: entry.choice });
    }

    fn new_page_entry(&self, q: &str, session: &DocumentSession) -> Option<PaletteEntry> {
        let name = q.trim();
        if name.is_empty() {
            return None;
        }
        let lower = name.to_lowercase();
        let exists = session.ws.tree.nodes().any(|n| n.mirror == ROOT && markup::plain_text(&n.text).trim().to_lowercase() == lower);
        (!exists).then(|| PaletteEntry {
            label: t!("palette.new_page", name = name),
            detail: t!("palette.on_home").into(),
            icon: "plus",
            choice: PaletteChoice::NewPage(name.to_string()),
        })
    }

    pub fn refresh(&mut self, cx: &App) {
        let q = self.query(cx);
        let session = self.session.read(cx);
        let mut entries = Vec::new();
        match &self.mode {
            PaletteMode::Jump => {
                if q.trim().is_empty() {
                    entries.push(PaletteEntry {
                        label: t!("common.home").into(),
                        detail: String::new(),
                        icon: "house",
                        choice: PaletteChoice::Node(ROOT),
                    });
                    for id in session.ws.tree.starred() {
                        entries.push(PaletteEntry {
                            label: session.node_label(id),
                            detail: path_label(session, id),
                            icon: "star",
                            choice: PaletteChoice::Node(id),
                        });
                    }
                    for s in &session.saved_searches {
                        entries.push(PaletteEntry {
                            label: s.clone(),
                            detail: t!("palette.saved_search").into(),
                            icon: "search",
                            choice: PaletteChoice::Search(s.clone()),
                        });
                    }
                } else {
                    for s in session.saved_searches.iter().filter(|s| s.to_lowercase().contains(&q.to_lowercase())) {
                        entries.push(PaletteEntry {
                            label: s.clone(),
                            detail: t!("palette.saved_search").into(),
                            icon: "search",
                            choice: PaletteChoice::Search(s.clone()),
                        });
                    }
                    for id in flowie_doc::find::quick_find(&session.ws.tree, &q, 40, &[]) {
                        entries.push(PaletteEntry {
                            label: session.node_label(id),
                            detail: path_label(session, id),
                            icon: if session.ws.tree.is_starred(id) { "star" } else { "circle" },
                            choice: PaletteChoice::Node(id),
                        });
                    }
                    let query = q.trim().to_string();
                    entries.push(PaletteEntry {
                        label: t!("palette.search_for", query = query),
                        detail: t!("palette.filter_outline").into(),
                        icon: "search",
                        choice: PaletteChoice::Search(query),
                    });
                    entries.extend(self.new_page_entry(&q, session));
                }
            }
            PaletteMode::MoveTo(ids) | PaletteMode::MirrorTo(ids) => {
                if q.trim().is_empty() {
                    entries.push(PaletteEntry {
                        label: t!("common.home").into(),
                        detail: t!("palette.top_level").into(),
                        icon: "house",
                        choice: PaletteChoice::Node(ROOT),
                    });
                }
                for id in flowie_doc::find::quick_find(&session.ws.tree, &q, 40, ids) {
                    entries.push(PaletteEntry {
                        label: session.node_label(id),
                        detail: path_label(session, id),
                        icon: "corner-down-right",
                        choice: PaletteChoice::Node(id),
                    });
                }
                entries.extend(self.new_page_entry(&q, session));
            }
            PaletteMode::LinkTo { node, .. } => {
                let ids = if q.trim().is_empty() {
                    session.ws.tree.starred().collect()
                } else {
                    flowie_doc::find::quick_find(&session.ws.tree, &q, 40, &[])
                };
                for id in ids.into_iter().filter(|id| id != node) {
                    entries.push(PaletteEntry {
                        label: session.node_label(id),
                        detail: path_label(session, id),
                        icon: "link",
                        choice: PaletteChoice::Node(id),
                    });
                }
                entries.extend(self.new_page_entry(&q, session));
            }
            PaletteMode::Mirror { after } => {
                let ids = if q.trim().is_empty() {
                    session.ws.tree.starred().collect()
                } else {
                    flowie_doc::find::quick_find(&session.ws.tree, &q, 40, &[])
                };
                for id in ids.into_iter().filter(|id| id != after) {
                    entries.push(PaletteEntry {
                        label: session.node_label(id),
                        detail: path_label(session, id),
                        icon: "link",
                        choice: PaletteChoice::Node(id),
                    });
                }
            }
            PaletteMode::ImportTo => {
                if q.trim().is_empty() {
                    entries.push(PaletteEntry {
                        label: t!("common.home").into(),
                        detail: t!("palette.top_level").into(),
                        icon: "house",
                        choice: PaletteChoice::Node(ROOT),
                    });
                }
                let ids = if q.trim().is_empty() {
                    session.ws.tree.starred().collect()
                } else {
                    flowie_doc::find::quick_find(&session.ws.tree, &q, 40, &[])
                };
                for id in ids {
                    entries.push(PaletteEntry {
                        label: session.node_label(id),
                        detail: path_label(session, id),
                        icon: "link",
                        choice: PaletteChoice::Node(id),
                    });
                }
            }
        }
        self.selected = self.selected.min(entries.len().saturating_sub(1));
        self.entries = entries;
        self.scroll.scroll_to_item(self.selected);
    }
}

impl Render for PaletteModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let title = match self.mode {
            PaletteMode::Jump => t!("palette.title.jump"),
            PaletteMode::MoveTo(_) => t!("palette.title.move"),
            PaletteMode::MirrorTo(_) => t!("palette.title.mirror_to"),
            PaletteMode::LinkTo { .. } => t!("palette.title.link"),
            PaletteMode::Mirror { .. } => t!("palette.title.mirror"),
            PaletteMode::ImportTo => t!("palette.title.import_to"),
        };
        let selected = self.selected;
        let rows = self.entries.iter().enumerate().map(|(i, e)| {
            let on = i == selected;
            let icon = if e.icon == "star" && !on { theme.colors.star } else { icon_color(theme, on) };
            ListRow::new(("palette", i), on)
                .h(px(32.))
                .child(IconSlot::new(e.icon).size(MD).color(icon))
                .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().child(e.label.clone()))
                .child(
                    div()
                        .max_w(px(220.))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_size(theme.font_size.caption)
                        .text_color(detail_color(theme, on))
                        .child(e.detail.clone()),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.selected = i;
                    this.confirm(cx);
                }))
        });

        Scrim::new()
            .track_focus(&self.focus)
            .items_start()
            .on_left_mouse_down(cx.listener(|_, _, _, cx| cx.emit(PaletteEvent::Closed)))
            .child(
                Sheet::new("palette-card")
                    .mt(px(90.))
                    .w(px(580.))
                    .max_h(px(470.))
                    .v_flex()
                    .p(px(6.))
                    .child(Overline::new(title).px_3().pt_1())
                    .child(div().mx_3().my_2().child(self.query_field.clone()))
                    .child(div().h(px(1.)).bg(theme.colors.divider).mb_1())
                    .child(
                        ScrollArea::new(
                            "palette-bar",
                            &self.scroll,
                            div().id("palette-list").size_full().overflow_y_scroll().track_scroll(&self.scroll).children(rows),
                        )
                        .flex_1()
                        .min_h_0(),
                    ),
            )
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
    fn palette_arrow_keys_clamp_at_edges(cx: &mut TestAppContext) {
        let (modal, cx) = open_palette_with_starred(25, cx);
        let len = modal.read_with(cx, |m, _| m.entries.len());
        assert_eq!(len, 26);

        // At top (index 0): pressing up should stay at 0 rather than wrapping into the bottom void.
        cx.simulate_keystrokes("up");
        cx.run_until_parked();
        let sel_after_up = modal.read_with(cx, |m, _| m.selected);
        assert_eq!(sel_after_up, 0, "BUG confirmed: pressing Up at index 0 wrapped to index {sel_after_up}");

        // Move to the bottommost entry, then press down again.
        modal.update(cx, |m, cx| {
            m.selected = len - 1;
            cx.notify();
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("down");
        cx.run_until_parked();
        let sel_after_down = modal.read_with(cx, |m, _| m.selected);
        assert_eq!(sel_after_down, len - 1, "BUG confirmed: pressing Down at last index {} wrapped to index {sel_after_down}", len - 1);
    }

    #[gpui::test]
    fn palette_overflow_list_is_scrollable_within_sheet_max_height(cx: &mut TestAppContext) {
        let (modal, cx) = open_palette_with_starred(25, cx);

        // Navigate down to the last row.
        for _ in 0..25 {
            cx.simulate_keystrokes("down");
        }
        cx.run_until_parked();

        let (bounds, max_off, offset, selected, item_bounds) = modal.read_with(cx, |m, _| {
            (m.scroll.bounds(), m.scroll.max_offset(), m.scroll.offset(), m.selected, m.scroll.bounds_for_item(m.selected))
        });
        assert!(
            bounds.size.height <= px(470.) && max_off.y > px(0.),
            "BUG confirmed: palette-list bounds grew to {:?} (exceeding Sheet max_h 470px) with max_offset={:?}, offset={:?}, selected={selected}, item_bounds={:?}",
            bounds.size,
            max_off,
            offset,
            item_bounds
        );
    }
}
