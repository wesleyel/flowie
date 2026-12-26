//! Floating popover inside `NodePage`: references, truncated path levels,
//! internal link hover previews, and imported-root source hints.
//!
//! `NodePage` owns open/hover/pin state, timers, and `NodeId` / `DocumentSession`
//! projections; all GPUI popover chrome lives in
//! [`flowie_ui::components::outline::popover`].

use std::sync::Arc;
use std::time::Duration;

use flowie_core::tree::{NodeId, ROOT};
use gpui::{prelude::*, AnyElement, Context, Entity, MouseButton, MouseDownEvent, Pixels, Point, SharedString, Stateful, Task, Window};
use mathglyph::RepairDiagnostic;

use crate::services::session::DocumentSession;
use flowie_ui::components::outline::popover::{
    annotation_import_badge, annotation_link_deleted, annotation_link_preview, annotation_math_error_body, annotation_path,
    annotation_path_list, annotation_popover_shell_with_motion, annotation_references_header, math_warning_badge, AnnotationFrame,
    AnnotationLinkPreview, AnnotationPathItem, AnnotationPathProps, AnnotationPopoverIntent, MathErrorView,
};
use flowie_ui::ui::anim::{EnterAnim, MotionFrame};
use flowie_ui::ui::theme::ActiveTheme;

use super::backlinks::{BacklinkListOpts, POPOVER_SNIPPET_CHARS};
use super::NodePage;

const HOVER_OPEN: Duration = Duration::from_millis(280);
const MATH_HOVER_OPEN: Duration = Duration::from_millis(140);
const HOVER_CLOSE: Duration = Duration::from_millis(220);
const LINK_PREVIEW_CHILDREN: usize = 5;

#[derive(Clone, Debug, PartialEq)]
pub enum PopoverKind {
    References(NodeId),
    Path(Vec<NodeId>),
    Link(NodeId),
    Import(NodeId),
    MathError {
        anchor_node: Option<NodeId>,
        source: SharedString,
        display: bool,
        diagnostics: Arc<[RepairDiagnostic]>,
        hard_error: Option<SharedString>,
    },
}

struct Open {
    kind: PopoverKind,
    at: Point<Pixels>,
    pinned: bool,
    over_anchor: bool,
    over_popup: bool,
    entrance: EnterAnim,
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

    pub fn shot_open(&mut self, kind: PopoverKind, at: Point<Pixels>) {
        self.timer = None;
        self.pending = None;
        self.open = Some(Open { kind, at, pinned: true, over_anchor: true, over_popup: false, entrance: EnterAnim::settled() });
    }

    pub fn settle_motion(&mut self) {
        if let Some(o) = self.open.as_mut() {
            o.entrance.finish();
        }
    }

    pub fn is_animating(&self) -> bool {
        self.open.as_ref().is_some_and(|o| o.entrance.is_running())
    }

    /// Close the open popover (and forget a pending one) when it names a bullet `live` rejects.
    pub fn close_if_gone(&mut self, live: &dyn Fn(NodeId) -> bool) -> bool {
        self.close_if_gone_split(live, live)
    }

    /// Like [`Self::close_if_gone`], using `live_link` for `PopoverKind::Link` so compact pages
    /// can keep internal-link previews referencing a separate read-only session.
    pub fn close_if_gone_split(&mut self, live_local: &dyn Fn(NodeId) -> bool, live_link: &dyn Fn(NodeId) -> bool) -> bool {
        let names_gone = |kind: &PopoverKind| match kind {
            PopoverKind::Link(id) => !live_link(*id),
            PopoverKind::References(id) | PopoverKind::Import(id) => !live_local(*id),
            PopoverKind::Path(ids) => ids.iter().any(|id| !live_local(*id)),
            PopoverKind::MathError { anchor_node: Some(id), .. } => !live_local(*id),
            PopoverKind::MathError { anchor_node: None, .. } => false,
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
                        entrance: EnterAnim::start(cx),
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
                // Keep an inner math-warning icon from being overridden by a wrapping backlink anchor.
                if !matches!(kind, PopoverKind::MathError { .. })
                    && (matches!(p.pending, Some(PopoverKind::MathError { .. }))
                        || p.open.as_ref().is_some_and(|o| o.over_anchor && matches!(o.kind, PopoverKind::MathError { .. })))
                {
                    return;
                }
                if let Some(o) = p.open.as_mut().filter(|o| o.kind == kind) {
                    o.over_anchor = true;
                    p.timer = None;
                    return;
                }
                if p.open.as_ref().is_some_and(|o| o.pinned) {
                    return;
                }
                let delay = if matches!(kind, PopoverKind::MathError { .. }) { MATH_HOVER_OPEN } else { HOVER_OPEN };
                let (kind, at) = (kind.clone(), window.mouse_position());
                p.pending = Some(kind.clone());
                p.timer = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(delay).await;
                    this.update(cx, |this, cx| {
                        this.popover.timer = None;
                        this.popover.pending = None;
                        this.popover_scroll = gpui::ScrollHandle::new();
                        this.popover.open =
                            Some(Open { kind, at, pinned: false, over_anchor: true, over_popup: false, entrance: EnterAnim::start(cx) });
                        cx.notify();
                    })
                    .ok();
                }));
            } else if let Some(o) = p.open.as_mut().filter(|o| o.kind == kind) {
                o.over_anchor = false;
                this.schedule_popover_close(cx);
            } else if p.pending.as_ref() == Some(&kind) {
                p.pending = None;
                p.timer = None;
            }
        }))
    }

    pub fn popover_hover_at(&mut self, kind: Option<PopoverKind>, at: Point<Pixels>, cx: &mut Context<Self>) {
        let p = &mut self.popover;
        let Some(kind) = kind else {
            if p.pending.as_ref().is_some_and(|k| matches!(k, PopoverKind::Link(_))) {
                p.pending = None;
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
                this.popover.open =
                    Some(Open { kind, at, pinned: false, over_anchor: true, over_popup: false, entrance: EnterAnim::start(cx) });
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

    /// A path inside a popover cannot open a second popover. Wrap whole
    /// levels instead of rendering an ellipsis with no way to reach it.
    pub(super) fn annotation_path(
        &self,
        session: &Entity<DocumentSession>,
        id: NodeId,
        include_self: bool,
        width: f32,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let local = session.entity_id() == self.session.entity_id();
        let (ids, labels): (Vec<NodeId>, Vec<SharedString>) = {
            let s = session.read(cx);
            let mut levels = vec![ROOT];
            if id != ROOT {
                levels.extend(s.ws.tree.ancestors(id));
                if include_self {
                    levels.push(id);
                }
            }
            levels
                .into_iter()
                .map(|level| {
                    let label = if level == ROOT && local {
                        self.root_title.as_deref().map(str::to_owned).unwrap_or_else(|| s.crumb_label(level))
                    } else {
                        s.crumb_label(level)
                    };
                    (level, SharedString::from(label))
                })
                .unzip()
        };
        let page = cx.entity();
        annotation_path(
            AnnotationPathProps {
                id: ("annotation-path", id.as_usize()).into(),
                labels,
                width,
                interactive: local && !self.compact_capture,
            },
            cx,
            move |ix, window, app| {
                if let Some(&level) = ids.get(ix) {
                    page.update(app, |this, cx| this.zoom_to_crumb(level, window, cx));
                }
            },
        )
    }

    pub fn render_popover(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (kind, at, motion) = {
            let o = self.popover.open.as_mut()?;
            let motion = o.entrance.sample(window, cx);
            (o.kind.clone(), o.at, motion)
        };
        let theme = cx.theme();
        let frame = AnnotationFrame::measure(window.viewport_size(), at, theme.ui_scale);
        let body: Vec<AnyElement> = match &kind {
            PopoverKind::References(id) => {
                let target_src = *id;
                let ids: Vec<NodeId> = self.session.read(cx).ws.tree.links_to(target_src).collect();
                if ids.is_empty() {
                    return None;
                }
                let mut out = vec![annotation_references_header(ids.len())];
                out.extend(self.render_backlink_groups(
                    &ids,
                    BacklinkListOpts {
                        target: Some(target_src),
                        mirror: false,
                        max_chars: POPOVER_SNIPPET_CHARS,
                        path_width: frame.path_width(),
                        content_width: frame.body,
                        popovers: false,
                        in_popover: true,
                    },
                    window,
                    cx,
                ));
                out
            }
            PopoverKind::Import(id) => {
                let label = self.session.read(cx).unread_label(*id)?;
                vec![annotation_import_badge(label, cx)]
            }
            PopoverKind::Path(ids) => {
                let (node_ids, items): (Vec<NodeId>, Vec<AnnotationPathItem>) = {
                    let s = self.session.read(cx);
                    ids.iter()
                        .filter(|id| **id == ROOT || s.ws.tree.contains(**id))
                        .map(|&id| {
                            let label = if id == ROOT {
                                self.root_title.as_deref().map(str::to_owned).unwrap_or_else(|| s.crumb_label(id))
                            } else {
                                s.crumb_label(id)
                            };
                            (id, AnnotationPathItem { id: ("popover-crumb", id.as_usize()).into(), label: label.into() })
                        })
                        .unzip()
                };
                let page = cx.entity();
                annotation_path_list(items, cx, move |ix, window, app| {
                    if let Some(&id) = node_ids.get(ix) {
                        page.update(app, |this, cx| this.zoom_to_crumb(id, window, cx));
                    }
                })
            }
            PopoverKind::Link(id) => {
                let id = *id;
                let preview = {
                    let s = self.lookup_session().read(cx);
                    s.ws.tree.contains(id).then(|| {
                        let (text, note) = s.plain_text_and_note(id);
                        let src = s.ws.tree.source(id);
                        let children = s.ws.tree.children(src);
                        let kids: Vec<SharedString> =
                            children.iter().take(LINK_PREVIEW_CHILDREN).map(|&k| s.crumb_label(k).into()).collect();
                        (text, note, kids, children.len().saturating_sub(LINK_PREVIEW_CHILDREN), src != id)
                    })
                };
                let Some((text, note, children, more_children, mirror)) = preview else {
                    return Some(self.finish_popover(annotation_link_deleted(cx), frame, motion, cx));
                };
                let path = self.annotation_path(self.lookup_session(), id, false, frame.path_width(), cx);
                let page = cx.entity();
                annotation_link_preview(
                    AnnotationLinkPreview {
                        id: ("popover-link", id.as_usize()).into(),
                        path,
                        mirror,
                        text: text.into(),
                        note: note.into(),
                        children,
                        more_children,
                        interactive: !self.compact_capture,
                    },
                    cx,
                    move |window, app| {
                        page.update(app, |this, cx| this.open_internal_link(id, window, cx));
                    },
                )
            }
            PopoverKind::MathError { source, diagnostics, hard_error, .. } => annotation_math_error_body(
                &MathErrorView { source: source.clone(), diagnostics: diagnostics.clone(), hard_error: hard_error.clone() },
                cx,
            ),
        };
        Some(self.finish_popover(body, frame, motion, cx))
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn render_math_warning_badge(
        &self,
        id_key: impl Into<gpui::ElementId>,
        anchor_node: Option<NodeId>,
        source: SharedString,
        display: bool,
        diagnostics: Arc<[RepairDiagnostic]>,
        hard_error: Option<SharedString>,
        interactive_popover: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let btn = math_warning_badge(id_key, diagnostics.is_empty(), hard_error.is_some(), interactive_popover, cx)?;
        if interactive_popover {
            let kind = PopoverKind::MathError { anchor_node, source, display, diagnostics, hard_error };
            Some(self.popover_anchor(btn, kind, true, cx).into_any_element())
        } else {
            Some(btn.into_any_element())
        }
    }

    fn finish_popover(&self, body: Vec<AnyElement>, frame: AnnotationFrame, motion: MotionFrame, cx: &mut Context<Self>) -> AnyElement {
        let page = cx.entity();
        annotation_popover_shell_with_motion(frame, &self.popover_scroll, body, motion, move |intent, _, app| {
            page.update(app, |this, cx| match intent {
                AnnotationPopoverIntent::HoverPopup(hovered) => {
                    if let Some(o) = this.popover.open.as_mut() {
                        o.over_popup = hovered;
                        if hovered {
                            this.popover.timer = None;
                        } else {
                            this.schedule_popover_close(cx);
                        }
                    }
                }
                AnnotationPopoverIntent::DismissOutside(position) => {
                    if let Some(o) = this.popover.open.take() {
                        this.popover.timer = None;
                        this.popover.closed_by = Some((o.kind, position));
                        cx.notify();
                    }
                }
            });
        })
    }
}
