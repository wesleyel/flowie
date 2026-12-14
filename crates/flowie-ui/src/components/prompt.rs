//! Alerts (`window.prompt`) on Linux and Web, drawn as a Flowie sheet.
//!
//! The message may include an arbitrary outline label or error. Keep the
//! choices in reach while the reader scrolls, even at large UI sizes.

use gpui::{
    div, prelude::*, px, App, Context, FocusHandle, Focusable, KeyDownEvent, Pixels, PromptButton, PromptHandle, PromptLevel,
    PromptResponse, RenderablePromptHandle, ScrollHandle, SharedString, Size, Window,
};

use crate::components::{Button, PageTitle, Scrim, ScrollArea, Sheet, Variant};
use crate::ui::styled::{h_flex, v_flex, StyledExt};
use crate::ui::theme::ActiveTheme;

/// Installed by the Linux and Web hosts. Other desktops keep native alerts.
pub fn install(cx: &mut App) {
    cx.set_prompt_builder(build);
}

fn build(
    level: PromptLevel,
    message: &str,
    detail: Option<&str>,
    actions: &[PromptButton],
    handle: PromptHandle,
    window: &mut Window,
    cx: &mut App,
) -> RenderablePromptHandle {
    let view = cx.new(|cx| Alert {
        level,
        body_scroll: ScrollHandle::new(),
        action_scroll: ScrollHandle::new(),
        message: message.to_string().into(),
        detail: detail.map(|d| d.to_string().into()),
        actions: actions.to_vec(),
        focus: cx.focus_handle(),
    });
    handle.with_view(view, window, cx)
}

struct Alert {
    level: PromptLevel,
    body_scroll: ScrollHandle,
    action_scroll: ScrollHandle,
    message: SharedString,
    detail: Option<SharedString>,
    actions: Vec<PromptButton>,
    focus: FocusHandle,
}

// Resolve responses in caller order, before grouping the visible buttons.
fn cancel_index(actions: &[PromptButton]) -> usize {
    actions.iter().position(PromptButton::is_cancel).unwrap_or(0)
}

fn default_index(actions: &[PromptButton]) -> Option<usize> {
    actions.iter().rposition(|a| !a.is_cancel())
}

fn visible_choices(actions: &[PromptButton]) -> impl Iterator<Item = (usize, &PromptButton)> {
    let indexed = actions.iter().enumerate();
    indexed.clone().filter(|(_, a)| a.is_cancel()).chain(indexed.filter(|(_, a)| !a.is_cancel()))
}

fn action_variant(level: PromptLevel, is_default: bool) -> Variant {
    match (level, is_default) {
        (_, false) => Variant::Secondary,
        (PromptLevel::Info, true) => Variant::Primary,
        // Keep the Return binding, but never advertise a potentially
        // irreversible choice as the recommended action.
        (PromptLevel::Warning | PromptLevel::Critical, true) => Variant::Destructive,
    }
}

impl Alert {
    fn key(&mut self, ev: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let k = &ev.keystroke;
        if k.modifiers.modified() {
            return;
        }
        match k.key.as_str() {
            "escape" => cx.emit(PromptResponse(cancel_index(&self.actions))),
            "enter" => {
                if let Some(ix) = default_index(&self.actions) {
                    cx.emit(PromptResponse(ix));
                }
            }
            _ => return,
        }
        cx.stop_propagation();
    }
}

impl gpui::EventEmitter<PromptResponse> for Alert {}

impl Focusable for Alert {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

const GAP: f32 = 8.;

struct AlertLayout {
    width: Pixels,
    padding: Pixels,
    body_limit: Pixels,
    action_limit: Pixels,
    button: Pixels,
    line: Pixels,
    stack: bool,
}

impl AlertLayout {
    fn measure(view: Size<Pixels>, scale: f32, count: usize) -> Self {
        let w = f32::from(view.width);
        let h = f32::from(view.height);
        let width = (w - 2. * GAP).max(0.).min((424. * scale).round().clamp(360., 560.));
        let small = w < 640. || h < 420.;
        let padding = if small { 12. } else { 20. };
        let button = (28. * scale).round().max(if small { 40. } else { 30. });
        let line = (18. * scale).round();
        // The longest pair includes the server-replacement action. Give it
        // a full row before it needs to wrap, without reducing type size.
        let stack = count > 2 || (count == 2 && width - 2. * padding - 2. < 324. * scale);
        // Leave 20px top and bottom for the client frame. The sheet has
        // two strokes; its footer has a divider and a gap on either side.
        let room = (h - 40. - 2. * padding - 3. - 2. * GAP).max(0.);
        let rows = count.max(1) as f32;
        // Allow a second line on a long action. Larger custom lists can
        // scroll independently, never consuming the whole message.
        let action_limit = (rows * button + (rows - 1.) * GAP + line).min((room * 0.5).floor());
        Self {
            width: px(width),
            padding: px(padding),
            body_limit: px(room - action_limit),
            action_limit: px(action_limit),
            button: px(button),
            line: px(line),
            stack,
        }
    }
}

impl Render for Alert {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let layout = AlertLayout::measure(window.viewport_size(), theme.ui_scale, self.actions.len());
        let text = v_flex()
            .id("prompt-text")
            .track_scroll(&self.body_scroll)
            .max_h(layout.body_limit)
            .overflow_y_scroll()
            .pr(px(GAP))
            .gap(px(GAP))
            .whitespace_normal()
            .child(PageTitle::new(self.message.clone()).flex_none().min_w_0())
            .when_some(self.detail.clone(), |d, detail| {
                d.child(
                    div()
                        .flex_none()
                        .min_w_0()
                        .text_size(theme.font_size.body)
                        .text_color(theme.colors.muted)
                        .line_height(px((20. * theme.ui_scale).round()))
                        .child(detail),
                )
            });

        let default = default_index(&self.actions);
        let row = if layout.stack {
            v_flex()
        } else {
            h_flex()
                .flex_wrap()
                .when(self.actions.len() > 1, |row| row.justify_between())
                .when(default == Some(0) && self.actions.len() == 1, |row| row.justify_end())
        };
        let buttons = row
            .id("prompt-choices")
            .gap(px(GAP))
            .max_h(layout.action_limit)
            .track_scroll(&self.action_scroll)
            .overflow_y_scroll()
            .children(visible_choices(&self.actions).map(|(ix, action)| {
                Button::new(("prompt-button", ix))
                    .variant(action_variant(self.level, Some(ix) == default))
                    .label(action.label().clone())
                    .h_auto()
                    .min_h(layout.button)
                    .max_w(gpui::relative(1.))
                    .when(layout.stack, |b| b.w_full())
                    .px(px(10.))
                    .py(px(4.))
                    .whitespace_normal()
                    .line_height(layout.line)
                    .text_center()
                    .on_click(cx.listener(move |_, _, _, cx| {
                        cx.emit(PromptResponse(ix));
                        cx.stop_propagation();
                    }))
            }));
        let footer = v_flex()
            .flex_none()
            .divider_t(&theme)
            .pt(px(GAP))
            .child(ScrollArea::new("prompt-action-scroll", &self.action_scroll, buttons).min_w_0());
        let body = Sheet::new("prompt")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .w(layout.width)
            .max_w(gpui::relative(1.))
            .max_h(gpui::relative(1.))
            .p(layout.padding)
            .v_flex()
            .gap(px(GAP))
            .child(ScrollArea::new("prompt-scroll", &self.body_scroll, text).min_h_0().min_w_0())
            .when(!self.actions.is_empty(), |sheet| sheet.child(footer));
        // Clicks on the scrim do nothing: an alert needs an answer.
        div().size_full().child(Scrim::new().p(px(GAP)).items_center().child(body))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::{DEFAULT_UI_SIZE, UI_SIZES};
    use gpui::size;

    #[test]
    fn prompt_keeps_the_message_and_both_choices_in_view() {
        for (w, h) in [(320., 640.), (390., 320.), (640., 320.), (1280., 800.)] {
            for ui in UI_SIZES {
                let layout = AlertLayout::measure(size(px(w), px(h)), f32::from(ui) / DEFAULT_UI_SIZE, 2);
                let chrome = layout.padding * 2. + px(3. + 2. * GAP);
                assert!(layout.width <= px(w - 16.));
                assert!(layout.body_limit >= px(120.));
                assert!(layout.body_limit + layout.action_limit + chrome <= px(h - 40.));
                assert!(layout.action_limit >= layout.button * 2. + px(GAP) + layout.line);
                if w < 640. && ui == *UI_SIZES.end() {
                    assert!(layout.stack);
                    assert!(layout.button >= px(40.));
                }
                if w >= 640. {
                    assert!(!layout.stack);
                }
            }
        }
    }

    #[test]
    fn prompt_extra_choices_share_the_height_with_message_text() {
        let layout = AlertLayout::measure(size(px(320.), px(320.)), 18. / DEFAULT_UI_SIZE, 8);
        assert!(layout.stack);
        assert!(layout.action_limit >= layout.button * 2. + px(GAP));
        assert!(layout.action_limit < layout.button * 8.);
        assert!(layout.body_limit >= layout.action_limit);
        let tiny = AlertLayout::measure(size(px(12.), px(32.)), 1., 2);
        assert_eq!(tiny.width, px(0.));
        assert_eq!(tiny.action_limit, px(0.));
        assert_eq!(tiny.body_limit, px(0.));
    }

    #[test]
    fn prompt_responses_use_original_indices_and_keep_risky_actions_unfilled() {
        let choices = [PromptButton::new("A"), PromptButton::cancel("B"), PromptButton::ok("C"), PromptButton::cancel("D")];
        assert_eq!(visible_choices(&choices).map(|(ix, _)| ix).collect::<Vec<_>>(), vec![1, 3, 0, 2]);
        assert_eq!(cancel_index(&choices), 1);
        assert_eq!(default_index(&choices), Some(2));
        assert_eq!(cancel_index(&choices[2..3]), 0);
        assert_eq!(default_index(&choices[3..]), None);
        assert_eq!(default_index(&[]), None);
        assert!(action_variant(PromptLevel::Info, true) == Variant::Primary);
        for level in [PromptLevel::Warning, PromptLevel::Critical] {
            assert!(action_variant(level, true) == Variant::Destructive);
            assert!(action_variant(level, false) == Variant::Secondary);
        }
    }
}
