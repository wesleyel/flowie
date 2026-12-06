//! Standalone modal palette for quick jump, move-to, mirror-to, link-to, and import destination.

use crate::search_work;
use flowie_core::{markup, NodeId, ROOT};
use flowie_doc::find::QuickFind;
use gpui::{div, prelude::*, px, App, Context, Entity, EventEmitter, FocusHandle, Render, ScrollHandle, Window};

use crate::components::list::{detail_color, icon_color};
use crate::components::{IconSlot, ListRow, Overline, Scrim, ScrollArea, Sheet, TextField, TextFieldEvent};
use crate::i18n::t;
use crate::services::session::{DocumentSession, SessionEvent};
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

const ROW_HEIGHT: f32 = 32.;

pub struct PaletteModal {
    session: Entity<DocumentSession>,
    pub mode: PaletteMode,
    pub query_field: Entity<TextField>,
    pub selected: usize,
    pub entries: Vec<PaletteEntry>,
    pub scroll: ScrollHandle,
    search_task: Option<gpui::Task<()>>,
    confirm_when_ready: bool,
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
        let entity = cx.weak_entity();
        let query_field = cx.new(|cx| {
            let entity_for_key = entity.clone();
            TextField::new(cx).with_placeholder(t!("palette.placeholder")).with_embedded(true).on_key_intercept(move |ev, _window, cx| {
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
        let reset_sub = cx.subscribe(&session, |this, _, event: &SessionEvent, cx| {
            if matches!(event, SessionEvent::WorkspaceReset) {
                this.search_task = None;
                cx.emit(PaletteEvent::Closed);
            }
        });
        let bounds_sub = cx.observe_window_bounds(window, |this, _, cx| {
            this.scroll.scroll_to_item(this.selected);
            cx.notify();
        });
        query_field.update(cx, |f, cx| f.focus(window, cx));

        let mut modal = Self {
            session,
            mode,
            query_field,
            selected: 0,
            entries: Vec::new(),
            scroll: ScrollHandle::new(),
            search_task: None,
            confirm_when_ready: false,
            focus,
            _subscriptions: vec![sub, reset_sub, bounds_sub],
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
        if self.search_task.is_some() {
            self.selected = self.selected.saturating_add_signed(delta);
        } else if !self.entries.is_empty() {
            let last = self.entries.len() - 1;
            self.selected = self.selected.saturating_add_signed(delta).min(last);
            self.scroll.scroll_to_item(self.selected);
        }
        cx.notify();
    }

    pub fn page_selection(&mut self, dir: isize, cx: &mut Context<Self>) {
        const PAGE: isize = 8;
        self.move_selection(dir * PAGE, cx);
    }

    pub fn confirm(&mut self, cx: &mut Context<Self>) {
        if self.search_task.is_some() {
            self.confirm_when_ready = true;
            return;
        }
        let Some(entry) = self.entries.get(self.selected).cloned() else {
            cx.emit(PaletteEvent::Closed);
            return;
        };
        cx.emit(PaletteEvent::Selected { mode: self.mode.clone(), choice: entry.choice });
    }

    fn new_page_entry(&self, q: &str, exists: bool) -> Option<PaletteEntry> {
        let name = q.trim();
        if name.is_empty() {
            return None;
        }
        (!exists).then(|| PaletteEntry {
            label: t!("palette.new_page", name = name),
            detail: t!("palette.on_home").into(),
            icon: "plus",
            choice: PaletteChoice::NewPage(name.to_string()),
        })
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.search_task = None;
        self.confirm_when_ready = false;
        let q = self.query(cx);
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
        let revision = tree.revision();
        let mut pending = Some(scan);
        self.search_task = Some(search_work::schedule(cx, move |this, cx| {
            let tree = &this.session.read(cx).ws.tree;
            if tree.revision() != revision {
                let confirm = this.confirm_when_ready;
                this.refresh(cx);
                if confirm {
                    this.confirm(cx);
                }
                return true;
            }
            let scan = pending.as_mut().unwrap();
            if !search_work::run_slice(|n| scan.advance(tree, n)) {
                return false;
            }
            let (hits, exists) = pending.take().unwrap().finish();
            this.search_task = None;
            this.build_entries(&q, hits, exists, cx);
            if std::mem::take(&mut this.confirm_when_ready) {
                this.confirm(cx);
            }
            cx.notify();
            true
        }));
    }

    fn build_entries(&mut self, q: &str, hits: Vec<NodeId>, label_exists: bool, cx: &App) {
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
                    for id in hits {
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
                    let lower = q.to_lowercase();
                    for s in session.saved_searches.iter().filter(|s| s.to_lowercase().contains(&lower)) {
                        entries.push(PaletteEntry {
                            label: s.clone(),
                            detail: t!("palette.saved_search").into(),
                            icon: "search",
                            choice: PaletteChoice::Search(s.clone()),
                        });
                    }
                    for id in hits {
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
                    entries.extend(self.new_page_entry(q, label_exists));
                }
            }
            PaletteMode::MoveTo(_) | PaletteMode::MirrorTo(_) => {
                if q.trim().is_empty() {
                    entries.push(PaletteEntry {
                        label: t!("common.home").into(),
                        detail: t!("palette.top_level").into(),
                        icon: "house",
                        choice: PaletteChoice::Node(ROOT),
                    });
                }
                for id in hits {
                    entries.push(PaletteEntry {
                        label: session.node_label(id),
                        detail: path_label(session, id),
                        icon: "corner-down-right",
                        choice: PaletteChoice::Node(id),
                    });
                }
                entries.extend(self.new_page_entry(q, label_exists));
            }
            PaletteMode::LinkTo { node, .. } => {
                for id in hits.into_iter().filter(|id| id != node) {
                    entries.push(PaletteEntry {
                        label: session.node_label(id),
                        detail: path_label(session, id),
                        icon: "link",
                        choice: PaletteChoice::Node(id),
                    });
                }
                entries.extend(self.new_page_entry(q, label_exists));
            }
            PaletteMode::Mirror { after } => {
                for id in hits.into_iter().filter(|id| id != after) {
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
                for id in hits {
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let viewport = window.viewport_size();
        let top = (viewport.height * 0.12).min(px(90.));
        let max_height = (viewport.height - top - px(8.)).clamp(px(0.), px(470.));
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
                .h(px(ROW_HEIGHT))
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
                    .mt(top)
                    .w(px(580.))
                    .max_w(gpui::relative(0.95))
                    .max_h(max_height)
                    .v_flex()
                    .p(px(6.))
                    .child(Overline::new(title).px_3().pt_1())
                    .child(div().mx_3().my_2().child(self.query_field.clone()))
                    .child(div().h(px(1.)).bg(theme.colors.divider).mb_1())
                    .child(
                        ScrollArea::new(
                            "palette-bar",
                            &self.scroll,
                            div().id("palette-list").absolute().inset_0().overflow_y_scroll().track_scroll(&self.scroll).children(rows),
                        )
                        // Short lists fit their rows. Longer lists shrink to the space below the query field.
                        .h(px(ROW_HEIGHT * self.entries.len() as f32))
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

    fn assert_selection_visible(modal: &Entity<PaletteModal>, cx: &gpui::VisualTestContext, expected: usize) {
        modal.read_with(cx, |m, _| {
            assert_eq!(m.selected, expected);
            let view = m.scroll.bounds();
            let row = m.scroll.bounds_for_item(expected).expect("selected row laid out");
            let offset = m.scroll.offset().y;
            assert!(
                row.top() + offset >= view.top() && row.bottom() + offset <= view.bottom(),
                "row {expected}: {row:?}, viewport {view:?}, offset {offset:?}"
            );
        });
    }

    #[gpui::test]
    fn palette_arrow_keys_clamp_at_edges(cx: &mut TestAppContext) {
        let (modal, cx) = open_palette_with_starred(25, cx);
        for (key, expected) in [("up", 0), ("pagedown", 8), ("pagedown", 16), ("pagedown", 24), ("down", 25), ("down", 25), ("pageup", 17)]
        {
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
        assert_selection_visible(&modal, cx, 8);
        let window_size = size(px(400.), px(320.));
        cx.simulate_resize(window_size);
        cx.run_until_parked();
        assert_selection_visible(&modal, cx, 8);
        modal.read_with(cx, |m, _| {
            let bounds = m.scroll.bounds();
            assert!(bounds.top() > px(0.) && bounds.bottom() <= window_size.height);
            assert!(bounds.left() >= px(0.) && bounds.right() <= window_size.width);
            assert!(m.scroll.max_offset().y > px(0.));
        });
        for i in 9..=25 {
            cx.simulate_keystrokes("down");
            cx.run_until_parked();
            assert_selection_visible(&modal, cx, i);
        }
        for expected in [17, 9, 1, 0] {
            cx.simulate_keystrokes("pageup");
            cx.run_until_parked();
            assert_selection_visible(&modal, cx, expected);
        }
    }

    #[gpui::test]
    fn palette_search_confirms_latest_committed_ime_text(cx: &mut TestAppContext) {
        use gpui::EntityInputHandler;
        let mut tree = crate::search_work::large_test_tree();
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
    fn short_palette_fits_its_rows(cx: &mut TestAppContext) {
        let (modal, cx) = open_palette_with_starred(1, cx);
        modal.read_with(cx, |m, _| {
            assert_eq!(m.scroll.bounds().size.height, px(2. * ROW_HEIGHT));
            assert_eq!(m.scroll.max_offset().y, px(0.));
        });
    }
}
