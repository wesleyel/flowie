//! Inline capsule hit-testing, context menu, and anchored alias editor (`[label](flowie:ID)`,
//! external links, `#tags`, `@mentions`, `YYYY-MM-DD` dates, and inline `` `code` ``).

use std::ops::Range;

use flowie_core::{markup, BlockKind, NodeId};
use gpui::{
    anchored, deferred, div, point, prelude::*, px, AnyElement, App, ClipboardItem, Context, Entity, FocusHandle, KeyDownEvent,
    MouseButton, MouseDownEvent, Pixels, Point, ScrollHandle, Subscription, Window,
};

use flowie_commands::{icons, keymap, ActionId};
use flowie_ui::components::menu::{max_menu_height, place, MenuCard, MenuItem, MenuSeparator};
use flowie_ui::components::{Button, Popover, TextField, TextFieldEvent, VisualIcon};
use flowie_ui::i18n::t;
use crate::PageEvent;
use flowie_ui::platform;
use flowie_services::session::DocumentSession;
use flowie_ui::ui::styled::{h_flex, v_flex};
use flowie_ui::ui::theme::{ActiveTheme, ControlSize};

use super::editor_view::is_standalone_iso_date;
use super::{NodePage, Target};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CapsuleKind {
    InternalLink { target: NodeId, label: String },
    ExternalLink { url: String, label: String, bare: bool },
    Tag(String),
    Date(String),
    Code(String),
}

impl CapsuleKind {
    pub fn is_navigable(&self) -> bool {
        !matches!(self, Self::Code(_))
    }

    pub fn plain_text(&self) -> &str {
        match self {
            Self::InternalLink { label, .. } | Self::ExternalLink { label, .. } => label,
            Self::Tag(s) | Self::Date(s) | Self::Code(s) => s,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapsuleSpan {
    pub target: Target,
    pub raw_range: Range<usize>,
    pub kind: CapsuleKind,
}

impl CapsuleSpan {
    pub fn is_navigable(&self) -> bool {
        self.kind.is_navigable()
    }

    pub fn plain_text(&self) -> &str {
        self.kind.plain_text()
    }

    pub fn is_link(&self) -> bool {
        matches!(self.kind, CapsuleKind::InternalLink { .. } | CapsuleKind::ExternalLink { .. })
    }
}

pub struct CapsuleMenu {
    pub capsule: CapsuleSpan,
    pub at: Point<Pixels>,
    pub focus: FocusHandle,
    scroll: ScrollHandle,
}

pub struct AliasEditor {
    pub capsule: CapsuleSpan,
    pub at: Point<Pixels>,
    pub field: Entity<TextField>,
    _sub: Subscription,
}

/// Locate the inline capsule containing `raw_ix` (byte offset strictly inside `[start, end)`).
pub fn capsule_at_raw(raw: &str, target: Target, raw_ix: usize, code_block: bool, journal_title: bool) -> Option<CapsuleSpan> {
    if code_block || raw_ix >= raw.len() {
        return None;
    }
    let parsed = markup::parse_markup(raw);
    for sp in &parsed.spans {
        if !sp.range.contains(&raw_ix) {
            continue;
        }
        match &sp.kind {
            markup::SpanKind::Link { label, internal } => {
                let url = parsed.runs.iter().find_map(|r| match &r.kind {
                    markup::Kind::Link { url } if r.range == *label => Some(url.clone()),
                    _ => None,
                })?;
                let kind = if *internal {
                    let id = url.strip_prefix("flowie:").and_then(|s| s.parse::<NodeId>().ok())?;
                    CapsuleKind::InternalLink { target: id, label: raw[label.clone()].to_string() }
                } else {
                    CapsuleKind::ExternalLink { url, label: raw[label.clone()].to_string(), bare: false }
                };
                return Some(CapsuleSpan { target, raw_range: sp.range.clone(), kind });
            }
            markup::SpanKind::Code => {
                let inner = sp.open.end..sp.close.as_ref().map_or(sp.range.end, |c| c.start);
                return Some(CapsuleSpan { target, raw_range: sp.range.clone(), kind: CapsuleKind::Code(raw[inner].to_string()) });
            }
            _ => {}
        }
    }
    for run in &parsed.runs {
        if !run.range.contains(&raw_ix) {
            continue;
        }
        match &run.kind {
            markup::Kind::Link { url } => {
                return Some(CapsuleSpan {
                    target,
                    raw_range: run.range.clone(),
                    kind: CapsuleKind::ExternalLink { url: url.clone(), label: raw[run.range.clone()].to_string(), bare: true },
                });
            }
            markup::Kind::Tag | markup::Kind::Mention => {
                return Some(CapsuleSpan {
                    target,
                    raw_range: run.range.clone(),
                    kind: CapsuleKind::Tag(raw[run.range.clone()].to_string()),
                });
            }
            markup::Kind::Date if !journal_title => {
                return Some(CapsuleSpan {
                    target,
                    raw_range: run.range.clone(),
                    kind: CapsuleKind::Date(raw[run.range.clone()].to_string()),
                });
            }
            _ => {}
        }
    }
    None
}

fn target_raw_state(s: &DocumentSession, zoom: NodeId, target: Target) -> Option<(NodeId, String, bool, bool)> {
    let id = target.node();
    if !s.ws.tree.contains(id) {
        return None;
    }
    let src = s.ws.tree.source(id);
    let node = s.ws.tree.node(src);
    let kind = node.kind;
    let note = matches!(target, Target::Note(_));
    let raw = if note { node.note.clone() } else { node.text.clone() };
    let code_block = !note && kind == BlockKind::Code;
    let journal_title = !note && id == zoom && is_standalone_iso_date(&raw);
    Some((src, raw, code_block, journal_title))
}

fn sanitize_alias_label(raw: &str) -> String {
    raw.replace(['[', ']'], "").replace(['\n', '\r'], " ").trim().to_string()
}

fn format_alias_replacement(kind: &CapsuleKind, new_label: &str, fallback_title: Option<&str>) -> Option<String> {
    let clean = sanitize_alias_label(new_label);
    match kind {
        CapsuleKind::InternalLink { target, .. } => {
            let label = if clean.is_empty() {
                fallback_title.map(markup::default_link_label).filter(|s| !s.is_empty()).unwrap_or_else(|| target.to_string())
            } else {
                clean
            };
            Some(format!("[{label}](flowie:{target})"))
        }
        CapsuleKind::ExternalLink { url, .. } => {
            let label = if clean.is_empty() { sanitize_alias_label(url) } else { clean };
            Some(format!("[{label}]({url})"))
        }
        _ => None,
    }
}

impl NodePage {
    pub fn capsule_for_raw(&self, target: Target, raw_ix: usize, cx: &App) -> Option<CapsuleSpan> {
        let s = self.session.read(cx);
        let (_, raw, code_block, journal_title) = target_raw_state(s, self.zoom, target)?;
        capsule_at_raw(&raw, target, raw_ix, code_block, journal_title)
    }

    pub fn capsule_at_edit_point(&self, p: Point<Pixels>, cx: &App) -> Option<CapsuleSpan> {
        let e = self.edit.as_ref()?;
        let disp = e.layout.as_ref()?.display_index_at_point(p)?;
        let raw_ix = self.edit_map(cx).raw_inside_at_display(disp)?;
        self.capsule_for_raw(e.target, raw_ix, cx)
    }

    pub fn selected_capsule(&self, cx: &App) -> Option<CapsuleSpan> {
        let e = self.edit.as_ref()?;
        if e.sel.is_empty() {
            return None;
        }
        let s = self.session.read(cx);
        let (_, raw, code_block, journal_title) = target_raw_state(s, self.zoom, e.target)?;
        let cap = capsule_at_raw(&raw, e.target, e.sel.start, code_block, journal_title)?;
        (cap.raw_range == e.sel).then_some(cap)
    }

    pub(super) fn reconcile_capsule_overlays(&mut self, cx: &App) {
        let live = |id| self.session.read(cx).ws.tree.contains(id);
        if self.capsule_menu.as_ref().is_some_and(|m| !live(m.capsule.target.node())) {
            self.capsule_menu = None;
        }
        if self.alias_editor.as_ref().is_some_and(|ed| !live(ed.capsule.target.node())) {
            self.alias_editor = None;
        }
    }

    pub(super) fn close_capsule_overlays(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let closed_alias = self.alias_editor.take().is_some();
        let closed_menu = self.capsule_menu.take().is_some();
        if closed_alias || closed_menu {
            window.focus(&self.focus, cx);
            cx.notify();
            true
        } else {
            false
        }
    }

    pub(super) fn can_activate_capsule(&self, cap: &CapsuleSpan) -> bool {
        match &cap.kind {
            CapsuleKind::ExternalLink { .. } => true,
            CapsuleKind::InternalLink { .. } | CapsuleKind::Tag(_) | CapsuleKind::Date(_) => !self.compact_capture,
            CapsuleKind::Code(_) => false,
        }
    }

    pub fn activate_capsule(&mut self, cap: &CapsuleSpan, window: &mut Window, cx: &mut Context<Self>) {
        self.capsule_menu = None;
        self.alias_editor = None;
        self.popover.close();
        match &cap.kind {
            CapsuleKind::InternalLink { target, .. } if !self.compact_capture => self.open_internal_link(*target, window, cx),
            CapsuleKind::ExternalLink { url, .. } => platform::host(cx).open_url(url, cx),
            CapsuleKind::Tag(tag) if !self.compact_capture => self.search_for(tag, window, cx),
            CapsuleKind::Date(date) if !self.compact_capture => self.search_for(&format!("date:{date}"), window, cx),
            _ => {}
        }
    }

    pub fn try_open_capsule_menu_at_raw(
        &mut self,
        id: NodeId,
        target: Target,
        raw_ix: usize,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let _ = id;
        let Some(cap) = self.capsule_for_raw(target, raw_ix, cx) else { return false };
        self.open_capsule_menu(cap, at, window, cx);
        true
    }

    pub fn open_capsule_menu(&mut self, capsule: CapsuleSpan, at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.popover.close();
        self.close_inline();
        self.alias_editor = None;
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.capsule_menu = Some(CapsuleMenu { capsule, at, focus, scroll: ScrollHandle::new() });
        cx.notify();
    }

    pub fn copy_capsule(&mut self, cap: &CapsuleSpan, cx: &mut Context<Self>) {
        let s = self.session.read(cx);
        let Some((_, raw, _, _)) = target_raw_state(s, self.zoom, cap.target) else { return };
        let Some(slice) = raw.get(cap.raw_range.clone()) else { return };
        platform::host(cx).write_clipboard(ClipboardItem::new_string(slice.to_string()), cx);
        cx.emit(PageEvent::Toast(t!("capsule.copied").into()));
    }

    pub fn copy_capsule_plain(&mut self, cap: &CapsuleSpan, cx: &mut Context<Self>) {
        platform::host(cx).write_clipboard(ClipboardItem::new_string(cap.plain_text().to_string()), cx);
        cx.emit(PageEvent::Toast(t!("capsule.copied").into()));
    }

    fn rewrite_capsule_range(
        &mut self,
        cap: &CapsuleSpan,
        replacement: &str,
        select_replacement: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.reading_mode {
            return;
        }
        let target = cap.target;
        let start = cap.raw_range.start;
        self.begin_edit(target, start, false, cx);
        window.focus(&self.focus, cx);
        self.replace_edit_text(cap.raw_range.clone(), replacement, false, cx);
        if select_replacement && !replacement.is_empty() {
            let end = (start + replacement.len()).min(self.edit_text(cx).len());
            if let Some(e) = self.edit.as_mut() {
                e.sel = start..end;
                e.reversed = false;
            }
            cx.notify();
        }
    }

    pub fn unlink_capsule(&mut self, cap: &CapsuleSpan, window: &mut Window, cx: &mut Context<Self>) {
        if self.reading_mode {
            return;
        }
        let replacement = match &cap.kind {
            CapsuleKind::InternalLink { label, .. } => label.clone(),
            CapsuleKind::ExternalLink { label, bare: false, .. } => label.clone(),
            _ => return,
        };
        self.capsule_menu = None;
        self.alias_editor = None;
        self.rewrite_capsule_range(cap, &replacement, false, window, cx);
    }

    pub fn delete_capsule(&mut self, cap: &CapsuleSpan, window: &mut Window, cx: &mut Context<Self>) {
        if self.reading_mode {
            return;
        }
        self.capsule_menu = None;
        self.alias_editor = None;
        self.rewrite_capsule_range(cap, "", false, window, cx);
    }

    pub fn open_alias_editor(&mut self, cap: CapsuleSpan, fallback_at: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        if self.reading_mode || !cap.is_link() {
            return;
        }
        self.capsule_menu = None;
        self.popover.close();
        self.close_inline();
        self.begin_edit(cap.target, cap.raw_range.start, false, cx);
        if let Some(e) = self.edit.as_mut() {
            e.sel = cap.raw_range.clone();
            e.reversed = false;
        }
        let anchor = self
            .edit
            .as_ref()
            .filter(|e| e.target == cap.target)
            .and_then(|e| {
                let layout = e.layout.as_ref()?;
                let map = self.edit_map(cx);
                let (pos, lh) = layout.position_for_raw(cap.raw_range.start, &map)?;
                Some(point(pos.x - px(6.), pos.y + lh + px(4.)))
            })
            .unwrap_or(fallback_at);

        let initial_label = cap.plain_text().to_string();
        let entity = cx.weak_entity();
        let field = cx.new(|cx| {
            let entity_submit = entity.clone();
            let entity_escape = entity.clone();
            let entity_key = entity.clone();
            TextField::new(cx)
                .with_id("capsule-alias-field")
                .with_text(initial_label)
                .with_placeholder_fn(|| t!("capsule.alias_placeholder").into())
                .with_width(280.)
                .on_submit(move |text, window, cx| {
                    let entered = text.to_string();
                    let _ = entity_submit.update(cx, |this, cx| {
                        this.commit_alias_editor(Some(entered), false, window, cx);
                    });
                })
                .on_escape(move |window, cx| {
                    let _ = entity_escape.update(cx, |this, cx| {
                        this.close_capsule_overlays(window, cx);
                    });
                })
                .on_key_intercept(move |ev, window, cx| {
                    if ev.keystroke.modifiers.secondary(cx) && ev.keystroke.key == "enter" {
                        let weak = entity_key.clone();
                        window.defer(cx, move |window, cx| {
                            let _ = weak.update(cx, |this, cx| {
                                this.commit_alias_editor(None, true, window, cx);
                            });
                        });
                        return true;
                    }
                    false
                })
        });
        field.update(cx, |f, cx| {
            f.select_all_text(cx);
            f.focus(window, cx);
        });
        let sub = cx.subscribe(&field, |this, _, ev: &TextFieldEvent, cx| {
            if matches!(ev, TextFieldEvent::Escape) {
                this.alias_editor = None;
                cx.notify();
            }
        });
        self.alias_editor = Some(AliasEditor { capsule: cap, at: anchor, field, _sub: sub });
        cx.notify();
    }

    pub fn commit_alias_editor(&mut self, entered_override: Option<String>, open_after: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ed) = self.alias_editor.take() else { return };
        let entered = entered_override.unwrap_or_else(|| ed.field.read(cx).text().to_string());
        let fallback_title = match &ed.capsule.kind {
            CapsuleKind::InternalLink { target, .. } => {
                let s = self.lookup_session().read(cx);
                s.ws.tree.contains(*target).then(|| s.node_label(*target))
            }
            _ => None,
        };
        if let Some(replacement) = format_alias_replacement(&ed.capsule.kind, &entered, fallback_title.as_deref()) {
            self.rewrite_capsule_range(&ed.capsule, &replacement, !open_after, window, cx);
        } else {
            window.focus(&self.focus, cx);
        }
        if open_after && self.can_activate_capsule(&ed.capsule) {
            self.activate_capsule(&ed.capsule, window, cx);
        }
        cx.notify();
    }

    pub fn render_capsule_menu(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let menu = self.capsule_menu.as_ref()?;
        let cap = menu.capsule.clone();
        let theme = cx.theme();
        let cfg = self.config.read(cx).config();
        let copy_key = keymap::primary_key_for_action(ActionId::Copy, cfg);
        let copy_plain_key = keymap::primary_key_for_action(ActionId::CopyPlain, cfg);

        let mut c = MenuCard::new("capsule-menu")
            .track_focus(&menu.focus)
            .scrollable("capsule-menu-bar", &menu.scroll, max_menu_height(window))
            .on_mouse_down_out(cx.listener(|this, _: &MouseDownEvent, window, cx| {
                this.close_capsule_overlays(window, cx);
            }))
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                if ev.keystroke.key == "escape" && !ev.keystroke.modifiers.modified() {
                    cx.stop_propagation();
                    this.close_capsule_overlays(window, cx);
                }
            }));

        let mut idx = 0usize;
        if self.can_activate_capsule(&cap) {
            let (icon_val, label): (VisualIcon, gpui::SharedString) = match &cap.kind {
                CapsuleKind::InternalLink { .. } => (icons::INTERNAL_LINK, t!("capsule.open").into()),
                CapsuleKind::ExternalLink { .. } => (icons::EXTERNAL_LINK, t!("capsule.open").into()),
                CapsuleKind::Tag(_) | CapsuleKind::Date(_) => (ActionId::Find.icon(), t!("capsule.search").into()),
                CapsuleKind::Code(_) => unreachable!(),
            };
            let cap_open = cap.clone();
            c = c.child(MenuItem::new(("capsule-item", idx), icon_val, label).on_click(cx.listener(move |this, _, window, cx| {
                this.activate_capsule(&cap_open, window, cx);
            })));
            idx += 1;
        }

        if !self.reading_mode && cap.is_link() {
            let cap_edit = cap.clone();
            let menu_at = menu.at;
            c = c.child(
                MenuItem::new(("capsule-item", idx), ActionId::Link.icon(), t!("capsule.edit_alias"))
                    .shortcut(Some("⏎".to_string()))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_alias_editor(cap_edit.clone(), menu_at, window, cx);
                    })),
            );
            idx += 1;
        }

        if idx > 0 {
            c = c.child(MenuSeparator::new());
        }

        let cap_copy = cap.clone();
        c = c.child(MenuItem::new(("capsule-item", idx), ActionId::Copy.icon(), t!("capsule.copy")).shortcut(copy_key).on_click(
            cx.listener(move |this, _, window, cx| {
                this.copy_capsule(&cap_copy, cx);
                this.close_capsule_overlays(window, cx);
            }),
        ));
        idx += 1;

        let cap_plain = cap.clone();
        c = c.child(
            MenuItem::new(("capsule-item", idx), ActionId::CopyPlain.icon(), t!("capsule.copy_plain")).shortcut(copy_plain_key).on_click(
                cx.listener(move |this, _, window, cx| {
                    this.copy_capsule_plain(&cap_plain, cx);
                    this.close_capsule_overlays(window, cx);
                }),
            ),
        );
        idx += 1;

        if !self.reading_mode {
            c = c.child(MenuSeparator::new());
            if matches!(cap.kind, CapsuleKind::InternalLink { .. } | CapsuleKind::ExternalLink { bare: false, .. }) {
                let cap_unlink = cap.clone();
                c = c.child(MenuItem::new(("capsule-item", idx), VisualIcon::Svg("eraser"), t!("capsule.unlink")).on_click(cx.listener(
                    move |this, _, window, cx| {
                        this.unlink_capsule(&cap_unlink, window, cx);
                    },
                )));
                idx += 1;
            }
            let cap_del = cap.clone();
            c = c.child(MenuItem::new(("capsule-item", idx), ActionId::DeleteBullet.icon(), t!("capsule.delete")).danger(true).on_click(
                cx.listener(move |this, _, window, cx| {
                    this.delete_capsule(&cap_del, window, cx);
                }),
            ));
        }

        let _ = theme;
        Some(div().key_context("Menu").occlude().child(place(menu.at, c)).into_any_element())
    }

    pub fn render_alias_editor(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ed = self.alias_editor.as_ref()?;
        let cap = ed.capsule.clone();
        let field = ed.field.clone();
        let is_internal = matches!(cap.kind, CapsuleKind::InternalLink { .. });
        let is_bracketed = matches!(cap.kind, CapsuleKind::InternalLink { .. } | CapsuleKind::ExternalLink { bare: false, .. });

        let mut actions = h_flex().gap_1().items_center().justify_between();
        if let CapsuleKind::InternalLink { target, .. } = &cap.kind {
            let target = *target;
            let field_reset = field.clone();
            actions = actions.child(
                Button::plain("alias-reset", t!("capsule.reset_title")).control_size(ControlSize::Small).icon("rotate-ccw").on_click(
                    cx.listener(move |this, _, window, cx| {
                        let s = this.lookup_session().read(cx);
                        if !s.ws.tree.contains(target) {
                            return;
                        }
                        let full = s.node_label(target).replace(['[', ']'], "");
                        let stem = markup::default_link_label(&full);
                        let cur = field_reset.read(cx).text().trim().to_string();
                        let next = if !stem.is_empty() && cur != stem { stem } else { full };
                        field_reset.update(cx, |f, cx| {
                            f.set_text(next, true, cx);
                            f.focus(window, cx);
                        });
                    }),
                ),
            );
        } else {
            actions = actions.child(div());
        }

        let mut right = h_flex().gap_1().items_center();
        if is_bracketed {
            let cap_unlink = cap.clone();
            right =
                right.child(Button::plain("alias-unlink", t!("capsule.unlink")).control_size(ControlSize::Small).icon("eraser").on_click(
                    cx.listener(move |this, _, window, cx| {
                        this.unlink_capsule(&cap_unlink, window, cx);
                    }),
                ));
        }
        if self.can_activate_capsule(&cap) {
            let open_btn = Button::link("alias-open", t!("capsule.open"))
                .control_size(ControlSize::Small)
                .icon("corner-down-right")
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.commit_alias_editor(None, true, window, cx);
                }));
            right = right.child(open_btn);
        }
        actions = actions.child(right);

        let _ = is_internal;
        let card = Popover::new("capsule-alias-editor")
            .p_2()
            .on_mouse_down_out(cx.listener(|this, _: &MouseDownEvent, window, cx| {
                this.close_capsule_overlays(window, cx);
            }))
            .child(v_flex().gap_1().on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation()).child(field).child(actions));

        Some(deferred(anchored().position(ed.at).snap_to_window_with_margin(px(8.)).child(card)).with_priority(3).into_any_element())
    }
}
