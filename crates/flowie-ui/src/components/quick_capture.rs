//! Display-only Quick Capture chrome: responsive [`CaptureLayout`], floating
//! overlay and standalone window sheet frames, header, [`DraftTip`] tooltips,
//! footer strip, and [`DestinationPicker`]. Hosts own scratch sessions, drafts,
//! embedded outline editing, and command/macro execution.

use std::rc::Rc;

use gpui::{
    deferred, div, point, prelude::*, px, AnyElement, App, BoxShadow, Context, Decorations, Div, FocusHandle, KeyDownEvent, MouseButton,
    Pixels, Render, ScrollHandle, SharedString, Size, Window,
};

use super::outline::{outline_marker_width, OUTLINE_MARKER_GAP, PAD_X};
use super::{Banner, Button, Icon, IconButton, Overline, PaperRow, Scrim, ScrollArea, Sheet};
use crate::platform::{self, Os};
use crate::ui::anim::{apply_enter_motion, MotionAxis, MotionFrame};
use crate::ui::icons::SM;
use crate::ui::styled::{h_flex, v_flex, StyledExt, Surface};
use crate::ui::theme::{ActiveTheme, ContentMetrics, ControlSize};

pub const PANEL_W: f32 = 540.;
pub const PANEL_H: f32 = 320.;
const PICKER_ROW_H: f32 = 30.;
const SHADOW_BLUR_RADIUS: f32 = 3.;
const SHADOW_OFFSET_Y: f32 = 2.;

/// Room the standalone window leaves on each side for the shadow the panel draws itself.
/// GPUI reserves three blur radii around the shadow shape.
pub const PANEL_INSET: f32 = SHADOW_BLUR_RADIUS * 3. + SHADOW_OFFSET_Y;

/// Whether the standalone panel draws its own shadow. macOS and server-decorated Linux
/// windows get theirs from the system.
fn draws_own_shadow(window: &Window) -> bool {
    match platform::OS {
        Os::Windows => true,
        Os::Linux => matches!(window.window_decorations(), Decorations::Client { .. }),
        _ => false,
    }
}

/// The part of the standalone window the panel covers, without the room for its shadow.
pub fn standalone_card_size(window: &Window) -> Size<Pixels> {
    let view = window.viewport_size();
    let inset = if draws_own_shadow(window) { px(PANEL_INSET * 2.) } else { px(0.) };
    gpui::size((view.width - inset).max(px(0.)), (view.height - inset).max(px(0.)))
}

/// Typed interaction intent emitted by [`QuickCaptureSheet`] and [`DestinationPicker`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuickCaptureIntent {
    TogglePicker,
    ClosePicker,
    HighlightDestination(usize),
    SelectDestination(usize),
    ClearDraft,
    Save { open_after: bool },
    OpenMainWindow,
    Dismiss,
}

/// Keep the editor at a predictable size on desktop, without assuming the
/// web overlay has the same minimum width as the native floating window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CaptureLayout {
    pub top: Pixels,
    pub width: Pixels,
    pub height: Pixels,
    pub inset: Pixels,
    pub stacked: bool,
    pub show_hint: bool,
    pub picker_width: Pixels,
    pub picker_height: Pixels,
}

impl CaptureLayout {
    pub fn measure(view: Size<Pixels>, k: f32, standalone: bool) -> Self {
        let w = f32::from(view.width);
        let h = f32::from(view.height);
        let edge = if w < 420. { 8. } else { 16. };
        let top = if standalone {
            0.
        } else if h < 420. * k {
            8.
        } else {
            (h / 9.).round().min(96.)
        };
        let width = if standalone { w } else { (w - 2. * edge).max(0.).min((PANEL_W * k).round()) };
        let height = if standalone { h } else { (h - top - 8.).max(0.).min((PANEL_H * k).round()) };
        let stacked = width < 410. * k && height >= 220. * k;
        let inset = ((if width < 410. * k { 9. } else { 14. }) * k).round();
        // Leave the footer available even with the picker open. A short
        // window uses the single-line header and scrolls the destinations.
        let chrome = if stacked { 122. } else { 94. };
        Self {
            top: px(top),
            width: px(width),
            height: px(height),
            inset: px(inset),
            stacked,
            show_hint: width >= 510. * k,
            picker_width: px((width - 2. * inset - 2.).max(0.).min((260. * k).round())),
            picker_height: px((height - chrome * k).clamp(PICKER_ROW_H * k, 164. * k)),
        }
    }

    /// The editor uses the outline's content column, independent of UI zoom.
    /// Measure from the inset used by the header and the action strip.
    pub fn text_lead(self, max_width: Option<f32>, content: &ContentMetrics) -> Pixels {
        let inner = f32::from(self.width) - 2.;
        let margin = max_width.map_or(0., |limit| (inner - limit).max(0.) * 0.5);
        px(margin + PAD_X + outline_marker_width(content) + OUTLINE_MARKER_GAP) - self.inset
    }
}

/// Compact tooltip attached to Quick Capture's keep-draft / clear-draft icon buttons.
pub struct DraftTip(SharedString);

impl DraftTip {
    // Leave the existing hit area and click handlers on the button. A tip
    // for keeping a draft must disappear when Close dismisses the picker.
    pub fn wrap(id: &'static str, label: impl Into<SharedString>, button: IconButton, cx: &App) -> impl IntoElement {
        let label: SharedString = label.into();
        div()
            .id(id)
            .flex_none()
            .size(cx.theme().control.row())
            .tooltip(move |_, cx| {
                let text = label.clone();
                cx.new(|_| Self(text)).into()
            })
            .child(button)
    }
}

impl Render for DraftTip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .px_2()
            .py_1()
            .rounded(theme.radius.sm)
            .border_1()
            .border_color(theme.colors.border)
            .bg(theme.colors.elevated)
            .text_size(theme.font_size.caption)
            .text_color(theme.colors.text)
            .line_height(px(18. * theme.ui_scale))
            .whitespace_nowrap()
            .child(self.0.clone())
    }
}

/// Plain projection of a single row in the Quick Capture destination picker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DestinationRow {
    pub icon: &'static str,
    pub label: SharedString,
    pub detail: Option<SharedString>,
    pub is_starred: bool,
    pub selected: bool,
}

/// Floating destination picker popover anchored below the Quick Capture header.
pub struct DestinationPicker<'a> {
    pub rows: &'a [DestinationRow],
    pub highlighted: usize,
    pub starred_heading: SharedString,
}

impl DestinationPicker<'_> {
    pub fn paint(
        self,
        layout: CaptureLayout,
        focus: &FocusHandle,
        scroll: &ScrollHandle,
        cx: &App,
        on_intent: impl Fn(&QuickCaptureIntent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let theme = cx.theme();
        let k = theme.ui_scale;
        let first_star = self.rows.iter().position(|d| d.is_starred);
        let len = self.rows.len();
        let highlighted = self.highlighted;
        let on_intent = Rc::new(on_intent);
        let starred_heading = self.starred_heading;

        // One direct scroll child per keyboard stop. The section title lives
        // *inside* the first starred choice so it can't offset later indices.
        let rows = self.rows.iter().enumerate().map(|(idx, choice)| {
            let on_click = Rc::clone(&on_intent);
            let active = choice.selected;
            v_flex()
                .flex_none()
                .when(first_star == Some(idx), |group| {
                    group.child(Overline::new(starred_heading.clone()).px(px(9. * k)).pt(px(5. * k)).pb(px(2. * k)))
                })
                .child(
                    PaperRow::new(("qc-dest-row", idx), idx == highlighted)
                        .h(px((PICKER_ROW_H * k).round()))
                        .child(Icon::new(choice.icon).size(SM).color(if active { theme.colors.accent } else { theme.colors.muted }))
                        .child(div().flex_1().truncate_line().text_size(theme.font_size.body).child(choice.label.clone()))
                        .when_some(choice.detail.as_ref().filter(|d| !d.is_empty()), |d, detail| {
                            d.child(
                                div()
                                    .flex_none()
                                    .truncate_line()
                                    .text_size(theme.font_size.caption)
                                    .text_color(theme.colors.muted)
                                    .child(detail.clone()),
                            )
                        })
                        .when(active, |d| d.child(Icon::new("check").size(SM).color(theme.colors.accent)))
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            on_click(&QuickCaptureIntent::SelectDestination(idx), window, cx);
                        }),
                )
        });
        let list = v_flex()
            .id("qc-picker-scroll")
            .max_h(layout.picker_height)
            .p(px(4. * k))
            .overflow_y_scroll()
            .track_scroll(scroll)
            .children(rows);

        let on_key = Rc::clone(&on_intent);
        deferred(
            div()
                .id("qc-destination-picker")
                .occlude()
                .absolute()
                .top(px(4. * k))
                .right(layout.inset)
                .w(layout.picker_width)
                .track_focus(focus)
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_key_down(move |ev: &KeyDownEvent, window, cx| {
                    let ks = &ev.keystroke;
                    if ks.modifiers.platform || ks.modifiers.control || ks.modifiers.alt {
                        return;
                    }
                    match ks.key.as_str() {
                        "escape" => {
                            cx.stop_propagation();
                            on_key(&QuickCaptureIntent::ClosePicker, window, cx);
                        }
                        "up" => {
                            cx.stop_propagation();
                            if len > 0 {
                                let next = if highlighted == 0 { len - 1 } else { highlighted - 1 };
                                on_key(&QuickCaptureIntent::HighlightDestination(next), window, cx);
                            }
                        }
                        "down" => {
                            cx.stop_propagation();
                            if len > 0 {
                                let next = (highlighted + 1) % len;
                                on_key(&QuickCaptureIntent::HighlightDestination(next), window, cx);
                            }
                        }
                        "tab" => {
                            cx.stop_propagation();
                            if len > 0 {
                                let next = if ks.modifiers.shift {
                                    if highlighted == 0 {
                                        len - 1
                                    } else {
                                        highlighted - 1
                                    }
                                } else {
                                    (highlighted + 1) % len
                                };
                                on_key(&QuickCaptureIntent::HighlightDestination(next), window, cx);
                            }
                        }
                        "enter" => {
                            cx.stop_propagation();
                            if highlighted < len {
                                on_key(&QuickCaptureIntent::SelectDestination(highlighted), window, cx);
                            }
                        }
                        _ => {}
                    }
                })
                .surface(&theme, Surface::Overlay)
                .child(ScrollArea::new("qc-picker-bar", scroll, list)),
        )
        .with_priority(3)
        .into_any_element()
    }
}

/// Localized copy used by [`QuickCaptureSheet`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuickCaptureCopy {
    pub title: SharedString,
    pub keep_draft: SharedString,
    pub clear_draft: SharedString,
    pub starred_section: SharedString,
    pub open_flowie: SharedString,
    pub save_and_open: SharedString,
    pub save: SharedString,
    pub hint: SharedString,
}

/// Display-only projection for the Quick Capture floating/standalone sheet chrome.
pub struct QuickCaptureSheet<'a> {
    pub standalone_window: bool,
    pub destination_icon: &'static str,
    pub destination_label: SharedString,
    pub destinations: &'a [DestinationRow],
    pub picker_open: bool,
    pub picker_index: usize,
    pub has_draft: bool,
    pub can_save: bool,
    pub max_content_width: Option<f32>,
    pub load_error: Option<SharedString>,
    pub submit_error: Option<SharedString>,
    pub copy: QuickCaptureCopy,
}

impl QuickCaptureSheet<'_> {
    #[allow(clippy::too_many_arguments)]
    pub fn paint(
        self,
        layout: CaptureLayout,
        editor: Option<AnyElement>,
        focus: &FocusHandle,
        picker_focus: &FocusHandle,
        picker_scroll: &ScrollHandle,
        window: &mut Window,
        cx: &App,
        on_intent: impl Fn(&QuickCaptureIntent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        self.paint_with_key_scope(layout, editor, focus, picker_focus, picker_scroll, window, cx, on_intent, |d| d)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn paint_with_key_scope(
        self,
        layout: CaptureLayout,
        editor: Option<AnyElement>,
        focus: &FocusHandle,
        picker_focus: &FocusHandle,
        picker_scroll: &ScrollHandle,
        window: &mut Window,
        cx: &App,
        on_intent: impl Fn(&QuickCaptureIntent, &mut Window, &mut App) + 'static,
        configure_keys: impl FnOnce(Div) -> Div,
    ) -> AnyElement {
        self.paint_with_key_scope_and_motion(
            layout,
            editor,
            focus,
            picker_focus,
            picker_scroll,
            MotionFrame::SETTLED,
            window,
            cx,
            on_intent,
            configure_keys,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn paint_with_key_scope_and_motion(
        self,
        layout: CaptureLayout,
        editor: Option<AnyElement>,
        focus: &FocusHandle,
        picker_focus: &FocusHandle,
        picker_scroll: &ScrollHandle,
        motion: MotionFrame,
        window: &mut Window,
        cx: &App,
        on_intent: impl Fn(&QuickCaptureIntent, &mut Window, &mut App) + 'static,
        configure_keys: impl FnOnce(Div) -> Div,
    ) -> AnyElement {
        let theme = cx.theme();
        let on_intent: Rc<dyn Fn(&QuickCaptureIntent, &mut Window, &mut App)> = Rc::new(on_intent);
        let standalone = self.standalone_window;
        let card = self.paint_card(layout, editor, focus, picker_focus, picker_scroll, cx, Rc::clone(&on_intent));

        if standalone {
            let own_shadow = draws_own_shadow(window);
            if own_shadow && platform::OS == Os::Linux {
                window.set_client_inset(px(PANEL_INSET));
            }
            // Windows draws no edge around the window (see `hide_popup_border`), and macOS
            // draws its shadow and edge itself.
            let panel = div().size_full().rounded(theme.radius.xl).overflow_hidden().child(card);
            return configure_keys(div())
                .size_full()
                .when(own_shadow, |d| d.p(px(PANEL_INSET)))
                .child(panel.when(own_shadow, |d| {
                    d.shadow(vec![BoxShadow {
                        color: gpui::black().opacity(0.18),
                        offset: point(px(0.), px(SHADOW_OFFSET_Y)),
                        blur_radius: px(SHADOW_BLUR_RADIUS),
                        spread_radius: px(0.),
                        inset: false,
                    }])
                }))
                .into_any_element();
        }

        Scrim::new()
            .motion(motion)
            .items_start()
            .pt(layout.top)
            .on_left_mouse_down(move |_, window, cx| on_intent(&QuickCaptureIntent::Dismiss, window, cx))
            .child(apply_enter_motion(configure_keys(div()).child(card), motion, MotionAxis::YUp))
            .into_any_element()
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_card(
        self,
        layout: CaptureLayout,
        editor: Option<AnyElement>,
        focus: &FocusHandle,
        picker_focus: &FocusHandle,
        picker_scroll: &ScrollHandle,
        cx: &App,
        on_intent: Rc<dyn Fn(&QuickCaptureIntent, &mut Window, &mut App)>,
    ) -> AnyElement {
        let theme = cx.theme();
        let k = theme.ui_scale;
        let text_lead = layout.text_lead(self.max_content_width, &theme.content);
        let standalone = self.standalone_window;
        let picker_open = self.picker_open;
        let has_draft = self.has_draft;
        let can_save = self.can_save;
        let has_load_error = self.load_error.is_some();

        let header = self.paint_header(layout, text_lead, has_load_error, cx, Rc::clone(&on_intent));
        let base_sheet = |sheet: Sheet| {
            let sheet = sheet.v_flex().track_focus(focus);
            if standalone {
                sheet.size_full().shadow(Vec::new())
            } else {
                sheet.w(layout.width).h(layout.height)
            }
        };

        if let Some(err) = self.load_error {
            let on_open = Rc::clone(&on_intent);
            return base_sheet(Sheet::new("quick-capture-sheet"))
                .child(header)
                .child(div().relative().flex_1().min_h_0().w_full().overflow_hidden().child(Banner::danger(err)))
                .child(
                    h_flex().flex_none().justify_end().items_end().px(px(14. * k)).py(px(12. * k)).child(
                        Button::primary("qc-open-flowie", self.copy.open_flowie)
                            .on_click(move |_, window, cx| on_open(&QuickCaptureIntent::OpenMainWindow, window, cx)),
                    ),
                )
                .into_any_element();
        }

        let on_body = Rc::clone(&on_intent);
        let mut body = div()
            .id("qc-editor-body")
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                if picker_open {
                    on_body(&QuickCaptureIntent::ClosePicker, window, cx);
                }
            })
            .when_some(editor, |d, el| d.child(div().size_full().child(el)));

        if picker_open {
            let on_picker = Rc::clone(&on_intent);
            body = body.child(
                DestinationPicker { rows: self.destinations, highlighted: self.picker_index, starred_heading: self.copy.starred_section }
                    .paint(layout, picker_focus, picker_scroll, cx, move |intent, window, cx| on_picker(intent, window, cx)),
            );
        }

        let error_banner = self.submit_error.map(|err| div().flex_none().child(Banner::danger(err)));

        // Reserve the eraser's gutter before typing, so the shortcuts don't
        // jump sideways when the first character creates a draft.
        let lead = text_lead.max(theme.control.row() + px(2.));
        let clear_label = self.copy.clear_draft;
        let hint_text = self.copy.hint;
        let on_clear = Rc::clone(&on_intent);
        let hints = h_flex()
            .min_w_0()
            .flex_1()
            .when(has_draft, |d| {
                let clear = IconButton::tool("qc-clear-draft", "eraser")
                    .color(theme.colors.muted)
                    .on_left_mouse_down(|_, _, cx| cx.stop_propagation())
                    .on_click(move |_, window, cx| {
                        cx.stop_propagation();
                        on_clear(&QuickCaptureIntent::ClearDraft, window, cx);
                    });
                d.child(DraftTip::wrap("qc-clear-tip", clear_label, clear, cx))
            })
            .when(layout.show_hint, |d| {
                let used = if has_draft { theme.control.row() } else { px(0.) };
                d.child(
                    div()
                        .pl(lead - used)
                        .flex_1()
                        .truncate_line()
                        .text_size(theme.font_size.xs)
                        .text_color(theme.colors.muted)
                        .child(hint_text),
                )
            });

        let on_save_open = Rc::clone(&on_intent);
        let on_save = on_intent;
        let footer = h_flex()
            .flex_none()
            .px(layout.inset)
            .pt(px(6. * k + 1.))
            .pb(px(6. * k))
            .gap(px(5. * k))
            .child(hints)
            .child(
                Button::plain("qc-save-open", self.copy.save_and_open)
                    .control_size(ControlSize::Large)
                    .text_size(theme.font_size.sub)
                    .disabled(!can_save)
                    .on_click(move |_, window, cx| on_save_open(&QuickCaptureIntent::Save { open_after: true }, window, cx)),
            )
            .child(
                Button::primary("qc-save", self.copy.save)
                    .control_size(ControlSize::Large)
                    .text_size(theme.font_size.sub)
                    .disabled(!can_save)
                    .on_click(move |_, window, cx| on_save(&QuickCaptureIntent::Save { open_after: false }, window, cx)),
            );

        base_sheet(Sheet::new("quick-capture-sheet")).child(header).child(body).children(error_banner).child(footer).into_any_element()
    }

    fn paint_header(
        &self,
        layout: CaptureLayout,
        text_lead: Pixels,
        has_load_error: bool,
        cx: &App,
        on_intent: Rc<dyn Fn(&QuickCaptureIntent, &mut Window, &mut App)>,
    ) -> AnyElement {
        let theme = cx.theme();
        let k = theme.ui_scale;
        let on_toggle = Rc::clone(&on_intent);
        let mut destination = (!has_load_error).then(|| {
            h_flex()
                .id("qc-target-pill")
                .role(gpui::Role::Button)
                .aria_label(self.destination_label.clone())
                .aria_expanded(self.picker_open)
                .min_w_0()
                .max_w(if layout.stacked { layout.width } else { layout.width * 0.5 })
                .h(theme.control.row())
                .px(px(5. * k))
                .gap(px(5. * k))
                .cursor_pointer()
                .rounded(theme.radius.sm)
                .when(self.picker_open, |d| d.bg(theme.colors.row_selected))
                .hover(|s| s.bg(theme.colors.hover))
                .child(Icon::new(self.destination_icon).size(SM).color(theme.colors.accent))
                .child(
                    div()
                        .truncate_line()
                        .text_size(theme.font_size.caption)
                        .text_color(theme.colors.text)
                        .child(self.destination_label.clone()),
                )
                .child(Icon::new(if self.picker_open { "chevron-up" } else { "chevron-down" }).size(SM).color(theme.colors.muted))
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    on_toggle(&QuickCaptureIntent::TogglePicker, window, cx);
                })
        });
        let marker = px(outline_marker_width(&theme.content));
        let title = h_flex()
            .flex_1()
            .min_w_0()
            .pl((text_lead - marker - px(OUTLINE_MARKER_GAP)).max(px(0.)))
            .gap(px(OUTLINE_MARKER_GAP))
            .child(h_flex().flex_none().w(marker).justify_center().child(Icon::new("notebook-pen").size(SM).color(theme.colors.muted)))
            .child(
                Overline::new(self.copy.title.clone())
                    .flex_1()
                    .truncate_line()
                    .text_size(theme.font_size.sub)
                    .text_color(theme.colors.text),
            );
        let bar = h_flex()
            .h(theme.control.row())
            .gap(px(5. * k))
            .child(title)
            .when(!layout.stacked, |bar| bar.children(destination.take()))
            .when(!self.standalone_window, |bar| {
                let on_close = Rc::clone(&on_intent);
                let close =
                    IconButton::tool("qc-close", "x").on_click(move |_, window, cx| on_close(&QuickCaptureIntent::Dismiss, window, cx));
                if self.has_draft && !self.picker_open && !has_load_error {
                    bar.child(DraftTip::wrap("qc-keep-tip", self.copy.keep_draft.clone(), close, cx))
                } else {
                    bar.child(close)
                }
            });
        v_flex()
            .id("qc-header")
            .flex_none()
            .px(layout.inset)
            .pt(px(5. * k))
            .pb(px(5. * k + 1.))
            .when(self.standalone_window, |d| d.on_mouse_down(MouseButton::Left, |_, window, _| window.start_window_move()))
            .child(bar)
            .children(destination)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_keeps_the_destination_and_editor_inside_the_sheet() {
        for (w, h) in [(1280., 800.), (320., 640.), (390., 844.), (400., 320.), (320., 240.)] {
            for k in [1., 18. / 13.] {
                let layout = CaptureLayout::measure(gpui::size(px(w), px(h)), k, false);
                assert!(layout.width <= px(w - 16.));
                assert!(layout.top + layout.height <= px(h - 8.));
                assert!(layout.picker_width + layout.inset * 2. + px(2.) <= layout.width);
                let controls = if layout.stacked { 110. } else { 82. };
                assert!(layout.picker_height + px(controls * k + 4.) <= layout.height);
                if h >= 600. {
                    assert_eq!(layout.stacked, w <= 390.);
                }
                assert_eq!(layout.show_hint, w == 1280.);
            }
        }
        let desktop = CaptureLayout::measure(gpui::size(px(PANEL_W), px(PANEL_H)), 1., true);
        assert_eq!((desktop.top, desktop.width, desktop.height), (px(0.), px(PANEL_W), px(PANEL_H)));
    }
}
