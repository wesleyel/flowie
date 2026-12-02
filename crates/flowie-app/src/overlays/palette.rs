//! Standalone modal palette for quick jump, move-to, mirror-to, link-to, and import destination.

use flowie_core::{markup, NodeId, ROOT};
use gpui::{div, prelude::*, px, App, Context, Entity, EventEmitter, FocusHandle, MouseButton, Render, ScrollHandle, Window};

use crate::i18n::t;
use crate::services::session::DocumentSession;
use crate::ui::text_field::{TextField, TextFieldEvent};
use crate::ui::theme::active_theme;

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
        let theme = active_theme(cx);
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
            let icon = if e.icon == "star" && !on { theme.star } else { crate::ui::list::icon_color(theme, on) };
            crate::ui::list::row(theme, ("palette", i), on)
                .h(px(32.))
                .child(crate::ui::icons::slot(e.icon, crate::ui::icons::MD, icon))
                .child(div().flex_1().min_w_0().overflow_hidden().whitespace_nowrap().child(e.label.clone()))
                .child(
                    div()
                        .max_w(px(220.))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .text_size(px(12.))
                        .text_color(crate::ui::list::detail_color(theme, on))
                        .child(e.detail.clone()),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.selected = i;
                    this.confirm(cx);
                }))
        });

        crate::ui::surface::scrim(theme)
            .track_focus(&self.focus)
            .items_start()
            .on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| cx.emit(PaletteEvent::Closed)))
            .child(
                crate::ui::surface::sheet(theme, "palette-card")
                    .mt(px(90.))
                    .w(px(580.))
                    .max_h(px(470.))
                    .flex()
                    .flex_col()
                    .p(px(6.))
                    .child(crate::ui::text::overline(theme, title).px_3().pt_1())
                    .child(div().mx_3().my_2().child(self.query_field.clone()))
                    .child(div().h(px(1.)).bg(theme.divider).mb_1())
                    .child(
                        crate::ui::scrollbar::area(
                            "palette-bar",
                            &self.scroll,
                            theme,
                            div().id("palette-list").size_full().overflow_y_scroll().track_scroll(&self.scroll).children(rows),
                        )
                        .flex_1()
                        .min_h_0(),
                    ),
            )
    }
}
