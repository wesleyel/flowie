//! Floating popover inside `NodePage`: references, truncated path levels,
//! internal link hover previews, and imported-root source hints.

use std::time::Duration;

use flowie_core::tree::{NodeId, ROOT};
use gpui::{
    anchored, deferred, div, point, prelude::*, px, AnyElement, Context, MouseButton, MouseDownEvent, Pixels, Point, Stateful, Task, Window,
};

use crate::components::{HoverRow, Popover, ScrollArea};
use crate::i18n::t;
use crate::ui::theme::ActiveTheme;

use super::NodePage;

const HOVER_OPEN: Duration = Duration::from_millis(280);
const HOVER_CLOSE: Duration = Duration::from_millis(220);
const LINK_PREVIEW_CHILDREN: usize = 5;

#[derive(Clone, Debug, PartialEq)]
pub enum PopoverKind {
    References(NodeId),
    Path(Vec<NodeId>),
    Link(NodeId),
    Import(NodeId),
}

struct Open {
    kind: PopoverKind,
    at: Point<Pixels>,
    pinned: bool,
    over_anchor: bool,
    over_popup: bool,
}

#[derive(Default)]
pub struct PopoverState {
    open: Option<Open>,
    timer: Option<Task<()>>,
    closed_by: Option<(PopoverKind, Point<Pixels>)>,
    pending: Option<PopoverKind>,
}

impl flowie_editor::reconcile::NamesBullets for PopoverState {
    fn close_if_gone(&mut self, live: &dyn Fn(NodeId) -> bool) {
        self.close_if_gone(live);
    }
}

impl PopoverState {
    pub fn close(&mut self) -> bool {
        self.timer = None;
        self.open.take().is_some()
    }

    pub fn is_open(&self, kind: &PopoverKind) -> bool {
        self.open.as_ref().is_some_and(|o| &o.kind == kind)
    }

    pub fn any_open(&self) -> bool {
        self.open.is_some()
    }

    #[cfg(feature = "screenshots")]
    pub fn shot_open(&mut self, kind: PopoverKind, at: Point<Pixels>) {
        self.timer = None;
        self.pending = None;
        self.open = Some(Open { kind, at, pinned: true, over_anchor: true, over_popup: false });
    }

    /// Close the open popover (and forget a pending one) when it names a bullet `live` rejects.
    pub fn close_if_gone(&mut self, live: &dyn Fn(NodeId) -> bool) -> bool {
        let names_gone = |kind: &PopoverKind| match kind {
            PopoverKind::References(id) | PopoverKind::Link(id) | PopoverKind::Import(id) => !live(*id),
            PopoverKind::Path(ids) => ids.iter().any(|id| !live(*id)),
        };
        if self.pending.as_ref().is_some_and(names_gone) {
            self.pending = None;
            self.timer = None;
        }
        if self.open.as_ref().is_some_and(|o| names_gone(&o.kind)) {
            return self.close();
        }
        false
    }
}

impl NodePage {
    pub fn popover_anchor(&self, el: Stateful<gpui::Div>, kind: PopoverKind, press: bool, cx: &mut Context<Self>) -> Stateful<gpui::Div> {
        let el = if press {
            let kind = kind.clone();
            el.on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    let p = &mut this.popover;
                    let toggled_off = p.closed_by.take().is_some_and(|(k, at)| k == kind && at == ev.position);
                    let pinned_here = p.open.as_ref().is_some_and(|o| o.kind == kind && o.pinned);
                    p.timer = None;
                    p.open = (!toggled_off && !pinned_here).then(|| Open {
                        kind: kind.clone(),
                        at: ev.position,
                        pinned: true,
                        over_anchor: true,
                        over_popup: false,
                    });
                    cx.notify();
                }),
            )
        } else {
            el
        };
        el.on_hover(cx.listener(move |this, hovered: &bool, window, cx| {
            let p = &mut this.popover;
            if *hovered {
                if let Some(o) = p.open.as_mut().filter(|o| o.kind == kind) {
                    o.over_anchor = true;
                    p.timer = None;
                    return;
                }
                if p.open.as_ref().is_some_and(|o| o.pinned) {
                    return;
                }
                let (kind, at) = (kind.clone(), window.mouse_position());
                p.pending = None;
                p.timer = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(HOVER_OPEN).await;
                    this.update(cx, |this, cx| {
                        this.popover.timer = None;
                        this.popover_scroll = gpui::ScrollHandle::new();
                        this.popover.open = Some(Open { kind, at, pinned: false, over_anchor: true, over_popup: false });
                        cx.notify();
                    })
                    .ok();
                }));
            } else if let Some(o) = p.open.as_mut().filter(|o| o.kind == kind) {
                o.over_anchor = false;
                this.schedule_popover_close(cx);
            } else if p.open.is_none() {
                p.timer = None;
            }
        }))
    }

    pub fn popover_hover_at(&mut self, kind: Option<PopoverKind>, at: Point<Pixels>, cx: &mut Context<Self>) {
        let p = &mut self.popover;
        let Some(kind) = kind else {
            if p.pending.take().is_some() {
                p.timer = None;
            }
            if let Some(o) = p.open.as_mut().filter(|o| !o.pinned && o.over_anchor && matches!(o.kind, PopoverKind::Link(_))) {
                o.over_anchor = false;
                self.schedule_popover_close(cx);
            }
            return;
        };
        if let Some(o) = p.open.as_mut().filter(|o| o.kind == kind) {
            if !o.over_anchor {
                o.over_anchor = true;
                p.timer = None;
            }
            return;
        }
        if p.open.as_ref().is_some_and(|o| o.pinned) || p.pending.as_ref() == Some(&kind) {
            return;
        }
        p.pending = Some(kind.clone());
        p.timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(HOVER_OPEN).await;
            this.update(cx, |this, cx| {
                this.popover.timer = None;
                this.popover.pending = None;
                this.popover_scroll = gpui::ScrollHandle::new();
                this.popover.open = Some(Open { kind, at, pinned: false, over_anchor: true, over_popup: false });
                cx.notify();
            })
            .ok();
        }));
    }

    fn schedule_popover_close(&mut self, cx: &mut Context<Self>) {
        if self.popover.open.as_ref().is_none_or(|o| o.pinned) {
            return;
        }
        self.popover.timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(HOVER_CLOSE).await;
            this.update(cx, |this, cx| {
                let p = &mut this.popover;
                p.timer = None;
                if p.open.as_ref().is_some_and(|o| !o.pinned && !o.over_anchor && !o.over_popup) {
                    p.open = None;
                    cx.notify();
                }
            })
            .ok();
        }));
    }

    pub fn render_popover(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let o = self.popover.open.as_ref()?;
        let (kind, at) = (o.kind.clone(), o.at);
        let theme = cx.theme();
        let body: Vec<AnyElement> = match &kind {
            PopoverKind::References(id) => {
                let ids: Vec<NodeId> = self.session.read(cx).ws.tree.links_to(*id).collect();
                if ids.is_empty() {
                    return None;
                }
                let mut out = vec![div()
                    .pb_2()
                    .px_2()
                    .text_color(theme.colors.muted)
                    .child(t!("outline.link_count", count = ids.len()))
                    .into_any_element()];
                for src in ids {
                    let (text, note, is_mirror, completed, folded_kids) = {
                        let s = self.session.read(cx);
                        let (text, note) = s.plain_text_and_note(src);
                        let node = s.ws.tree.node(src);
                        let source_id = s.ws.tree.source(src);
                        let source_node = s.ws.tree.node(source_id);
                        let folded_kids = node.collapsed && s.ws.tree.has_children(source_id);
                        (text, note, node.mirror != ROOT, source_node.completed, folded_kids)
                    };
                    let path = self.render_path(src, 368., false, window, cx);
                    let dot = div()
                        .id(("popover-ref-dot", src.as_usize()))
                        .flex_none()
                        .size(px(20.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .child(crate::pages::bullet_dot(theme, folded_kids, is_mirror, completed))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.zoom_to(src, window, cx);
                        }));
                    out.push(
                        HoverRow::new(("popover-ref", src.as_usize()))
                            .py_2()
                            .px_2()
                            .child(
                                div().flex().items_start().gap_2().w_full().child(dot).child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .flex_col()
                                        .child(text)
                                        .when(!note.is_empty(), |d| d.child(div().text_color(theme.colors.muted).child(note)))
                                        .child(path),
                                ),
                            )
                            .on_left_mouse_down(|_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |this, _, window, cx| this.locate_node(src, window, cx)))
                            .into_any_element(),
                    );
                }
                out
            }
            PopoverKind::Import(id) => {
                let label = self.session.read(cx).unread_label(*id)?;
                vec![div().px_2().py_1().text_color(theme.colors.text).child(label).into_any_element()]
            }
            PopoverKind::Path(ids) => {
                let items: Vec<(NodeId, String)> = {
                    let s = self.session.read(cx);
                    ids.iter().filter(|id| **id == ROOT || s.ws.tree.contains(**id)).map(|&id| (id, s.crumb_label(id))).collect()
                };
                items
                    .into_iter()
                    .map(|(id, label)| {
                        HoverRow::new(("popover-crumb", id.as_usize()))
                            .px_2()
                            .py_1()
                            .hover_text_color(theme.colors.link)
                            .child(label)
                            .on_left_mouse_down(|_, _, cx| cx.stop_propagation())
                            .on_click(cx.listener(move |this, _, window, cx| this.zoom_to(id, window, cx)))
                            .into_any_element()
                    })
                    .collect()
            }
            PopoverKind::Link(id) => {
                let id = *id;
                let preview = {
                    let s = self.session.read(cx);
                    s.ws.tree.contains(id).then(|| {
                        let (text, note) = s.plain_text_and_note(id);
                        let src = s.ws.tree.source(id);
                        let kids: Vec<String> =
                            s.ws.tree.children(src).iter().take(LINK_PREVIEW_CHILDREN).map(|&k| s.crumb_label(k)).collect();
                        let more = s.ws.tree.children(src).len() > LINK_PREVIEW_CHILDREN;
                        (text, note, kids, more)
                    })
                };
                let Some((text, note, kids, more)) = preview else {
                    return Some(self.finish_popover(
                        vec![div().p_2().text_color(theme.colors.muted).child(t!("toast.bullet_deleted")).into_any_element()],
                        at,
                        window,
                        cx,
                    ));
                };
                let mut row = HoverRow::new(("popover-link", id.as_usize()))
                    .py_2()
                    .px_2()
                    .child(self.render_path(id, 392., false, window, cx))
                    .child(div().text_color(theme.colors.text).child(text))
                    .when(!note.is_empty(), |d| d.child(div().text_color(theme.colors.muted).child(note)));
                for k in kids {
                    row = row.child(div().pl_2().text_color(theme.colors.muted).child(format!("• {k}")));
                }
                if more {
                    row = row.child(div().pl_2().text_color(theme.colors.muted).child("…"));
                }
                vec![row
                    .on_left_mouse_down(|_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, window, cx| this.open_internal_link(id, window, cx)))
                    .into_any_element()]
            }
        };
        Some(self.finish_popover(body, at, window, cx))
    }

    fn finish_popover(&self, body: Vec<AnyElement>, at: Point<Pixels>, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let width = px(440.).min(window.viewport_size().width - px(32.));
        let card = Popover::new("popover")
            .w(width)
            .p_1()
            .line_height(px(20.))
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if let Some(o) = this.popover.open.as_mut() {
                    o.over_popup = *hovered;
                    if *hovered {
                        this.popover.timer = None;
                    } else {
                        this.schedule_popover_close(cx);
                    }
                }
            }))
            .on_mouse_down_out(cx.listener(|this, ev: &MouseDownEvent, _, cx| {
                if let Some(o) = this.popover.open.take() {
                    this.popover.timer = None;
                    this.popover.closed_by = Some((o.kind, ev.position));
                    cx.notify();
                }
            }))
            .child(ScrollArea::new(
                "popover-bar",
                &self.popover_scroll,
                div().id("popover-scroll").max_h(px(340.)).overflow_y_scroll().track_scroll(&self.popover_scroll).p_1().children(body),
            ));
        deferred(anchored().position(at + point(px(-10.), px(14.))).snap_to_window_with_margin(px(8.)).child(card))
            .with_priority(2)
            .into_any_element()
    }
}
