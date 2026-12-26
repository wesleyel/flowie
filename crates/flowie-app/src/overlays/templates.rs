//! Dedicated modal for viewing, filtering, jumping to, renaming, setting `/` abbreviations on,
//! and removing saved outline templates.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use flowie_core::{markup, template::sanitize_template_abbr, NodeId};
use gpui::{prelude::*, App, Context, Entity, EventEmitter, FocusHandle, Render, ScrollHandle, SharedString, Window};

use crate::services::session::{DocumentSession, SessionEvent};
use flowie_ui::components::search::{command_result_label, result_label};
use flowie_ui::components::templates_modal::{
    template_query, TemplateEditorConflict, TemplateEditorView, TemplateIntent, TemplateItemView, TemplateLayout, TemplatesSheet,
};
use flowie_ui::components::{EscapePolicy, TextField, TextFieldEvent};
use flowie_ui::i18n::t;
use flowie_ui::ui::anim::EnterAnim;
use flowie_ui::ui::theme::ActiveTheme;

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

#[derive(Clone)]
struct TemplatePreview {
    title: SharedString,
    source: SharedString,
    abbr: SharedString,
}

pub struct TemplatesModal {
    session: Entity<DocumentSession>,
    pub query_field: Entity<TextField>,
    pub name_field: Entity<TextField>,
    pub abbr_field: Entity<TextField>,
    name_fallback_placeholder: Rc<RefCell<Option<String>>>,
    pub selected: usize,
    pub items: Vec<TemplateRowItem>,
    // Only while filtering. A long source line is scanned once per refresh, not on every paint.
    previews: HashMap<NodeId, TemplatePreview>,
    pub total_count: usize,
    pub editing_id: Option<NodeId>,
    pub scroll: ScrollHandle,
    last_layout: Option<TemplateLayout>,
    focus: FocusHandle,
    pub(crate) entrance: EnterAnim,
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
            TextField::palette_query(cx)
                .with_placeholder_fn(|| t!("templates.placeholder").into())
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
                                let _ = entity_for_key.update(cx, |this, cx| this.move_page(-1, cx));
                                return true;
                            }
                            "pagedown" => {
                                let _ = entity_for_key.update(cx, |this, cx| this.move_page(1, cx));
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
                .with_placeholder_when_focused(true)
                .on_submit(move |_, window, cx| window.focus(&qf_focus_sub_1, cx))
                .on_escape(move |window, cx| window.focus(&qf_focus_esc_1, cx))
        });

        let qf_focus_sub_2 = qf_focus.clone();
        let qf_focus_esc_2 = qf_focus;
        let abbr_field = cx.new(|cx| {
            TextField::new(cx)
                .with_placeholder_fn(|| t!("templates.abbr_placeholder").into())
                .with_placeholder_when_focused(true)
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
            TextFieldEvent::Changed(_) => this.refresh_filter(cx),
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
            previews: HashMap::new(),
            total_count: 0,
            editing_id: None,
            scroll: ScrollHandle::new(),
            last_layout: None,
            focus,
            entrance: EnterAnim::start(cx),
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
        self.refresh_filter(cx);
    }

    fn refresh_filter(&mut self, cx: &mut Context<Self>) {
        self.selected = 0;
        self.refresh(cx);
        self.scroll.scroll_to_item(0);
        cx.notify();
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let q = template_query(self.query_field.read(cx).text());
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
        self.previews.clear();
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
                .inspect(|it| {
                    let terms = std::slice::from_ref(&q);
                    let title = result_label(it.display_title(), terms);
                    // Search includes the entire path, even when the resting row shows only the last parent.
                    let source = if it.custom_name.is_empty() {
                        result_label(&it.path, terms)
                    } else {
                        result_label(&format!("{} · {}", it.node_label, it.path), terms)
                    };
                    // Like commands, two abbreviations may differ just after the matching word.
                    let abbr = command_result_label(&it.abbr, terms);
                    self.previews.insert(it.id, TemplatePreview { title: title.into(), source: source.into(), abbr: abbr.into() });
                })
                .collect()
        };
        if self.items.is_empty() {
            self.selected = 0;
        } else if self.selected >= self.items.len() {
            self.selected = self.items.len() - 1;
        }
    }

    fn move_page(&mut self, direction: isize, cx: &mut Context<Self>) {
        // An open name/abbreviation editor can be taller than a normal row.
        // Count full rows from the selection, not partially visible edge rows.
        let mut remaining = self.scroll.bounds().size.height;
        let mut index = self.selected;
        let mut rows = 0;
        while let Some(row) = self.scroll.bounds_for_item(index) {
            if row.size.height > remaining {
                break;
            }
            remaining -= row.size.height;
            rows += 1;
            let Some(next) = index.checked_add_signed(direction) else { break };
            index = next;
        }
        self.move_selection(direction * rows.max(1), cx);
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

impl TemplatesModal {
    fn on_intent(&mut self, intent: &TemplateIntent, window: &mut Window, cx: &mut Context<Self>) {
        match *intent {
            TemplateIntent::FocusQuery => {
                self.query_field.update(cx, |f, cx| f.focus(window, cx));
            }
            TemplateIntent::Jump(ix) => {
                if let Some(id) = self.items.get(ix).map(|it| it.id) {
                    self.selected = ix;
                    self.jump_to(id, cx);
                }
            }
            TemplateIntent::BeginEdit(ix) => {
                if let Some(id) = self.items.get(ix).map(|it| it.id) {
                    self.begin_inline_edit(id, Some(window), cx);
                }
            }
            TemplateIntent::Remove(ix) => {
                if let Some(id) = self.items.get(ix).map(|it| it.id) {
                    self.remove_template(id, cx);
                    self.query_field.update(cx, |f, cx| f.focus(window, cx));
                }
            }
            TemplateIntent::SaveEdit => {
                self.save_inline_edit(cx);
                self.query_field.update(cx, |f, cx| f.focus(window, cx));
            }
            TemplateIntent::CancelEdit => {
                self.cancel_inline_edit(cx);
                self.query_field.update(cx, |f, cx| f.focus(window, cx));
            }
            TemplateIntent::Dismiss => cx.emit(TemplatesEvent::Closed),
        }
    }
}

impl Render for TemplatesModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let layout = TemplateLayout::measure(window.viewport_size(), cx.theme().ui_scale);
        if self.last_layout.replace(layout).is_some_and(|old| old.row != layout.row || old.body_limit != layout.body_limit) {
            self.scroll.scroll_to_item(self.selected);
        }
        let duplicates = if self.items.is_empty() { Default::default() } else { self.duplicate_abbrs(cx) };
        let mut editing = None;
        let items = self
            .items
            .iter()
            .enumerate()
            .map(|(ix, item)| {
                if self.editing_id == Some(item.id) {
                    let conflict = self
                        .abbr_conflict(item.id, self.abbr_field.read(cx).text(), cx)
                        .map(|(abbr, name)| TemplateEditorConflict { abbr: abbr.into(), name: name.into() });
                    editing =
                        Some(TemplateEditorView { index: ix, source: format!("{} · {}", item.node_label, item.path).into(), conflict });
                }
                let TemplatePreview { title, source, abbr } = self.previews.get(&item.id).cloned().unwrap_or_else(|| {
                    let path = if layout.stacked { item.path.rsplit(" › ").next().unwrap_or(&item.path) } else { &item.path };
                    let source = if item.custom_name.is_empty() { path.to_owned() } else { format!("{} · {path}", item.node_label) };
                    TemplatePreview { title: item.display_title().to_owned().into(), source: source.into(), abbr: item.abbr.clone().into() }
                });
                let duplicate = !item.abbr.is_empty() && duplicates.contains(&item.abbr.to_lowercase());
                TemplateItemView { key: item.id.as_usize(), title, source, abbr, duplicate }
            })
            .collect();

        let motion = self.entrance.sample(window, cx);
        TemplatesSheet { items, total_count: self.total_count, selected: self.selected, editing }.paint_modal_with_motion(
            layout,
            &self.focus,
            self.query_field.clone(),
            self.name_field.clone(),
            self.abbr_field.clone(),
            &self.scroll,
            motion,
            cx,
            cx.listener(Self::on_intent),
        )
    }
}

#[cfg(test)]
mod tests {
    use flowie_core::{Tree, ROOT};
    use flowie_doc::Workspace;
    use gpui::{px, size, TestAppContext};

    use super::*;

    fn open_many_templates(cx: &mut TestAppContext) -> (Entity<TemplatesModal>, &mut gpui::VisualTestContext) {
        use crate::actions::keymap::KeymapEngine;
        use crate::config::AppConfig;
        use flowie_ui::platform;

        cx.update(|cx| {
            let host = platform::create_host();
            platform::install_platform(host.clone(), cx);
            KeymapEngine::install(&AppConfig::default(), host.as_ref(), cx);
        });
        let mut tree = Tree::new();
        let ids: Vec<_> = (0..26).map(|i| tree.create_at(ROOT, i, &format!("Template {i:02}"))).collect();
        let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
        session.update(cx, |s, cx| {
            for id in ids {
                s.toggle_template(id, cx);
            }
        });
        let (modal, cx) = cx.add_window_view(|window, cx| TemplatesModal::new(session, None, window, cx));
        cx.simulate_resize(size(px(400.), px(320.)));
        cx.run_until_parked();
        (modal, cx)
    }

    fn assert_selection_visible(modal: &Entity<TemplatesModal>, cx: &gpui::VisualTestContext, expected: usize) {
        modal.read_with(cx, |m, _| {
            let viewport = m.scroll.bounds();
            let row = m.scroll.bounds_for_item(expected).expect("template row measured");
            let y = m.scroll.offset().y;
            assert_eq!(m.selected, expected, "list {:?}, row {:?}", viewport.size.height, row.size.height);
            assert!(
                row.top() + y >= viewport.top() && row.bottom() + y <= viewport.bottom(),
                "selection {expected}: {row:?} + {y:?} in {viewport:?}"
            );
        });
    }

    #[derive(Clone, Copy)]
    enum TemplateClick {
        Row,
        Edit,
        Remove,
    }

    fn check_template_release(cx: &mut TestAppContext, button: TemplateClick, redraw: bool) {
        use gpui::{point, MouseButton};

        let (modal, cx) = open_many_templates(cx);
        cx.simulate_resize(size(px(900.), px(800.)));
        cx.update(|window, app| window.draw(app).clear(app));
        let (session, first, next, other, at) = modal.read_with(cx, |m, app| {
            let theme = app.theme();
            let k = theme.ui_scale;
            let btn = theme.control.large;
            let row = m.scroll.bounds_for_item(0).expect("first template measured");
            assert_eq!(m.scroll.offset().y, px(0.));
            assert!(!m.last_layout.unwrap().stacked);
            let right = row.right() - px(9. * k);
            let x = match button {
                TemplateClick::Row => row.left() + px(48. * k),
                TemplateClick::Edit => right - btn * 2.5 - px(4. * k),
                TemplateClick::Remove => right - btn * 0.5,
            };
            (m.session.clone(), m.items[0].id, m.items[1].id, m.items[2].id, point(x, row.center().y))
        });
        let events = Rc::new(RefCell::new(Vec::new()));
        let observed = events.clone();
        let _sub = cx.update(|_, cx| cx.subscribe(&modal, move |_, ev: &TemplatesEvent, _| observed.borrow_mut().push(ev.clone())));

        // The session can update between a press and the next display frame.
        cx.simulate_mouse_down(at, MouseButton::Left, Default::default());
        session.update(cx, |s, cx| assert!(!s.toggle_template(first, cx)));
        modal.read_with(cx, |m, _| assert_eq!(m.items[0].id, next));
        if redraw {
            cx.update(|window, app| window.draw(app).clear(app));
        }
        cx.simulate_mouse_up(at, MouseButton::Left, Default::default());
        assert!(events.borrow().is_empty(), "stale jump: {:?}", events.borrow());
        modal.read_with(cx, |m, _| assert_eq!(m.editing_id, None, "edited the replacement"));
        session.read_with(cx, |s, _| assert!(s.is_template(next), "removed the replacement"));

        // A fresh click on the same spot still works across an unrelated refresh.
        cx.update(|window, app| window.draw(app).clear(app));
        cx.simulate_mouse_down(at, MouseButton::Left, Default::default());
        session.update(cx, |s, cx| assert!(s.set_template_meta(other, "Updated", "", cx)));
        modal.read_with(cx, |m, _| {
            assert_eq!(m.items[0].id, next);
            assert_eq!(m.items[1].custom_name, "Updated");
        });
        cx.simulate_mouse_up(at, MouseButton::Left, Default::default());
        match button {
            TemplateClick::Row => assert_eq!(events.borrow().as_slice(), &[TemplatesEvent::Jump(next)]),
            TemplateClick::Edit => modal.read_with(cx, |m, _| assert_eq!(m.editing_id, Some(next))),
            TemplateClick::Remove => session.read_with(cx, |s, _| assert!(!s.is_template(next))),
        }
    }

    #[gpui::test]
    fn template_release_before_redraw_does_not_remove_the_replacement(cx: &mut TestAppContext) {
        check_template_release(cx, TemplateClick::Remove, false);
    }

    #[gpui::test]
    fn template_release_before_redraw_does_not_edit_the_replacement(cx: &mut TestAppContext) {
        check_template_release(cx, TemplateClick::Edit, false);
    }

    #[gpui::test]
    fn template_release_before_redraw_does_not_jump_to_the_replacement(cx: &mut TestAppContext) {
        check_template_release(cx, TemplateClick::Row, false);
    }

    #[gpui::test]
    fn template_release_after_redraw_requires_a_new_press_to_remove(cx: &mut TestAppContext) {
        check_template_release(cx, TemplateClick::Remove, true);
    }

    #[gpui::test]
    fn template_page_keys_follow_the_visible_rows_after_resize(cx: &mut TestAppContext) {
        let (modal, cx) = open_many_templates(cx);
        assert_selection_visible(&modal, cx, 0);
        cx.simulate_keystrokes("pagedown");
        cx.run_until_parked();
        assert_selection_visible(&modal, cx, 2);
        cx.simulate_resize(size(px(900.), px(800.)));
        cx.run_until_parked();
        assert_selection_visible(&modal, cx, 2);
        for (key, expected) in [("pagedown", 11), ("pagedown", 20), ("pagedown", 25), ("pagedown", 25), ("pageup", 16)] {
            cx.simulate_keystrokes(key);
            cx.run_until_parked();
            assert_selection_visible(&modal, cx, expected);
        }
        cx.simulate_resize(size(px(400.), px(320.)));
        cx.run_until_parked();
        assert_selection_visible(&modal, cx, 16);
        for expected in [14, 12, 10, 8, 6, 4, 2, 0, 0] {
            cx.simulate_keystrokes("pageup");
            cx.run_until_parked();
            assert_selection_visible(&modal, cx, expected);
        }
    }

    #[gpui::test]
    fn template_filter_returns_to_first_result_after_paging(cx: &mut TestAppContext) {
        let (modal, cx) = open_many_templates(cx);
        cx.simulate_keystrokes("pagedown pagedown pagedown");
        cx.run_until_parked();
        cx.simulate_keystrokes("1");
        cx.run_until_parked();
        assert_selection_visible(&modal, cx, 0);
        let events = Rc::new(RefCell::new(Vec::new()));
        let observed = events.clone();
        let _sub = cx.update(|_, cx| cx.subscribe(&modal, move |_, ev: &TemplatesEvent, _| observed.borrow_mut().push(ev.clone())));
        cx.simulate_keystrokes("pagedown");
        cx.run_until_parked();
        assert_selection_visible(&modal, cx, 2);
        let target = modal.read_with(cx, |m, _| {
            assert_eq!(m.items.len(), 12);
            m.items[2].id
        });
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert_eq!(events.borrow().as_slice(), &[TemplatesEvent::Jump(target)]);
        modal.update(cx, |m, cx| m.set_query("missing".into(), cx));
        cx.simulate_keystrokes("pageup pagedown enter");
        cx.run_until_parked();
        assert_eq!(events.borrow().len(), 1);
        modal.update(cx, |m, cx| m.set_query(String::new(), cx));
        cx.run_until_parked();
        assert_selection_visible(&modal, cx, 0);
    }

    #[gpui::test]
    fn filtering_can_reposition_an_open_template_editor_without_stealing_selection(cx: &mut TestAppContext) {
        let (modal, cx) = open_many_templates(cx);
        cx.simulate_keystrokes("pagedown pagedown pagedown pagedown pagedown pagedown f2");
        cx.run_until_parked();
        cx.simulate_input("unsaved");
        let editing = modal.update_in(cx, |m, window, cx| {
            m.on_intent(&TemplateIntent::FocusQuery, window, cx);
            m.items[12].id
        });
        cx.simulate_keystrokes("1");
        cx.run_until_parked();
        modal.read_with(cx, |m, cx| {
            assert_eq!(m.editing_id, Some(editing));
            assert_eq!(m.items[3].id, editing); // 01, 10, 11, 12, ...
            assert_eq!(m.name_field.read(cx).text(), "unsaved");
        });
        assert_selection_visible(&modal, cx, 0);
    }

    #[gpui::test]
    fn template_paging_follows_the_expanded_editor_and_large_type(cx: &mut TestAppContext) {
        use flowie_ui::ui::theme::{set_active_theme, ThemeOptions, ThemeRegistry};

        let (modal, cx) = open_many_templates(cx);
        cx.simulate_keystrokes("pagedown f2");
        cx.run_until_parked();
        assert_selection_visible(&modal, cx, 2);
        modal.update_in(cx, |m, window, cx| {
            assert_eq!(m.editing_id, Some(m.items[2].id));
            m.on_intent(&TemplateIntent::FocusQuery, window, cx);
        });
        // The expanded editor takes up the bulk of this page.
        cx.simulate_keystrokes("pagedown");
        cx.run_until_parked();
        assert_selection_visible(&modal, cx, 3);
        modal.update(cx, |m, cx| m.cancel_inline_edit(cx));
        cx.update(|window, app| {
            let theme = ThemeRegistry::builtin().resolve(&ThemeOptions { ui_size: 18, ..Default::default() });
            set_active_theme(theme, app);
            window.refresh();
        });
        cx.run_until_parked();
        assert_selection_visible(&modal, cx, 3);
        cx.simulate_keystrokes("pageup");
        cx.run_until_parked();
        assert_selection_visible(&modal, cx, 2);
    }

    #[gpui::test]
    fn template_abbr_hit_edits_and_opens_the_original_template(cx: &mut TestAppContext) {
        let (modal, cx) = open_many_templates(cx);
        let (session, first, second) = modal.read_with(cx, |m, _| (m.session.clone(), m.items[0].id, m.items[1].id));
        let prefix = "文👨‍👩‍👧‍👦".repeat(66);
        let target = format!("{prefix}归档乙");
        session.update(cx, |s, cx| {
            s.set_template_meta(first, "本周纪要", &format!("{prefix}归档甲"), cx);
            s.set_template_meta(second, "本周纪要", &target, cx);
        });
        let events = Rc::new(RefCell::new(Vec::new()));
        let observed = events.clone();
        let _sub = cx.update(|_, cx| cx.subscribe(&modal, move |_, ev: &TemplatesEvent, _| observed.borrow_mut().push(ev.clone())));
        cx.simulate_input("、归档");
        cx.run_until_parked();
        modal.read_with(cx, |m, _| {
            assert_eq!(m.items.len(), 2);
            assert_eq!(m.items[1].id, second);
            assert_eq!(m.items[1].abbr, target);
            let preview = &m.previews[&second].abbr;
            assert!(preview.starts_with('…') && preview.ends_with("归档乙") && preview.len() < target.len());
        });
        cx.simulate_keystrokes("down f2 tab");
        cx.run_until_parked();
        modal.read_with(cx, |m, cx| {
            assert_eq!(m.editing_id, Some(second));
            assert_eq!(m.abbr_field.read(cx).text(), target);
        });
        cx.simulate_keystrokes("escape enter");
        cx.run_until_parked();
        assert_eq!(events.borrow().as_slice(), &[TemplatesEvent::Jump(second)]);
        session.read_with(cx, |s, _| assert_eq!(s.template_entry(second).unwrap().abbr, target));
    }

    #[gpui::test]
    fn template_filter_keeps_deep_source_hits_and_identity_after_rename(cx: &mut TestAppContext) {
        let mut tree = Tree::new();
        let root = tree.create_at(ROOT, 0, "冬季计划");
        let shelf = tree.create_at(root, 0, "橘灯书屋");
        let parent = tree.create_at(shelf, 0, "周三校读");
        let source = format!("{}帆影", "雨落在檐下".repeat(100));
        let leaf = tree.create_at(parent, 0, &source);
        let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
        session.update(cx, |s, cx| {
            s.toggle_template(leaf, cx);
            s.set_template_meta(leaf, "本周纪要", "weekly", cx);
        });
        let (modal, cx) = cx.add_window_view(|window, cx| TemplatesModal::new(session.clone(), None, window, cx));
        modal.update(cx, |m, cx| {
            for query in ["帆影", "橘灯", "冬季", "、WEEKLY", "纪要"] {
                m.set_query(query.into(), cx);
                assert_eq!(m.items.len(), 1);
                assert_eq!(m.items[0].id, leaf);
                assert_eq!(m.items[0].node_label, source);
                assert_eq!(m.items[0].display_title(), "本周纪要");
                let detail = &m.previews[&leaf].source;
                if ["帆影", "橘灯", "冬季"].contains(&query) {
                    assert!(detail.contains(query), "{query}: {detail}");
                }
            }
            m.set_query(String::new(), cx);
            assert!(m.previews.is_empty());
        });
    }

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
