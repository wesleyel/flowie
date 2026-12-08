//! Dedicated modal for viewing, filtering, jumping to, renaming, setting `/` abbreviations on,
//! and removing saved outline templates.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use flowie_core::{markup, template::sanitize_template_abbr, NodeId};
use gpui::{
    div, prelude::*, px, App, Context, Entity, EventEmitter, FocusHandle, FontWeight, MouseButton, Render, ScrollHandle, SharedString,
    Window,
};

use crate::commands::icons;
use crate::components::{
    Button, EscapePolicy, IconButton, Overline, Scrim, ScrollArea, Sheet, TextField, TextFieldEvent, VisualIcon, VisualIconSlot,
};
use crate::i18n::t;
use crate::services::session::{DocumentSession, SessionEvent};
use crate::ui::icons::MD;
use crate::ui::styled::{h_flex, v_flex, StyledExt};
use crate::ui::theme::ActiveTheme;

const ROW_H: f32 = 46.;
const EDIT_ROW_H: f32 = 96.;
const EDIT_ROW_CONFLICT_EXTRA_H: f32 = 22.;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TemplatesEvent {
    Jump(NodeId),
    Closed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemplateRowItem {
    pub id: NodeId,
    pub custom_name: String,
    pub abbr: String,
    pub node_label: String,
    pub path: String,
}

impl TemplateRowItem {
    pub fn display_title(&self) -> &str {
        if self.custom_name.is_empty() {
            &self.node_label
        } else {
            &self.custom_name
        }
    }
}

pub struct TemplatesModal {
    session: Entity<DocumentSession>,
    pub query_field: Entity<TextField>,
    pub name_field: Entity<TextField>,
    pub abbr_field: Entity<TextField>,
    name_fallback_placeholder: Rc<RefCell<Option<String>>>,
    pub selected: usize,
    pub items: Vec<TemplateRowItem>,
    pub total_count: usize,
    pub editing_id: Option<NodeId>,
    pub scroll: ScrollHandle,
    focus: FocusHandle,
    _subscriptions: Vec<gpui::Subscription>,
}

impl EventEmitter<TemplatesEvent> for TemplatesModal {}

fn template_path_label(session: &DocumentSession, id: NodeId) -> String {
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

impl TemplatesModal {
    pub fn new(session: Entity<DocumentSession>, initial_edit: Option<NodeId>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        let entity = cx.weak_entity();
        let query_field = cx.new(|cx| {
            let entity_for_key = entity.clone();
            TextField::new(cx)
                .with_placeholder_fn(|| t!("templates.placeholder").into())
                .with_embedded(true)
                .with_escape_policy(EscapePolicy::ClearThenPropagate)
                .on_key_intercept(move |ev, window, cx| {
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
                                let _ = entity_for_key.update(cx, |this, cx| this.move_selection(-6, cx));
                                return true;
                            }
                            "pagedown" => {
                                let _ = entity_for_key.update(cx, |this, cx| this.move_selection(6, cx));
                                return true;
                            }
                            "f2" => {
                                let _ = entity_for_key.update(cx, |this, cx| {
                                    if let Some(id) = this.items.get(this.selected).map(|it| it.id) {
                                        this.begin_inline_edit(id, Some(window), cx);
                                    }
                                });
                                return true;
                            }
                            _ => {}
                        }
                    }
                    false
                })
        });

        let name_fallback_placeholder: Rc<RefCell<Option<String>>> = Rc::new(RefCell::new(None));
        let fallback_for_name = name_fallback_placeholder.clone();
        let qf_focus = query_field.read(cx).focus_handle().clone();
        let qf_focus_sub_1 = qf_focus.clone();
        let qf_focus_esc_1 = qf_focus.clone();
        let name_field = cx.new(|cx| {
            TextField::new(cx)
                .with_placeholder_fn(move || {
                    fallback_for_name
                        .borrow()
                        .as_deref()
                        .filter(|s| !s.is_empty())
                        .map(|s| SharedString::from(s.to_string()))
                        .unwrap_or_else(|| t!("templates.name_placeholder").into())
                })
                .on_submit(move |_, window, cx| window.focus(&qf_focus_sub_1, cx))
                .on_escape(move |window, cx| window.focus(&qf_focus_esc_1, cx))
        });

        let qf_focus_sub_2 = qf_focus.clone();
        let qf_focus_esc_2 = qf_focus;
        let abbr_field = cx.new(|cx| {
            TextField::new(cx)
                .with_placeholder_fn(|| t!("templates.abbr_placeholder").into())
                .with_width(150.)
                .on_submit(move |_, window, cx| window.focus(&qf_focus_sub_2, cx))
                .on_escape(move |window, cx| window.focus(&qf_focus_esc_2, cx))
        });

        let abbr_clone = abbr_field.clone();
        let name_clone = name_field.clone();
        name_field.update(cx, |f, _| {
            f.set_on_tab(move |_, window, cx| {
                abbr_clone.update(cx, |af, cx| {
                    af.focus(window, cx);
                    af.select_all_text(cx);
                });
            });
        });
        abbr_field.update(cx, |f, _| {
            f.set_on_tab(move |_, window, cx| {
                name_clone.update(cx, |nf, cx| {
                    nf.focus(window, cx);
                    nf.select_all_text(cx);
                });
            });
        });

        let sub_q = cx.subscribe(&query_field, |this, _, event: &TextFieldEvent, cx| match event {
            TextFieldEvent::Changed(_) => {
                this.selected = 0;
                this.refresh(cx);
                cx.notify();
            }
            TextFieldEvent::Submitted(_) => this.confirm_jump(cx),
            TextFieldEvent::Escape => cx.emit(TemplatesEvent::Closed),
            TextFieldEvent::Blurred => {}
        });

        let sub_name = cx.subscribe(&name_field, |this, _, event: &TextFieldEvent, cx| match event {
            TextFieldEvent::Submitted(_) => this.save_inline_edit(cx),
            TextFieldEvent::Escape => this.cancel_inline_edit(cx),
            TextFieldEvent::Changed(_) | TextFieldEvent::Blurred => {}
        });

        let sub_abbr = cx.subscribe(&abbr_field, |this, field, event: &TextFieldEvent, cx| match event {
            TextFieldEvent::Submitted(_) => this.save_inline_edit(cx),
            TextFieldEvent::Escape => this.cancel_inline_edit(cx),
            TextFieldEvent::Changed(raw) => {
                let cleaned = sanitize_template_abbr(raw);
                if cleaned != *raw {
                    field.update(cx, |f, cx| f.set_text(cleaned, false, cx));
                }
                cx.notify();
            }
            TextFieldEvent::Blurred => {}
        });

        let sub_sess = cx.subscribe(&session, |this, _, event: &SessionEvent, cx| match event {
            SessionEvent::WorkspaceReset => cx.emit(TemplatesEvent::Closed),
            SessionEvent::TemplatesChanged | SessionEvent::TreeChanged { .. } | SessionEvent::HistoryApplied { .. } => {
                this.refresh(cx);
                cx.notify();
            }
            _ => {}
        });

        let mut modal = Self {
            session,
            query_field,
            name_field,
            abbr_field,
            name_fallback_placeholder,
            selected: 0,
            items: Vec::new(),
            total_count: 0,
            editing_id: None,
            scroll: ScrollHandle::new(),
            focus,
            _subscriptions: vec![sub_q, sub_name, sub_abbr, sub_sess],
        };
        modal.refresh(cx);

        if let Some(raw_target) = initial_edit {
            let src = modal.session.read(cx).ws.tree.source(raw_target);
            if let Some(pos) = modal.items.iter().position(|it| it.id == src) {
                modal.selected = pos;
                modal.begin_inline_edit(src, Some(window), cx);
            } else {
                modal.query_field.update(cx, |f, cx| f.focus(window, cx));
            }
        } else {
            modal.query_field.update(cx, |f, cx| f.focus(window, cx));
        }

        modal
    }

    pub fn active_focus_handle(&self, cx: &App) -> FocusHandle {
        if self.editing_id.is_some() {
            self.name_field.read(cx).focus_handle().clone()
        } else {
            self.query_field.read(cx).focus_handle().clone()
        }
    }

    pub fn set_query(&mut self, query: String, cx: &mut Context<Self>) {
        self.query_field.update(cx, |f, cx| f.set_text(query, false, cx));
        self.selected = 0;
        self.refresh(cx);
        cx.notify();
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let q = self.query_field.read(cx).text().trim().trim_start_matches(['/', '、']).to_lowercase();
        let all_entries = {
            let s = self.session.read(cx);
            let entries = s.active_template_entries();
            entries
                .into_iter()
                .map(|e| TemplateRowItem {
                    id: e.id,
                    custom_name: e.name,
                    abbr: e.abbr,
                    node_label: s.node_label(e.id),
                    path: template_path_label(s, e.id),
                })
                .collect::<Vec<_>>()
        };
        self.total_count = all_entries.len();
        if let Some(edit_id) = self.editing_id {
            if !all_entries.iter().any(|it| it.id == edit_id) {
                self.editing_id = None;
            }
        }
        self.items = if q.is_empty() {
            all_entries
        } else {
            all_entries
                .into_iter()
                .filter(|it| {
                    it.custom_name.to_lowercase().contains(&q)
                        || it.abbr.to_lowercase().contains(&q)
                        || it.node_label.to_lowercase().contains(&q)
                        || it.path.to_lowercase().contains(&q)
                })
                .collect()
        };
        if self.items.is_empty() {
            self.selected = 0;
        } else if self.selected >= self.items.len() {
            self.selected = self.items.len() - 1;
        }
    }

    pub fn move_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        if self.items.is_empty() {
            return;
        }
        let last = self.items.len() - 1;
        self.selected = self.selected.saturating_add_signed(delta).min(last);
        self.scroll.scroll_to_item(self.selected);
        cx.notify();
    }

    pub fn confirm_jump(&mut self, cx: &mut Context<Self>) {
        if let Some(item) = self.items.get(self.selected) {
            cx.emit(TemplatesEvent::Jump(item.id));
        }
    }

    pub fn jump_to(&mut self, id: NodeId, cx: &mut Context<Self>) {
        cx.emit(TemplatesEvent::Jump(id));
    }

    pub fn begin_inline_edit(&mut self, id: NodeId, window: Option<&mut Window>, cx: &mut Context<Self>) {
        let Some(entry) = self.session.read(cx).template_entry(id).cloned() else { return };
        let fallback_label = self.session.read(cx).node_label(entry.id);
        self.editing_id = Some(entry.id);
        if let Some(pos) = self.items.iter().position(|it| it.id == entry.id) {
            self.selected = pos;
        }
        *self.name_fallback_placeholder.borrow_mut() = Some(fallback_label);
        self.name_field.update(cx, |f, cx| {
            f.set_text(entry.name, false, cx);
            if let Some(w) = window {
                f.focus(w, cx);
                f.select_all_text(cx);
            }
        });
        self.abbr_field.update(cx, |f, cx| {
            f.set_text(entry.abbr, false, cx);
        });
        cx.notify();
    }

    pub fn save_inline_edit(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.editing_id.take() else { return };
        *self.name_fallback_placeholder.borrow_mut() = None;
        let name = self.name_field.read(cx).text().to_string();
        let abbr = self.abbr_field.read(cx).text().to_string();
        self.session.update(cx, |s, cx| {
            s.set_template_meta(id, &name, &abbr, cx);
        });
        self.refresh(cx);
        cx.notify();
    }

    pub fn cancel_inline_edit(&mut self, cx: &mut Context<Self>) {
        if self.editing_id.take().is_some() {
            *self.name_fallback_placeholder.borrow_mut() = None;
            cx.notify();
        }
    }

    /// Returns `(cleaned_abbr, other_display_title)` if another active template already uses `raw_abbr`
    /// (matched case-insensitively after normalization).
    pub fn abbr_conflict(&self, target_id: NodeId, raw_abbr: &str, cx: &App) -> Option<(String, String)> {
        let cleaned = sanitize_template_abbr(raw_abbr);
        if cleaned.is_empty() {
            return None;
        }
        let needle = cleaned.to_lowercase();
        let s = self.session.read(cx);
        s.active_template_entries().into_iter().find_map(|entry| {
            if entry.id == target_id || entry.abbr.is_empty() {
                return None;
            }
            if entry.abbr.to_lowercase() == needle {
                let other_name = if entry.name.is_empty() { s.node_label(entry.id) } else { entry.name };
                Some((cleaned.clone(), other_name))
            } else {
                None
            }
        })
    }

    pub fn duplicate_abbrs(&self, cx: &App) -> HashSet<String> {
        let s = self.session.read(cx);
        let mut counts: HashMap<String, usize> = HashMap::new();
        for entry in s.active_template_entries() {
            if !entry.abbr.is_empty() {
                *counts.entry(entry.abbr.to_lowercase()).or_insert(0) += 1;
            }
        }
        counts.into_iter().filter_map(|(k, c)| (c > 1).then_some(k)).collect()
    }

    pub fn remove_template(&mut self, id: NodeId, cx: &mut Context<Self>) {
        if self.editing_id == Some(id) {
            self.editing_id = None;
        }
        self.session.update(cx, |s, cx| {
            if s.is_template(id) {
                s.toggle_template(id, cx);
            }
        });
        self.refresh(cx);
        cx.notify();
    }
}

impl Render for TemplatesModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let vh = f32::from(window.viewport_size().height);
        let top = px((vh * 0.13).clamp(36., 110.));
        let max_height = px((vh - f32::from(top) - 36.).clamp(240., 560.));

        let duplicate_abbrs = self.duplicate_abbrs(cx);
        let mut list_h = 0.0_f32;
        let rows: Vec<gpui::AnyElement> = if self.items.is_empty() {
            list_h = ROW_H;
            let msg = if self.total_count == 0 { t!("templates.empty") } else { t!("templates.no_matches") };
            vec![h_flex()
                .h(px(ROW_H))
                .px_3()
                .text_size(theme.font_size.caption)
                .text_color(theme.colors.muted)
                .child(msg)
                .into_any_element()]
        } else {
            self.items
                .iter()
                .enumerate()
                .map(|(ix, item)| {
                    let id = item.id;
                    let on = ix == self.selected;
                    let is_editing = self.editing_id == Some(id);
                    if is_editing {
                        let conflict = self.abbr_conflict(id, self.abbr_field.read(cx).text(), cx);
                        list_h += EDIT_ROW_H + if conflict.is_some() { EDIT_ROW_CONFLICT_EXTRA_H } else { 0. };
                        let border_color =
                            if conflict.is_some() { theme.colors.danger.opacity(0.6) } else { theme.colors.accent.opacity(0.45) };
                        let qf_save = self.query_field.clone();
                        let qf_cancel = self.query_field.clone();
                        return v_flex()
                            .id(("tpl-edit-row", id.as_usize()))
                            .w_full()
                            .p_2()
                            .gap_2()
                            .rounded(theme.radius.md)
                            .bg(theme.colors.input_bg)
                            .border_1()
                            .border_color(border_color)
                            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                            .child(
                                h_flex().gap_2().items_center().child(VisualIconSlot::new(icons::TEMPLATE).size(MD)).child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .text_size(theme.font_size.caption)
                                        .text_color(theme.colors.muted)
                                        .child(format!("{} · {}", item.node_label, item.path)),
                                ),
                            )
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(div().flex_1().min_w_0().child(self.name_field.clone()))
                                    .child(
                                        h_flex()
                                            .gap_1()
                                            .items_center()
                                            .child(div().text_size(theme.font_size.sub).text_color(theme.colors.muted).child("/"))
                                            .child(self.abbr_field.clone()),
                                    )
                                    .child(Button::primary("tpl-save", t!("templates.save")).on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            this.save_inline_edit(cx);
                                            qf_save.update(cx, |f, cx| f.focus(window, cx));
                                        },
                                    )))
                                    .child(Button::secondary("tpl-cancel", t!("templates.cancel")).on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            this.cancel_inline_edit(cx);
                                            qf_cancel.update(cx, |f, cx| f.focus(window, cx));
                                        },
                                    ))),
                            )
                            .when_some(conflict, |d, (abbr, other_name)| {
                                d.child(
                                    div()
                                        .text_size(theme.font_size.xs)
                                        .text_color(theme.colors.danger)
                                        .truncate_line()
                                        .child(t!("templates.abbr_conflict", abbr = abbr, name = other_name)),
                                )
                            })
                            .into_any_element();
                    }

                    list_h += ROW_H;
                    let title = item.display_title().to_string();
                    let subtitle =
                        if item.custom_name.is_empty() { item.path.clone() } else { format!("{} · {}", item.node_label, item.path) };
                    let is_dup_abbr = !item.abbr.is_empty() && duplicate_abbrs.contains(&item.abbr.to_lowercase());
                    let abbr_badge = (!item.abbr.is_empty()).then(|| {
                        div()
                            .flex_none()
                            .px(px(6.))
                            .py(px(1.))
                            .rounded(theme.radius.sm)
                            .bg(if is_dup_abbr { theme.colors.danger.opacity(0.12) } else { theme.colors.code_bg })
                            .when(is_dup_abbr, |d| d.border_1().border_color(theme.colors.danger.opacity(0.5)))
                            .font_family(theme.fonts.mono)
                            .text_size(theme.font_size.xs)
                            .text_color(if is_dup_abbr { theme.colors.danger } else { theme.colors.accent })
                            .child(format!("/{}", item.abbr))
                    });
                    let dup_label = is_dup_abbr.then(|| {
                        div()
                            .flex_none()
                            .text_size(theme.font_size.xs)
                            .text_color(theme.colors.danger)
                            .child(t!("templates.abbr_duplicate"))
                    });

                    h_flex()
                        .id(("tpl-row", id.as_usize()))
                        .group("tpl-row")
                        .w_full()
                        .h(px(ROW_H))
                        .px_2()
                        .gap_2()
                        .items_center()
                        .rounded(theme.radius.md)
                        .cursor_pointer()
                        .when(on, |d| d.bg(theme.colors.hover))
                        .hover(|s| s.bg(theme.colors.hover))
                        .child(VisualIconSlot::new(icons::TEMPLATE).size(MD))
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    h_flex()
                                        .gap_2()
                                        .items_center()
                                        .child(
                                            div()
                                                .min_w_0()
                                                .overflow_hidden()
                                                .whitespace_nowrap()
                                                .text_ellipsis()
                                                .font_weight(FontWeight::MEDIUM)
                                                .text_size(theme.font_size.body)
                                                .text_color(theme.colors.text)
                                                .child(title),
                                        )
                                        .children(abbr_badge)
                                        .children(dup_label),
                                )
                                .child(
                                    div()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .whitespace_nowrap()
                                        .text_ellipsis()
                                        .text_size(theme.font_size.xs)
                                        .text_color(theme.colors.muted)
                                        .child(subtitle),
                                ),
                        )
                        .child(
                            h_flex()
                                .flex_none()
                                .gap_1()
                                .items_center()
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .child(IconButton::tool(("tpl-edit", id.as_usize()), "notebook-pen").color(theme.colors.muted).on_click(
                                    cx.listener(move |this, _, window, cx| {
                                        this.begin_inline_edit(id, Some(window), cx);
                                    }),
                                ))
                                .child(
                                    IconButton::tool(("tpl-jump", id.as_usize()), "corner-down-right").color(theme.colors.muted).on_click(
                                        cx.listener(move |this, _, _, cx| {
                                            this.jump_to(id, cx);
                                        }),
                                    ),
                                )
                                .child(IconButton::tool(("tpl-remove", id.as_usize()), "trash-2").color(theme.colors.muted).on_click(
                                    cx.listener(move |this, _, window, cx| {
                                        this.remove_template(id, cx);
                                        this.query_field.update(cx, |f, cx| f.focus(window, cx));
                                    }),
                                )),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.selected = ix;
                            this.jump_to(id, cx);
                        }))
                        .into_any_element()
                })
                .collect()
        };

        Scrim::new()
            .track_focus(&self.focus)
            .items_start()
            .on_left_mouse_down(cx.listener(|_, _, _, cx| cx.emit(TemplatesEvent::Closed)))
            .child(
                Sheet::new("templates-card")
                    .mt(top)
                    .w(px(580.))
                    .max_w(gpui::relative(0.95))
                    .max_h(max_height)
                    .v_flex()
                    .child(
                        div()
                            .px(px(6.))
                            .pt(px(6.))
                            .v_flex()
                            .child(
                                h_flex()
                                    .px_2()
                                    .pt_1()
                                    .justify_between()
                                    .items_center()
                                    .child(Overline::new(t!("templates.title")))
                                    .child(div().text_size(theme.font_size.xs).text_color(theme.colors.faint).child(t!("templates.hint"))),
                            )
                            .child(
                                h_flex()
                                    .px_2()
                                    .py_2()
                                    .gap_2()
                                    .child(VisualIconSlot::new(VisualIcon::Svg("search")).size(MD))
                                    .child(div().flex_1().min_w_0().child(self.query_field.clone())),
                            ),
                    )
                    .child(div().w_full().h(px(1.)).bg(theme.colors.divider))
                    .child(
                        div().v_flex().min_h_0().px(px(6.)).pt(px(4.)).pb(px(6.)).child(
                            ScrollArea::new(
                                "templates-bar",
                                &self.scroll,
                                div()
                                    .id("templates-list")
                                    .absolute()
                                    .inset_0()
                                    .overflow_y_scroll()
                                    .track_scroll(&self.scroll)
                                    .v_flex()
                                    .gap(px(2.))
                                    .children(rows),
                            )
                            .h(px((list_h + 8.).min(400.)))
                            .min_h_0(),
                        ),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use flowie_core::{Tree, ROOT};
    use flowie_doc::Workspace;
    use gpui::TestAppContext;

    use super::*;

    #[gpui::test]
    fn templates_modal_filters_renames_jumps_and_removes_without_trashing_node(cx: &mut TestAppContext) {
        let mut tree = Tree::new();
        let eq_tpl = tree.create_at(ROOT, 0, "$$\\begin{aligned}\na &= b\n\\end{aligned}$$");
        let daily_tpl = tree.create_at(ROOT, 1, "Daily Review {{date}}");
        let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
        session.update(cx, |s, cx| {
            s.toggle_template(eq_tpl, cx);
            s.toggle_template(daily_tpl, cx);
        });

        let (modal, cx) = cx.add_window_view(|window, cx| TemplatesModal::new(session.clone(), Some(eq_tpl), window, cx));
        let events = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let observed = events.clone();
        let _sub = cx.update(|_, cx| cx.subscribe(&modal, move |_, ev: &TemplatesEvent, _| observed.borrow_mut().push(ev.clone())));
        cx.run_until_parked();

        // Opened with `initial_edit = Some(eq_tpl)`: inline editor is active on `eq_tpl`.
        modal.read_with(cx, |m, _| {
            assert_eq!(m.editing_id, Some(eq_tpl));
            assert_eq!(m.items.len(), 2);
        });

        // Save custom name and `/align` abbreviation without closing the modal.
        modal.update_in(cx, |m, window, cx| {
            m.name_field.update(cx, |f, cx| f.set_text("Aligned Equation", false, cx));
            m.abbr_field.update(cx, |f, cx| f.set_text("/align", false, cx));
            m.save_inline_edit(cx);
            let _ = window;
        });
        assert!(events.borrow().is_empty());
        session.read_with(cx, |s, _| {
            let entry = s.template_entry(eq_tpl).unwrap();
            assert_eq!(entry.name, "Aligned Equation");
            assert_eq!(entry.abbr, "align");
        });

        // Filter by `/align` and confirm jump.
        modal.update(cx, |m, cx| {
            m.set_query("/align".into(), cx);
            assert_eq!(m.items.len(), 1);
            assert_eq!(m.items[0].display_title(), "Aligned Equation");
            m.confirm_jump(cx);
        });
        assert_eq!(events.borrow().as_slice(), &[TemplatesEvent::Jump(eq_tpl)]);

        // Removing template status removes it from active templates while keeping the bullet in the tree.
        modal.update(cx, |m, cx| {
            m.set_query(String::new(), cx);
            m.remove_template(daily_tpl, cx);
            assert_eq!(m.items.len(), 1);
        });
        session.read_with(cx, |s, _| {
            assert!(!s.is_template(daily_tpl));
            assert!(s.ws.tree.contains(daily_tpl));
        });
    }

    #[gpui::test]
    fn templates_modal_strips_leading_slash_and_detects_abbr_conflicts(cx: &mut TestAppContext) {
        use gpui::EntityInputHandler as _;

        let mut tree = Tree::new();
        let tpl_a = tree.create_at(ROOT, 0, "Aligned Equation");
        let tpl_b = tree.create_at(ROOT, 1, "Daily Review");
        let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
        session.update(cx, |s, cx| {
            s.toggle_template(tpl_a, cx);
            s.toggle_template(tpl_b, cx);
            s.set_template_meta(tpl_a, "Equation", "align", cx);
        });

        let (modal, cx) = cx.add_window_view(|window, cx| TemplatesModal::new(session.clone(), Some(tpl_b), window, cx));
        cx.run_until_parked();

        // Typing `/align` or `、ALIGN` strips the slash/comma immediately and detects case-insensitive conflict.
        cx.update(|window, cx| {
            let abbr_field = modal.read(cx).abbr_field.clone();
            abbr_field.update(cx, |f, cx| f.replace_text_in_range(None, "/ALIGN", window, cx));
        });
        cx.run_until_parked();
        modal.read_with(cx, |m, cx| {
            assert_eq!(m.abbr_field.read(cx).text(), "ALIGN");
            assert_eq!(m.abbr_conflict(tpl_b, m.abbr_field.read(cx).text(), cx), Some(("ALIGN".into(), "Equation".into())));
            assert_eq!(m.abbr_conflict(tpl_a, "align", cx), None);
        });

        // Saving a duplicate abbr surfaces it in `duplicate_abbrs` for non-editing rows.
        modal.update(cx, |m, cx| {
            m.save_inline_edit(cx);
            assert!(m.duplicate_abbrs(cx).contains("align"));
        });
    }
}
