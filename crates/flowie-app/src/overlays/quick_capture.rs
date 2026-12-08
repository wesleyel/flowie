//! Shared Quick Capture editor panel (`Entity<QuickCapturePanel>`): used both as the root view
//! of the desktop frameless floating window (`standalone_window = true`) and inside
//! `OverlayStack` on Web or in-window command invocations (`standalone_window = false`).

use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;

use flowie_core::{NodeId, ROOT};
use flowie_doc::capture::{CaptureOutcome, CaptureTarget};
use gpui::{
    div, point, prelude::*, px, AnyElement, App, BoxShadow, Context, Decorations, Entity, EventEmitter, FocusHandle, Focusable, FontWeight,
    KeyDownEvent, MouseButton, Render, ScrollHandle, Subscription, Window,
};

use crate::components::{Banner, Button, EscapePolicy, HoverRow, Icon, IconButton, Scrim, ScrollArea, Sheet, TextField, TextFieldEvent};
use crate::config::{ConfigEvent, ConfigStore};
use crate::i18n::t;
use crate::platform::{self, Os};
use crate::services::session::{DocumentSession, SessionEvent};
use crate::ui::icons::{MD, SM};
use crate::ui::styled::{h_flex, v_flex, StyledExt};
use crate::ui::theme::{set_active_theme, ActiveTheme, ControlSize, ThemeRegistry};

pub const PANEL_W: f32 = 540.;
pub const PANEL_H: f32 = 256.;
const PICKER_ROW_H: f32 = 30.;

/// In-memory draft shared across Quick Capture open/dismiss cycles so pressing `Esc` or
/// clicking another app preserves unsubmitted thoughts until saved or explicitly cleared.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct QuickCaptureDraft {
    pub body: String,
    pub note: String,
    pub is_todo: bool,
    pub target: CaptureTarget,
}

impl QuickCaptureDraft {
    pub fn has_content(&self) -> bool {
        !self.body.is_empty() || !self.note.is_empty()
    }

    pub fn clear_fields(&mut self) {
        self.body.clear();
        self.note.clear();
        self.is_todo = false;
    }

    pub fn reset_all(&mut self) {
        self.clear_fields();
        self.target = CaptureTarget::TodayJournal;
    }
}

pub type SharedCaptureDraft = Rc<RefCell<QuickCaptureDraft>>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QuickCaptureEvent {
    Saved { outcome: CaptureOutcome, toast: Option<String> },
    SaveAndOpen { outcome: CaptureOutcome, toast: Option<String> },
    OpenMainWindow,
    Dismiss,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DestinationChoice {
    pub target: CaptureTarget,
    pub icon: &'static str,
    pub label: String,
    pub is_starred: bool,
}

pub struct QuickCapturePanel {
    session: Entity<DocumentSession>,
    config: Option<Entity<ConfigStore>>,
    draft: SharedCaptureDraft,
    load_error: Option<String>,
    standalone_window: bool,
    pub bullet_field: Entity<TextField>,
    pub note_field: Entity<TextField>,
    pub is_todo: bool,
    pub target: CaptureTarget,
    pub picker_open: bool,
    pub picker_index: usize,
    pub destinations: Vec<DestinationChoice>,
    picker_scroll: ScrollHandle,
    focus: FocusHandle,
    picker_focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<QuickCaptureEvent> for QuickCapturePanel {}

impl Focusable for QuickCapturePanel {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.active_focus_handle(cx)
    }
}

impl QuickCapturePanel {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        session: Entity<DocumentSession>,
        config: Option<Entity<ConfigStore>>,
        draft: SharedCaptureDraft,
        load_error: Option<String>,
        standalone_window: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        let picker_focus = cx.focus_handle();
        let initial = draft.borrow().clone();
        let weak = cx.weak_entity();

        let bullet_field = cx.new(|cx| {
            let weak_key = weak.clone();
            let weak_tab = weak.clone();
            let weak_edge = weak.clone();
            let mut field = TextField::new(cx)
                .with_id("qc-bullet")
                .with_text(initial.body.clone())
                .with_placeholder_fn(|| t!("quick_capture.placeholder").into())
                .with_placeholder_when_focused(true)
                .with_embedded(true)
                .with_wrap(true)
                .with_rich(true)
                .with_escape_policy(EscapePolicy::Consume)
                .on_tab(move |shift, window, cx| {
                    if !shift {
                        let weak = weak_tab.clone();
                        window.defer(cx, move |window, cx| {
                            let _ = weak.update(cx, |this, cx| this.focus_note(window, cx));
                        });
                    }
                })
                .on_key_intercept(move |ev, window, cx| {
                    weak_key.update(cx, |this, cx| this.intercept_field_key(true, ev, window, cx)).unwrap_or(false)
                });
            field.set_on_vertical_edge(move |down, window, cx| {
                if !down {
                    return false;
                }
                let weak = weak_edge.clone();
                window.defer(cx, move |window, cx| {
                    let _ = weak.update(cx, |this, cx| this.focus_note(window, cx));
                });
                true
            });
            field
        });

        let note_field = cx.new(|cx| {
            let weak_key = weak.clone();
            let weak_tab = weak.clone();
            let weak_edge = weak.clone();
            let mut field = TextField::new(cx)
                .with_id("qc-note")
                .with_text(initial.note.clone())
                .with_placeholder_fn(|| t!("quick_capture.note_placeholder").into())
                .with_placeholder_when_focused(true)
                .with_embedded(true)
                .with_allow_newlines(true)
                .with_escape_policy(EscapePolicy::Consume)
                .on_tab(move |shift, window, cx| {
                    if shift {
                        let weak = weak_tab.clone();
                        window.defer(cx, move |window, cx| {
                            let _ = weak.update(cx, |this, cx| this.focus_bullet(window, cx));
                        });
                    }
                })
                .on_key_intercept(move |ev, window, cx| {
                    weak_key.update(cx, |this, cx| this.intercept_field_key(false, ev, window, cx)).unwrap_or(false)
                });
            field.set_on_vertical_edge(move |down, window, cx| {
                if down {
                    return false;
                }
                let weak = weak_edge.clone();
                window.defer(cx, move |window, cx| {
                    let _ = weak.update(cx, |this, cx| this.focus_bullet(window, cx));
                });
                true
            });
            field
        });

        let mut subs = Vec::new();
        subs.push(cx.subscribe(&bullet_field, |this, _, ev: &TextFieldEvent, cx| match ev {
            TextFieldEvent::Changed(text) => {
                this.draft.borrow_mut().body = text.clone();
                cx.notify();
            }
            TextFieldEvent::Submitted(_) => {
                this.submit(false, cx);
            }
            TextFieldEvent::Escape => {
                this.dismiss(cx);
            }
            TextFieldEvent::Blurred => {}
        }));
        subs.push(cx.subscribe(&note_field, |this, _, ev: &TextFieldEvent, cx| match ev {
            TextFieldEvent::Changed(text) => {
                this.draft.borrow_mut().note = text.clone();
                cx.notify();
            }
            TextFieldEvent::Submitted(_) => {
                this.submit(false, cx);
            }
            TextFieldEvent::Escape => {
                this.dismiss(cx);
            }
            TextFieldEvent::Blurred => {}
        }));
        subs.push(cx.subscribe(&session, |this, _, ev: &SessionEvent, cx| match ev {
            SessionEvent::WorkspaceReset => {
                this.draft.borrow_mut().reset_all();
                this.is_todo = false;
                this.target = CaptureTarget::TodayJournal;
                this.picker_open = false;
                this.bullet_field.update(cx, |f, cx| f.set_text("", false, cx));
                this.note_field.update(cx, |f, cx| f.set_text("", false, cx));
                this.refresh_destinations(cx);
                cx.notify();
            }
            SessionEvent::TreeChanged { .. } | SessionEvent::HistoryApplied { .. } | SessionEvent::DisplayPrefChanged => {
                this.refresh_destinations(cx);
                cx.notify();
            }
            _ => {}
        }));
        if let Some(cfg_entity) = &config {
            subs.push(cx.subscribe(cfg_entity, |this, _, _: &ConfigEvent, cx| {
                this.refresh_destinations(cx);
                cx.notify();
            }));
        }
        subs.push(cx.observe_window_appearance(window, |_, _, cx| {
            cx.notify();
        }));

        let mut panel = Self {
            session,
            config,
            draft,
            load_error,
            standalone_window,
            bullet_field,
            note_field,
            is_todo: initial.is_todo,
            target: initial.target,
            picker_open: false,
            picker_index: 0,
            destinations: Vec::new(),
            picker_scroll: ScrollHandle::new(),
            focus,
            picker_focus,
            _subscriptions: subs,
        };
        panel.refresh_destinations(cx);
        panel.focus_initial(window, cx);
        panel
    }

    pub fn active_focus_handle(&self, cx: &App) -> FocusHandle {
        if self.load_error.is_some() {
            self.focus.clone()
        } else if self.picker_open {
            self.picker_focus.clone()
        } else {
            self.bullet_field.read(cx).focus_handle().clone()
        }
    }

    pub fn focus_initial(&self, window: &mut Window, cx: &mut App) {
        let handle = self.active_focus_handle(cx);
        window.focus(&handle, cx);
    }

    pub fn focus_bullet(&self, window: &mut Window, cx: &mut App) {
        let handle = self.bullet_field.read(cx).focus_handle().clone();
        window.focus(&handle, cx);
    }

    pub fn focus_note(&self, window: &mut Window, cx: &mut App) {
        let handle = self.note_field.read(cx).focus_handle().clone();
        window.focus(&handle, cx);
    }

    pub fn refresh_destinations(&mut self, cx: &App) {
        let sess = self.session.read(cx);
        let mut list = vec![
            DestinationChoice {
                target: CaptureTarget::TodayJournal,
                icon: "calendar",
                label: t!("quick_capture.today").to_string(),
                is_starred: false,
            },
            DestinationChoice {
                target: CaptureTarget::Parent(ROOT),
                icon: "house",
                label: t!("quick_capture.home").to_string(),
                is_starred: false,
            },
        ];
        let mut seen: HashSet<NodeId> = HashSet::from([ROOT]);
        for raw_id in sess.ws.tree.starred() {
            let src = sess.ws.tree.source(raw_id);
            if sess.ws.tree.contains(src) && seen.insert(src) {
                list.push(DestinationChoice {
                    target: CaptureTarget::Parent(src),
                    icon: "star",
                    label: sess.node_label(src),
                    is_starred: true,
                });
            }
        }
        if let CaptureTarget::Parent(id) = self.target {
            if id != ROOT && !sess.ws.tree.contains(sess.ws.tree.source(id)) {
                self.target = CaptureTarget::TodayJournal;
                self.draft.borrow_mut().target = CaptureTarget::TodayJournal;
            }
        }
        self.destinations = list;
        if let Some(pos) = self.destinations.iter().position(|d| d.target == self.target) {
            self.picker_index = pos;
        } else {
            self.picker_index = 0;
        }
    }

    pub fn current_destination_display(&self, cx: &App) -> (&'static str, String) {
        if let Some(found) = self.destinations.iter().find(|d| d.target == self.target) {
            return (found.icon, found.label.clone());
        }
        match self.target {
            CaptureTarget::TodayJournal => ("calendar", t!("quick_capture.today").to_string()),
            CaptureTarget::Parent(ROOT) => ("house", t!("quick_capture.home").to_string()),
            CaptureTarget::Parent(id) => {
                let s = self.session.read(cx);
                let src = s.ws.tree.source(id);
                if s.ws.tree.contains(src) {
                    ("file-text", s.node_label(src))
                } else {
                    ("calendar", t!("quick_capture.today").to_string())
                }
            }
        }
    }

    pub fn toggle_todo(&mut self, cx: &mut Context<Self>) {
        if self.load_error.is_some() {
            return;
        }
        self.is_todo = !self.is_todo;
        self.draft.borrow_mut().is_todo = self.is_todo;
        cx.notify();
    }

    pub fn set_target(&mut self, target: CaptureTarget, cx: &mut Context<Self>) {
        self.target = target;
        self.draft.borrow_mut().target = target;
        self.picker_open = false;
        if let Some(pos) = self.destinations.iter().position(|d| d.target == target) {
            self.picker_index = pos;
        }
        cx.notify();
    }

    pub fn toggle_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.load_error.is_some() {
            return;
        }
        self.refresh_destinations(cx);
        self.picker_open = !self.picker_open;
        if self.picker_open {
            if let Some(pos) = self.destinations.iter().position(|d| d.target == self.target) {
                self.picker_index = pos;
            }
            window.focus(&self.picker_focus, cx);
        } else {
            self.focus_bullet(window, cx);
        }
        cx.notify();
    }

    pub fn clear_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.load_error.is_some() {
            return;
        }
        self.draft.borrow_mut().clear_fields();
        self.is_todo = false;
        self.picker_open = false;
        self.bullet_field.update(cx, |f, cx| f.set_text("", false, cx));
        self.note_field.update(cx, |f, cx| f.set_text("", false, cx));
        self.focus_bullet(window, cx);
        cx.notify();
    }

    pub fn dismiss(&mut self, cx: &mut Context<Self>) {
        if self.picker_open {
            self.picker_open = false;
            cx.notify();
            return;
        }
        cx.emit(QuickCaptureEvent::Dismiss);
    }

    pub fn can_save(&self, cx: &App) -> bool {
        self.load_error.is_none() && !self.bullet_field.read(cx).text().trim().is_empty()
    }

    pub fn submit(&mut self, open_after: bool, cx: &mut Context<Self>) -> bool {
        if self.load_error.is_some() {
            return false;
        }
        if self.bullet_field.read(cx).is_composing() || self.note_field.read(cx).is_composing() {
            return false;
        }
        let body = self.bullet_field.read(cx).text().to_string();
        if body.trim().is_empty() {
            return false;
        }
        let note = self.note_field.read(cx).text().to_string();
        let force_todo = self.is_todo;

        let mut target = self.target;
        let mut fallback_toast = None;
        if let CaptureTarget::Parent(id) = target {
            let exists = {
                let s = self.session.read(cx);
                id == ROOT || s.ws.tree.contains(s.ws.tree.source(id))
            };
            if !exists {
                target = CaptureTarget::TodayJournal;
                self.target = CaptureTarget::TodayJournal;
                self.draft.borrow_mut().target = CaptureTarget::TodayJournal;
                fallback_toast = Some(t!("quick_capture.target_missing").to_string());
            }
        }

        let res = self.session.update(cx, |s, cx| s.capture_into(target, &body, Some(&note), force_todo, cx));
        let Ok(Some(outcome)) = res else {
            return false;
        };

        self.draft.borrow_mut().clear_fields();
        self.is_todo = false;
        self.picker_open = false;
        self.bullet_field.update(cx, |f, cx| f.set_text("", false, cx));
        self.note_field.update(cx, |f, cx| f.set_text("", false, cx));
        if open_after {
            cx.emit(QuickCaptureEvent::SaveAndOpen { outcome, toast: fallback_toast });
        } else {
            cx.emit(QuickCaptureEvent::Saved { outcome, toast: fallback_toast });
        }
        cx.notify();
        true
    }

    fn handle_global_panel_shortcut(&mut self, ev: &KeyDownEvent, defer: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let ks = &ev.keystroke;
        let primary = if platform::is_mac_like() {
            ks.modifiers.platform && !ks.modifiers.control
        } else {
            ks.modifiers.control && !ks.modifiers.platform
        };
        if !primary || ks.modifiers.alt {
            return false;
        }
        let weak = cx.weak_entity();
        match ks.key.as_str() {
            "enter" => {
                let open_after = ks.modifiers.shift;
                if defer {
                    window.defer(cx, move |_, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.submit(open_after, cx);
                        });
                    });
                } else {
                    self.submit(open_after, cx);
                }
                true
            }
            "t" if !ks.modifiers.shift => {
                self.toggle_todo(cx);
                true
            }
            "l" if !ks.modifiers.shift => {
                if defer {
                    window.defer(cx, move |window, cx| {
                        let _ = weak.update(cx, |this, cx| this.toggle_picker(window, cx));
                    });
                } else {
                    self.toggle_picker(window, cx);
                }
                true
            }
            "backspace" if !ks.modifiers.shift => {
                if defer {
                    window.defer(cx, move |window, cx| {
                        let _ = weak.update(cx, |this, cx| this.clear_draft(window, cx));
                    });
                } else {
                    self.clear_draft(window, cx);
                }
                true
            }
            _ => false,
        }
    }

    fn intercept_field_key(&mut self, is_bullet: bool, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.handle_global_panel_shortcut(ev, true, window, cx) {
            return true;
        }
        if self.picker_open {
            return self.handle_picker_key(ev, true, window, cx);
        }
        let ks = &ev.keystroke;
        let no_primary = !ks.modifiers.platform && !ks.modifiers.control;
        if is_bullet && no_primary && ks.modifiers.alt && !ks.modifiers.shift && ks.key == "enter" {
            let weak = cx.weak_entity();
            window.defer(cx, move |window, cx| {
                let _ = weak.update(cx, |this, cx| this.focus_note(window, cx));
            });
            return true;
        }
        false
    }

    fn handle_picker_key(&mut self, ev: &KeyDownEvent, defer: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.handle_global_panel_shortcut(ev, defer, window, cx) {
            return true;
        }
        let ks = &ev.keystroke;
        if ks.modifiers.platform || ks.modifiers.control || ks.modifiers.alt {
            return false;
        }
        let len = self.destinations.len();
        let weak = cx.weak_entity();
        match ks.key.as_str() {
            "escape" => {
                if defer {
                    window.defer(cx, move |window, cx| {
                        let _ = weak.update(cx, |this, cx| {
                            this.picker_open = false;
                            this.focus_bullet(window, cx);
                            cx.notify();
                        });
                    });
                } else {
                    self.picker_open = false;
                    self.focus_bullet(window, cx);
                    cx.notify();
                }
                true
            }
            "up" => {
                if len > 0 {
                    self.picker_index = if self.picker_index == 0 { len - 1 } else { self.picker_index - 1 };
                    self.picker_scroll.scroll_to_item(self.picker_index);
                    cx.notify();
                }
                true
            }
            "down" => {
                if len > 0 {
                    self.picker_index = (self.picker_index + 1) % len;
                    self.picker_scroll.scroll_to_item(self.picker_index);
                    cx.notify();
                }
                true
            }
            "tab" => {
                if len > 0 {
                    self.picker_index = if ks.modifiers.shift {
                        if self.picker_index == 0 {
                            len - 1
                        } else {
                            self.picker_index - 1
                        }
                    } else {
                        (self.picker_index + 1) % len
                    };
                    self.picker_scroll.scroll_to_item(self.picker_index);
                    cx.notify();
                }
                true
            }
            "enter" => {
                if let Some(choice) = self.destinations.get(self.picker_index).cloned() {
                    if defer {
                        window.defer(cx, move |window, cx| {
                            let _ = weak.update(cx, |this, cx| {
                                this.set_target(choice.target, cx);
                                this.focus_bullet(window, cx);
                            });
                        });
                    } else {
                        self.set_target(choice.target, cx);
                        self.focus_bullet(window, cx);
                    }
                }
                true
            }
            _ => false,
        }
    }

    fn render_destination_picker(&self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let k = theme.ui_scale;
        let has_starred = self.destinations.iter().any(|d| d.is_starred);
        let mut saw_starred_header = false;
        let mut rows: Vec<AnyElement> = Vec::with_capacity(self.destinations.len() + usize::from(has_starred));

        for (idx, choice) in self.destinations.iter().enumerate() {
            if choice.is_starred && !saw_starred_header {
                saw_starred_header = true;
                rows.push(
                    div()
                        .px(px(10. * k))
                        .pt(px(6. * k))
                        .pb(px(2. * k))
                        .text_size(theme.font_size.xs)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.colors.faint)
                        .child(t!("quick_capture.starred_section"))
                        .into_any_element(),
                );
            }
            let selected = idx == self.picker_index;
            let active = choice.target == self.target;
            let target = choice.target;
            rows.push(
                HoverRow::new(("qc-dest-row", idx))
                    .h_flex()
                    .h(px((PICKER_ROW_H * k).round()))
                    .px(px(10. * k))
                    .mx(px(4. * k))
                    .gap_2()
                    .rounded(theme.radius.sm)
                    .when(selected, |d| d.bg(theme.colors.row_selected))
                    .child(Icon::new(choice.icon).size(SM).color(if active { theme.colors.accent } else { theme.colors.muted }))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate_line()
                            .text_size(theme.font_size.sub)
                            .text_color(theme.colors.text)
                            .when(active, |d| d.font_weight(FontWeight::MEDIUM))
                            .child(choice.label.clone()),
                    )
                    .when(active, |d| d.child(Icon::new("check").size(SM).color(theme.colors.accent)))
                    .on_left_mouse_down(|_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.set_target(target, cx);
                        this.focus_bullet(window, cx);
                    }))
                    .into_any_element(),
            );
        }

        let list = v_flex()
            .id("qc-picker-scroll")
            .max_h(px((150. * k).round()))
            .py(px(4. * k))
            .overflow_y_scroll()
            .track_scroll(&self.picker_scroll)
            .children(rows);

        div()
            .id("qc-destination-picker")
            .track_focus(&self.picker_focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                if this.handle_picker_key(ev, false, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .mx(px(14. * k))
            .mb(px(6. * k))
            .rounded(theme.radius.md)
            .bg(theme.colors.elevated)
            .border_1()
            .border_color(theme.colors.border)
            .child(ScrollArea::new("qc-picker-bar", &self.picker_scroll, list))
            .into_any_element()
    }

    fn render_card(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let k = theme.ui_scale;
        let (dest_icon, dest_label) = self.current_destination_display(cx);
        let has_draft = self.draft.borrow().has_content()
            || !self.bullet_field.read(cx).text().is_empty()
            || !self.note_field.read(cx).text().is_empty();
        let can_save = self.can_save(cx);
        let is_todo = self.is_todo;
        let picker_open = self.picker_open;
        let standalone = self.standalone_window;

        let header = h_flex()
            .id("qc-header")
            .flex_none()
            .justify_between()
            .px(px(14. * k))
            .py(px(10. * k))
            .gap_2()
            .divider_b(&theme)
            .when(standalone, |d| {
                d.on_mouse_down(MouseButton::Left, |_, window, _| {
                    window.start_window_move();
                })
            })
            .child(
                h_flex().gap_2().min_w_0().child(Icon::new("notebook-pen").size(MD).color(theme.colors.accent)).child(
                    div()
                        .text_size(theme.font_size.sub)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(theme.colors.text)
                        .child(t!("quick_capture.title")),
                ),
            )
            .child(
                h_flex()
                    .gap(px(6. * k))
                    .when(self.load_error.is_none(), |d| {
                        d.child(
                            h_flex()
                                .id("qc-target-pill")
                                .h(px((24. * k).round()))
                                .px(px(8. * k))
                                .gap(px(5. * k))
                                .max_w(px(210. * k))
                                .rounded(theme.radius.sm)
                                .cursor_pointer()
                                .border_1()
                                .border_color(if picker_open { theme.colors.accent } else { theme.colors.border })
                                .bg(if picker_open { theme.colors.accent.opacity(0.12) } else { theme.colors.elevated })
                                .hover(|s| s.bg(theme.colors.hover))
                                .child(Icon::new(dest_icon).size(SM).color(theme.colors.accent))
                                .child(
                                    div()
                                        .min_w_0()
                                        .truncate_line()
                                        .text_size(theme.font_size.xs)
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(theme.colors.text)
                                        .child(dest_label),
                                )
                                .child(Icon::new("chevron-down").size(SM).color(theme.colors.muted))
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(cx.listener(|this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.toggle_picker(window, cx);
                                })),
                        )
                        .child(
                            h_flex()
                                .id("qc-todo-pill")
                                .h(px((24. * k).round()))
                                .px(px(8. * k))
                                .gap(px(5. * k))
                                .rounded(theme.radius.sm)
                                .cursor_pointer()
                                .border_1()
                                .border_color(if is_todo { theme.colors.accent } else { theme.colors.border })
                                .bg(if is_todo { theme.colors.accent.opacity(0.14) } else { theme.colors.elevated })
                                .hover(|s| s.bg(if is_todo { theme.colors.accent.opacity(0.2) } else { theme.colors.hover }))
                                .child(Icon::new(if is_todo { "square-check-big" } else { "square" }).size(SM).color(if is_todo {
                                    theme.colors.accent
                                } else {
                                    theme.colors.muted
                                }))
                                .child(
                                    div()
                                        .text_size(theme.font_size.xs)
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(if is_todo { theme.colors.accent } else { theme.colors.muted })
                                        .child(t!("quick_capture.todo")),
                                )
                                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                                .on_click(cx.listener(|this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.toggle_todo(cx);
                                    if !this.picker_open {
                                        this.focus_bullet(window, cx);
                                    }
                                })),
                        )
                        .when(has_draft, |d| {
                            d.child(
                                IconButton::new("qc-clear-draft", "circle-x")
                                    .color(theme.colors.muted)
                                    .control_size(ControlSize::Small)
                                    .on_left_mouse_down(|_, _, cx| cx.stop_propagation())
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.clear_draft(window, cx);
                                    })),
                            )
                        })
                    })
                    .when(!standalone, |d| {
                        d.child(
                            IconButton::new("qc-close", "x")
                                .color(theme.colors.muted)
                                .control_size(ControlSize::Small)
                                .on_click(cx.listener(|this, _, _, cx| this.dismiss(cx))),
                        )
                    }),
            );

        if let Some(err) = self.load_error.clone() {
            return Sheet::new("quick-capture-sheet")
                .when(!standalone, |s| s.w(px((PANEL_W * k).round())))
                .when(standalone, |s| s.size_full())
                .track_focus(&self.focus)
                .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| {
                    if ev.keystroke.key == "escape" {
                        this.dismiss(cx);
                        cx.stop_propagation();
                    }
                }))
                .child(header)
                .child(Banner::danger(err))
                .child(h_flex().flex_1().justify_end().items_end().px(px(14. * k)).py(px(12. * k)).child(
                    Button::primary("qc-open-flowie", t!("quick_capture.open_flowie")).on_click(cx.listener(|_, _, _, cx| {
                        cx.emit(QuickCaptureEvent::OpenMainWindow);
                    })),
                ))
                .into_any_element();
        }

        let marker = div()
            .id("qc-leading-marker")
            .flex_none()
            .mt(px(3. * k))
            .size(px(18. * k))
            .flex()
            .items_center()
            .justify_center()
            .rounded(theme.radius.sm)
            .cursor_pointer()
            .hover(|s| s.bg(theme.colors.hover))
            .child(if is_todo {
                Icon::new("square").size(MD).color(theme.colors.accent).into_any_element()
            } else {
                div().size(px(6. * k)).rounded_full().bg(theme.colors.muted).into_any_element()
            })
            .on_click(cx.listener(|this, _, window, cx| {
                cx.stop_propagation();
                this.toggle_todo(cx);
                this.focus_bullet(window, cx);
            }));

        let editor_area = v_flex()
            .id("qc-editor-body")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(px(14. * k))
            .py(px(12. * k))
            .gap(px(8. * k))
            .child(
                h_flex().items_start().gap(px(8. * k)).child(marker).child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_size(theme.font_size.heading)
                        .line_height(px((22. * k).round()))
                        .text_color(theme.colors.text)
                        .child(self.bullet_field.clone()),
                ),
            )
            .child(
                div()
                    .pl(px(26. * k))
                    .w_full()
                    .min_h(px((38. * k).round()))
                    .text_size(theme.font_size.sub)
                    .line_height(px((19. * k).round()))
                    .text_color(theme.colors.muted)
                    .cursor_text()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            this.focus_note(window, cx);
                        }),
                    )
                    .child(self.note_field.clone()),
            );

        let open_stroke = if platform::is_mac_like() { "cmd-shift-enter" } else { "ctrl-shift-enter" };
        let clear_stroke = if platform::is_mac_like() { "cmd-backspace" } else { "ctrl-backspace" };
        let hint_text = if has_draft {
            t!(
                "quick_capture.hint_draft",
                save = platform::key_text("enter"),
                open = platform::key_text(open_stroke),
                clear = platform::key_text(clear_stroke)
            )
        } else {
            t!("quick_capture.hint", save = platform::key_text("enter"), open = platform::key_text(open_stroke))
        };

        let footer = h_flex()
            .flex_none()
            .justify_between()
            .px(px(14. * k))
            .py(px(9. * k))
            .gap_2()
            .divider_t(&theme)
            .bg(theme.colors.elevated.opacity(0.55))
            .child(div().flex_1().min_w_0().truncate_line().text_size(theme.font_size.xs).text_color(theme.colors.faint).child(hint_text))
            .child(
                h_flex()
                    .flex_none()
                    .gap(px(6. * k))
                    .child(
                        Button::secondary("qc-save-open", t!("quick_capture.save_and_open"))
                            .control_size(ControlSize::Small)
                            .disabled(!can_save)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.submit(true, cx);
                            })),
                    )
                    .child(
                        Button::primary("qc-save", t!("quick_capture.save")).control_size(ControlSize::Small).disabled(!can_save).on_click(
                            cx.listener(|this, _, _, cx| {
                                this.submit(false, cx);
                            }),
                        ),
                    ),
            );

        let _ = window;
        let mut sheet = Sheet::new("quick-capture-sheet")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                if this.handle_global_panel_shortcut(ev, false, window, cx) {
                    cx.stop_propagation();
                    return;
                }
                if ev.keystroke.key == "escape" {
                    this.dismiss(cx);
                    cx.stop_propagation();
                }
            }))
            .child(header);
        if picker_open {
            sheet = sheet.child(self.render_destination_picker(cx));
        }
        sheet = sheet.child(editor_area).child(footer);

        if standalone {
            sheet.size_full().shadow(Vec::new()).into_any_element()
        } else {
            sheet.w(px((PANEL_W * k).round())).max_h(px((360. * k).round())).into_any_element()
        }
    }
}

impl Render for QuickCapturePanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.standalone_window {
            if let Some(cfg_entity) = &self.config {
                let cfg = cfg_entity.read(cx).config();
                let resolved = ThemeRegistry::global(cx).resolve(&cfg.theme_options(window.appearance()));
                set_active_theme(resolved, cx);
            }
        }
        let theme = cx.theme();
        let k = theme.ui_scale;
        let card = self.render_card(window, cx);

        if self.standalone_window {
            if platform::OS == Os::Linux && matches!(window.window_decorations(), Decorations::Client { .. }) {
                const INSET: f32 = 10.;
                window.set_client_inset(px(INSET));
                let shadow = BoxShadow {
                    color: gpui::black().opacity(0.28),
                    offset: point(px(0.), px(3.)),
                    blur_radius: px(INSET - 2.),
                    spread_radius: px(0.),
                    inset: false,
                };
                return div()
                    .key_context("Modal")
                    .size_full()
                    .p(px(INSET))
                    .child(div().size_full().rounded(theme.radius.lg).shadow(vec![shadow]).overflow_hidden().child(card))
                    .into_any_element();
            }
            return div().key_context("Modal").size_full().rounded(theme.radius.lg).overflow_hidden().child(card).into_any_element();
        }

        Scrim::new()
            .items_start()
            .pt(px((72. * k).round()))
            .on_left_mouse_down(cx.listener(|this, _, _, cx| this.dismiss(cx)))
            .child(div().key_context("Modal").child(card))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::rc::Rc;

    use flowie_core::{BlockKind, Tree, ROOT};
    use flowie_doc::capture::CaptureTarget;
    use flowie_doc::Workspace;
    use gpui::{EntityInputHandler as _, TestAppContext};

    use super::*;
    use crate::services::session::DocumentSession;

    #[gpui::test]
    fn quick_capture_preserves_draft_on_escape_and_clears_on_save(cx: &mut TestAppContext) {
        let mut tree = Tree::new();
        let project = tree.create_at(ROOT, 0, "Project Alpha");
        tree.set_star(project, "a".into());
        tree.take_journal();
        let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
        let draft: SharedCaptureDraft = Rc::new(RefCell::new(QuickCaptureDraft::default()));

        let events = Rc::new(RefCell::new(Vec::new()));
        let draft_open1 = draft.clone();
        let sess1 = session.clone();
        let (panel, cx) = cx.add_window_view(move |window, cx| QuickCapturePanel::new(sess1, None, draft_open1, None, false, window, cx));
        let ev1 = events.clone();
        let _sub = cx.update(|_, cx| cx.subscribe(&panel, move |_, e: &QuickCaptureEvent, _| ev1.borrow_mut().push(e.clone())));

        // Type bullet + note, toggle todo, pick starred Project Alpha, then dismiss with Esc.
        cx.update(|window, cx| {
            panel.update(cx, |p, cx| {
                p.bullet_field.update(cx, |f, cx| f.replace_text_in_range(None, "Ship global hotkey #launch", window, cx));
                p.note_field.update(cx, |f, cx| f.replace_text_in_range(None, "Verify macOS & Windows\nNo Cargo.lock churn", window, cx));
                p.toggle_todo(cx);
                p.set_target(CaptureTarget::Parent(project), cx);
                p.dismiss(cx);
            });
        });
        assert_eq!(events.borrow().as_slice(), &[QuickCaptureEvent::Dismiss]);
        assert_eq!(draft.borrow().body, "Ship global hotkey #launch");
        assert!(draft.borrow().is_todo);
        assert_eq!(draft.borrow().target, CaptureTarget::Parent(project));

        // Re-open with the shared draft: fields restore, and Save commits into Project Alpha & clears fields.
        let draft_open2 = draft.clone();
        let sess2 = session.clone();
        let panel2 = cx.update(|window, cx| cx.new(|cx| QuickCapturePanel::new(sess2, None, draft_open2, None, true, window, cx)));
        let events2 = Rc::new(RefCell::new(Vec::new()));
        let ev2 = events2.clone();
        let _sub2 = cx.update(|_, cx| cx.subscribe(&panel2, move |_, e: &QuickCaptureEvent, _| ev2.borrow_mut().push(e.clone())));

        panel2.update(cx, |p, cx| {
            assert_eq!(p.bullet_field.read(cx).text(), "Ship global hotkey #launch");
            assert_eq!(p.note_field.read(cx).text(), "Verify macOS & Windows\nNo Cargo.lock churn");
            assert!(p.is_todo);
            assert!(p.submit(false, cx));
        });
        assert!(draft.borrow().body.is_empty());
        assert!(draft.borrow().note.is_empty());
        assert!(!draft.borrow().is_todo);
        assert_eq!(draft.borrow().target, CaptureTarget::Parent(project), "destination sticks across consecutive captures");

        session.read_with(cx, |s, _| {
            let kids = s.ws.tree.children(project);
            assert_eq!(kids.len(), 1);
            let node = s.ws.tree.node(kids[0]);
            assert_eq!(node.text, "Ship global hotkey #launch");
            assert_eq!(node.note, "Verify macOS & Windows\nNo Cargo.lock churn");
            assert_eq!(node.kind, BlockKind::Todo);
        });
        assert!(matches!(events2.borrow().as_slice(), [QuickCaptureEvent::Saved { toast: None, .. }]));
    }

    #[gpui::test]
    fn deleted_destination_falls_back_to_today_journal_and_load_error_blocks_writes(cx: &mut TestAppContext) {
        let mut tree = Tree::new();
        let temp_page = tree.create_at(ROOT, 0, "Ephemeral");
        tree.set_star(temp_page, "a".into());
        tree.take_journal();
        let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
        let draft: SharedCaptureDraft = Rc::new(RefCell::new(QuickCaptureDraft {
            body: "Fallback test".into(),
            note: String::new(),
            is_todo: false,
            target: CaptureTarget::Parent(temp_page),
        }));

        let draft1 = draft.clone();
        let sess1 = session.clone();
        let (panel, cx) = cx.add_window_view(move |window, cx| QuickCapturePanel::new(sess1, None, draft1, None, false, window, cx));
        let events = Rc::new(RefCell::new(Vec::new()));
        let ev_sub = events.clone();
        let _sub = cx.update(|_, cx| cx.subscribe(&panel, move |_, e: &QuickCaptureEvent, _| ev_sub.borrow_mut().push(e.clone())));

        // Delete `temp_page` behind the panel's back before submitting.
        session.update(cx, |s, cx| {
            let _ = s.transact(
                None,
                |_| None,
                false,
                false,
                cx,
                |ws| {
                    ws.tree.trash(temp_page);
                    Ok(())
                },
            );
        });
        // Even if target was set right before deletion, submitting safely falls back to Today's Journal.
        panel.update(cx, |p, cx| {
            p.target = CaptureTarget::Parent(temp_page);
            assert!(p.submit(true, cx));
        });
        assert!(matches!(events.borrow().as_slice(), [QuickCaptureEvent::SaveAndOpen { toast: Some(_), .. }]));

        // Read-only `load_error` mode refuses all writes.
        let ro_draft: SharedCaptureDraft = Rc::new(RefCell::new(QuickCaptureDraft { body: "Must not write".into(), ..Default::default() }));
        let sess2 = session.clone();
        let ro_panel =
            cx.update(|window, cx| cx.new(|cx| QuickCapturePanel::new(sess2, None, ro_draft, Some("DB locked".into()), true, window, cx)));
        ro_panel.update(cx, |p, cx| {
            assert!(!p.can_save(cx));
            assert!(!p.submit(false, cx));
        });
    }

    #[gpui::test]
    fn quick_capture_field_keystrokes_never_panic_on_reentrancy(cx: &mut TestAppContext) {
        let tree = Tree::new();
        let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
        let draft: SharedCaptureDraft = Rc::new(RefCell::new(QuickCaptureDraft::default()));
        let events = Rc::new(RefCell::new(Vec::new()));
        let sess1 = session.clone();
        let draft1 = draft.clone();
        let (panel, vcx) = cx.add_window_view(move |window, cx| QuickCapturePanel::new(sess1, None, draft1, None, false, window, cx));
        let ev_sub = events.clone();
        let _sub = vcx.update(|_, cx| cx.subscribe(&panel, move |_, e: &QuickCaptureEvent, _| ev_sub.borrow_mut().push(e.clone())));
        vcx.run_until_parked();

        // Down arrow in bullet_field moves focus to note_field; up arrow in note_field returns to bullet_field.
        vcx.simulate_input("First thought");
        vcx.run_until_parked();
        vcx.simulate_keystrokes("down");
        vcx.run_until_parked();
        assert!(vcx.update(|window, cx| panel.read(cx).note_field.read(cx).is_focused(window)));

        vcx.simulate_keystrokes("up");
        vcx.run_until_parked();
        assert!(vcx.update(|window, cx| panel.read(cx).bullet_field.read(cx).is_focused(window)));

        // Alt-Enter moves focus to note_field, Shift-Tab returns to bullet_field.
        vcx.simulate_keystrokes("alt-enter");
        vcx.run_until_parked();
        assert!(vcx.update(|window, cx| panel.read(cx).note_field.read(cx).is_focused(window)));

        vcx.simulate_keystrokes("shift-tab");
        vcx.run_until_parked();
        assert!(vcx.update(|window, cx| panel.read(cx).bullet_field.read(cx).is_focused(window)));

        // Primary+L opens picker, Escape returns focus to bullet_field.
        let toggle_picker = if platform::is_mac_like() { "cmd-l" } else { "ctrl-l" };
        vcx.simulate_keystrokes(toggle_picker);
        vcx.run_until_parked();
        assert!(panel.read_with(vcx, |p, _| p.picker_open));
        vcx.simulate_keystrokes("escape");
        vcx.run_until_parked();
        assert!(!panel.read_with(vcx, |p, _| p.picker_open));
        assert!(vcx.update(|window, cx| panel.read(cx).bullet_field.read(cx).is_focused(window)));

        // Primary+Backspace clears draft while bullet_field is focused.
        let clear_draft = if platform::is_mac_like() { "cmd-backspace" } else { "ctrl-backspace" };
        vcx.simulate_keystrokes(clear_draft);
        vcx.run_until_parked();
        assert_eq!(panel.read_with(vcx, |p, cx| p.bullet_field.read(cx).text().to_string()), "");

        // Type again and submit via Primary+Enter while bullet_field is focused.
        vcx.simulate_input("Captured cleanly");
        vcx.run_until_parked();
        let submit_key = if platform::is_mac_like() { "cmd-enter" } else { "ctrl-enter" };
        vcx.simulate_keystrokes(submit_key);
        vcx.run_until_parked();
        assert!(matches!(events.borrow().as_slice(), [QuickCaptureEvent::Saved { .. }]));
        assert_eq!(panel.read_with(vcx, |p, cx| p.bullet_field.read(cx).text().to_string()), "");
    }
}
