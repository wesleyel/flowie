//! Zoom navigation, scroll restoration, live search bar, and smooth wheel scroll.

use flowie_core::{NodeId, Query, ViewOptions, ROOT};
use gpui::{div, prelude::*, px, AnyElement, App, Context, ListState, Pixels, Window};

use crate::components::IconButton;
use crate::i18n::t;
use crate::pages::PageEvent;
use crate::platform::Instant;
use crate::ui::anim::{self, Tween};
use crate::ui::theme::ActiveTheme;

use super::{Edit, NodePage, Target, HEAD};

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PageScroll {
    pub top_row: NodeId,
    pub offset: Pixels,
}

impl PageScroll {
    pub fn encode(self, zoom: NodeId) -> String {
        format!("{zoom}:{}:{}", self.top_row, f32::from(self.offset))
    }

    pub fn decode(v: &str) -> Option<(NodeId, Self)> {
        let mut it = v.split(':');
        let zoom = it.next()?.parse().ok()?;
        let top_row = it.next()?.parse().ok()?;
        let offset = px(it.next()?.parse().ok()?);
        Some((zoom, PageScroll { top_row, offset }))
    }
}

pub(super) const SEARCH_CLOSED_W: f32 = 28.;
pub(super) const SEARCH_OPEN_W: f32 = 240.;

#[derive(Default)]
pub struct WheelScroll {
    pending: Pixels,
    last_frame: Option<Instant>,
}

impl WheelScroll {
    const TAU: f32 = 0.06;

    pub fn stop(&mut self) {
        self.pending = Pixels::ZERO;
    }

    pub fn running(&self) -> bool {
        self.pending != Pixels::ZERO
    }

    pub fn push(&mut self, distance: Pixels) {
        if (distance > Pixels::ZERO) != (self.pending > Pixels::ZERO) {
            self.pending = Pixels::ZERO;
        }
        if !self.running() {
            self.last_frame = Some(Instant::now());
        }
        self.pending += distance;
    }

    pub fn step(&mut self, list: &ListState) {
        if !self.running() {
            return;
        }
        let now = Instant::now();
        let dt = self.last_frame.map_or(1. / 60., |t| now.duration_since(t).as_secs_f32()).min(0.05);
        self.last_frame = Some(now);
        let mut step = self.pending * (1. - (-dt / Self::TAU).exp());
        if (self.pending - step).abs() < px(0.5) {
            step = self.pending;
        }
        let top = -list.scroll_px_offset_for_scrollbar().y;
        list.set_offset_from_scrollbar(gpui::point(Pixels::ZERO, -(top + step)));
        let moved = -list.scroll_px_offset_for_scrollbar().y - top;
        if (moved - step).abs() > px(0.5) {
            self.pending = Pixels::ZERO;
        } else {
            self.pending -= step;
        }
    }
}

impl NodePage {
    pub fn zoom_to(&mut self, id: NodeId, window: &mut Window, cx: &mut Context<Self>) {
        let id = {
            let s = self.session.read(cx);
            if s.ws.tree.contains(id) {
                id
            } else {
                ROOT
            }
        };
        if id != self.zoom {
            if self.ephemeral {
                self.open_zoom(id, true, window, cx);
            } else {
                cx.emit(PageEvent::Navigate(crate::pages::PageRoute::Node(id)));
            }
        } else {
            self.open_zoom(id, true, window, cx);
        }
    }

    pub fn remember_scroll(&mut self) {
        if !self.query.is_empty() {
            return;
        }
        let anchor = self.scroll_anchor();
        if anchor.top_row == self.zoom {
            self.page_scrolls.remove(&self.zoom);
        } else {
            self.page_scrolls.insert(self.zoom, anchor);
        }
    }

    /// Where the page is scrolled, as the row at the top and how far into it. The page's own
    /// title stands for the header above the rows. Rows keep their place when heights change,
    /// which a pixel offset doesn't once the page has been rebuilt.
    pub fn scroll_anchor(&self) -> PageScroll {
        let scroll = self.list.logical_scroll_top();
        let top_row = scroll.item_ix.checked_sub(HEAD).and_then(|ix| self.display.get(ix)).map_or(self.zoom, |d| d.row.id);
        PageScroll { top_row, offset: scroll.offset_in_item }
    }

    /// Scroll back to what [`Self::scroll_anchor`] saw; false when that row is no longer shown.
    pub fn scroll_to_anchor(&mut self, anchor: PageScroll) -> bool {
        let item_ix = if anchor.top_row == self.zoom {
            0
        } else {
            match self.display_index(anchor.top_row) {
                Some(ix) => ix + HEAD,
                None => return false,
            }
        };
        self.wheel.stop();
        self.list.scroll_to(gpui::ListOffset { item_ix, offset_in_item: anchor.offset });
        true
    }

    /// Switch to `id` while the page isn't being drawn (no window at hand yet). Saves where
    /// the page being left was scrolled and which page it was, so the `open_zoom` that
    /// follows can bring both back: rebuilding the rows first would lose them.
    pub fn prepare_zoom(&mut self, id: NodeId, cx: &mut Context<Self>) {
        if id == self.zoom {
            return;
        }
        if self.left_from.is_none() {
            self.remember_scroll();
            self.left_from = Some(self.zoom);
        }
        self.zoom = id;
        self.refresh_reset(cx);
    }

    pub fn restore_scroll(&mut self) -> Option<NodeId> {
        if !self.query.is_empty() {
            return None;
        }
        let s = *self.page_scrolls.get(&self.zoom)?;
        let row = self.display_index(s.top_row)?;
        if row == 0 && s.offset <= px(0.) {
            return None;
        }
        self.list.scroll_to(gpui::ListOffset { item_ix: row + HEAD, offset_in_item: s.offset });
        Some(s.top_row)
    }

    pub fn open_zoom(&mut self, id: NodeId, pick_default_caret: bool, window: &mut Window, cx: &mut Context<Self>) {
        let id = {
            let s = self.session.read(cx);
            if s.ws.tree.contains(id) {
                id
            } else {
                ROOT
            }
        };
        self.popover.close();
        let came_from = match self.left_from.take() {
            Some(from) => from,
            None => {
                self.remember_scroll();
                self.zoom
            }
        };
        self.zoom = id;
        self.session.update(cx, |s, _| {
            s.see_around(id);
            s.ws.history.seal();
            s.ws.set_meta("zoom", &id.to_string());
        });
        self.block = None;
        self.inline = None;
        self.anims.clear();
        self.refresh_reset(cx);
        self.zoom_tween = Some(Tween::new(anim::ZOOM));
        let top = self.restore_scroll();
        if pick_default_caret {
            let s = self.session.read(cx);
            let target = if s.ws.tree.is_ancestor(id, came_from) && self.row_index(came_from).is_some() {
                Some(came_from)
            } else {
                top.filter(|&t| self.row_index(t).is_some()).or_else(|| self.rows.first().map(|r| r.id))
            };
            match target {
                Some(t) => {
                    let len = s.ws.tree.node(t).text.len();
                    self.set_edit_only(Some(Edit::new(Target::Text(t), len)), cx);
                    self.reveal(t);
                }
                None if id != ROOT => {
                    let len = s.ws.tree.node(id).text.len();
                    self.set_edit_only(Some(Edit::new(Target::Text(id), len)), cx);
                }
                None => self.set_edit_only(None, cx),
            }
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    pub fn zoom_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.block.map(|b| b.head).or_else(|| self.editing_node());
        if let Some(id) = id {
            if id != self.zoom {
                self.zoom_to(id, window, cx);
            }
        }
    }

    pub fn zoom_out(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.zoom != ROOT {
            let parent = self.session.read(cx).ws.tree.parent(self.zoom);
            self.zoom_to(parent, window, cx);
        }
    }

    pub fn parse_query(&self, text: &str, cx: &App) -> Query {
        let mut q = Query::parse(text);
        if text.contains("is:new") {
            q.set_new(self.session.read(cx).unread_roots());
        }
        q
    }

    pub fn view_options(&self, cx: &App) -> ViewOptions {
        let q = self.parse_query(&self.query, cx);
        let hide_completed = self.session.read(cx).hide_completed;
        ViewOptions { hide_completed, query: (!q.is_empty()).then_some(q) }
    }

    pub fn find(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search_field.update(cx, |f, cx| {
            f.focus(window, cx);
            f.select_all_text(cx);
        });
        cx.notify();
    }

    pub fn set_query(&mut self, q: String, cx: &mut Context<Self>) {
        if q == self.query {
            return;
        }
        if self.query.is_empty() {
            self.remember_scroll();
        }
        self.query = q.clone();
        self.search_field.update(cx, |f, cx| {
            if f.text() != q {
                f.set_text(q, false, cx);
            }
        });
        self.refresh_reset(cx);
        self.restore_scroll();
        cx.notify();
    }

    pub fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_query(String::new(), cx);
        self.search_field.update(cx, |f, cx| f.focus(window, cx));
    }

    pub fn search_for(&mut self, q: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.set_query(q.to_string(), cx);
        self.search_field.update(cx, |f, cx| f.focus(window, cx));
    }

    pub fn save_search(&mut self, cx: &mut Context<Self>) {
        let q = self.query.trim().to_string();
        if q.is_empty() {
            return;
        }
        let shortcut = crate::commands::keymap::hint("jump", self.config.read(cx).config());
        let was_saved = self.session.read(cx).saved_searches.contains(&q);
        self.session.update(cx, |s, cx| s.toggle_saved_search(&q, &shortcut, cx));
        if !was_saved {
            cx.emit(PageEvent::Toast(t!("toast.search_saved", query = q, shortcut = shortcut)));
        } else {
            cx.emit(PageEvent::Toast(t!("toast.search_removed", query = q)));
        }
        cx.notify();
    }

    pub fn jump_match(&mut self, dir: isize, window: &mut Window, cx: &mut Context<Self>) {
        let q = self.parse_query(&self.query, cx);
        if q.is_empty() {
            return;
        }
        let hits: Vec<NodeId> = {
            let s = self.session.read(cx);
            self.rows.iter().map(|r| r.id).filter(|id| q.matches(s.ws.tree.node(s.ws.tree.source(*id)))).collect()
        };
        if hits.is_empty() {
            return;
        }
        let cur = self.editing_node().and_then(|id| hits.iter().position(|h| *h == id));
        let next = match cur {
            Some(i) => (i as isize + dir).rem_euclid(hits.len() as isize) as usize,
            None if dir > 0 => 0,
            None => hits.len() - 1,
        };
        let id = hits[next];
        let len = {
            let s = self.session.read(cx);
            s.ws.tree.node(s.ws.tree.source(id)).text.len()
        };
        self.start_edit(Target::Text(id), len, window, cx);
        cx.emit(PageEvent::Toast(t!("toast.match", index = next + 1, total = hits.len())));
    }

    pub(super) fn search_openness(&mut self, window: &Window, cx: &App) -> f32 {
        let open = !self.query.is_empty() || self.search_field.read(cx).is_focused(window);
        if open != self.search_open {
            let from = self.current_search_openness();
            self.search_open = open;
            self.search_tween = Some((Tween::new(anim::SEARCH), from));
        }
        self.current_search_openness()
    }

    fn current_search_openness(&self) -> f32 {
        let to = if self.search_open { 1. } else { 0. };
        match self.search_tween {
            Some((t, from)) => from + (to - from) * crate::ui::anim::ease_in_out(t.t()),
            None => to,
        }
    }

    pub(super) fn render_search(&mut self, openness: f32, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        if openness <= 0. {
            return IconButton::tool("search-icon", "search")
                .color(theme.colors.muted)
                .on_click(cx.listener(|this, _, window, cx| this.find(window, cx)))
                .into_any_element();
        }
        let compact = crate::pages::is_compact(window);
        let open_w = if compact { (f32::from(window.viewport_size().width) - 64.).max(140.) } else { SEARCH_OPEN_W };
        let w = SEARCH_CLOSED_W + (open_w - SEARCH_CLOSED_W) * openness;
        self.search_field.update(cx, |f, _| {
            f.width_px = if compact { None } else { Some(w) };
        });
        div()
            .when(compact, |d| d.w_full())
            .when(!compact, |d| d.w(px(w)))
            .overflow_hidden()
            .opacity(openness)
            .child(self.search_field.clone())
            .into_any_element()
    }

    pub fn scroll_to_top(&mut self, cx: &mut Context<Self>) {
        self.wheel.stop();
        self.follow_edit = 0;
        self.list.scroll_to(gpui::ListOffset { item_ix: 0, offset_in_item: px(0.) });
        cx.notify();
    }

    pub fn scroll_to_bottom(&mut self, cx: &mut Context<Self>) {
        self.wheel.stop();
        self.follow_edit = 0;
        self.list.scroll_to_end();
        cx.notify();
    }

    pub(super) fn outline_page_step(&self) -> f32 {
        super::heights::Heights::page_step(&self.list, 40.)
    }

    pub(super) fn scroll_outline_page(&mut self, dir: isize) {
        self.wheel.stop();
        let step = self.outline_page_step();
        if step <= 0. {
            return;
        }
        if let Some(top) = self.heights.scroll_top(&self.list, self.zoom) {
            if self.heights.scroll_to_px(&self.list, (top + dir as f32 * step).max(0.)) {
                return;
            }
        }
        let top = -self.list.scroll_px_offset_for_scrollbar().y;
        self.list.set_offset_from_scrollbar(gpui::point(Pixels::ZERO, -(top + px(dir as f32 * step))));
    }

    pub(super) fn page_target_row(&self, from: NodeId, dir: isize) -> Option<NodeId> {
        if self.rows.is_empty() {
            return None;
        }
        let step = self.outline_page_step();
        if step > 0. {
            if let Some(target) = self.page_row_by_height(from, dir, step) {
                return Some(target);
            }
        }
        let cur = self.row_index(from)?;
        let count = (f32::from(self.list.viewport_bounds().size.height) / 30.).floor().max(1.) as isize;
        let ix = (cur as isize + dir * count).clamp(0, self.rows.len().saturating_sub(1) as isize) as usize;
        Some(self.rows[ix].id)
    }

    fn page_row_by_height(&self, from: NodeId, dir: isize, step: f32) -> Option<NodeId> {
        let from_ix = self.list_item(from)?;
        let (top, h) = self.heights.item_span(from_ix)?;
        let edge = (top + h * 0.5 + dir as f32 * step).max(0.);
        let mut target_ix = self.heights.item_at_px(edge)?;
        let first_row = HEAD;
        let last_row = self.display.len().checked_sub(1)? + HEAD;
        target_ix = target_ix.clamp(first_row, last_row);
        if dir > 0 {
            while target_ix < last_row && self.display.get(target_ix - HEAD).is_some_and(|d| d.leaving) {
                target_ix += 1;
            }
        } else {
            while target_ix > first_row && self.display.get(target_ix - HEAD).is_some_and(|d| d.leaving) {
                target_ix -= 1;
            }
        }
        let d = self.display.get(target_ix - HEAD)?;
        (!d.leaving).then_some(d.row.id)
    }

    pub(super) fn scroll_page_to_row(&mut self, dir: isize, target: NodeId) {
        self.wheel.stop();
        let Some(ix) = self.list_item(target) else { return };
        let view = super::heights::Heights::viewport_height(&self.list);
        if let Some((row_top, row_h)) = self.heights.item_span(ix) {
            if view > 0. {
                let top_px = if dir < 0 { row_top } else { (row_top + row_h - view).max(0.) };
                if self.heights.scroll_to_px(&self.list, top_px) {
                    return;
                }
            }
        }
        self.reveal(target);
    }

    pub(super) fn top_visible_row(&self) -> Option<NodeId> {
        let ix = self.list.logical_scroll_top().item_ix.saturating_sub(HEAD);
        (ix..self.display.len()).find(|&i| !self.display[i].leaving).map(|i| self.display[i].row.id)
    }

    pub(super) fn content_width(&self, window: &Window, cx: &App) -> f32 {
        let win = f32::from(window.viewport_size().width);
        self.config.read(cx).config().content_width.max_px().map_or(win, |max| win.min(max))
    }
}
