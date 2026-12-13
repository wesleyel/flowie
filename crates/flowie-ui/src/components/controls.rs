//! Small stateless controls (`RenderOnce`): checkboxes, toggle switches, key caps, badges, and search frame.

use gpui::{
    div, prelude::*, px, radians, AnyElement, App, ClickEvent, Div, ElementId, FontWeight, Hsla, IntoElement, SharedString, Stateful,
    StyleRefinement, Transformation, Window,
};

use crate::platform;
use crate::ui::icons::{icon, KEY};
use crate::ui::styled::h_flex;
use crate::ui::theme::{ActiveTheme, Theme};

/// A 16px macOS checkbox (`RenderOnce`).
#[derive(IntoElement)]
pub struct Checkbox {
    checked: bool,
    size: f32,
    outline: bool,
}

impl Checkbox {
    pub fn new(checked: bool) -> Self {
        Self { checked, size: 16., outline: false }
    }

    /// A task embedded in text: show the paper through the empty square and
    /// use a full-strength outline rather than a form field's faint border.
    pub fn outline(mut self) -> Self {
        self.outline = true;
        self
    }

    /// Size for markers anchored to content, rather than standard UI controls.
    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }
}

impl RenderOnce for Checkbox {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        h_flex()
            .flex_none()
            .size(px(self.size))
            .rounded(theme.radius.sm)
            .justify_center()
            .when(self.checked, |d| d.bg(theme.colors.accent).child(icon("check", self.size * 0.75, theme.colors.on_accent)))
            .when(!self.checked && self.outline, |d| d.border_1().border_color(theme.colors.muted))
            .when(!self.checked && !self.outline, |d| d.bg(theme.colors.input_bg).border_1().border_color(theme.colors.border))
    }
}

/// A clickable checkbox row with an aligned label (`RenderOnce`).
#[derive(IntoElement)]
pub struct CheckboxRow {
    id: ElementId,
    checked: bool,
    label: SharedString,
    on_click: Option<Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>>,
}

impl CheckboxRow {
    pub fn new(id: impl Into<ElementId>, checked: bool, label: impl Into<SharedString>) -> Self {
        Self { id: id.into(), checked, label: label.into(), on_click: None }
    }

    pub fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for CheckboxRow {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        h_flex()
            .id(self.id)
            .gap_2()
            .cursor_pointer()
            .text_size(theme.font_size.body)
            .text_color(theme.colors.text)
            .child(Checkbox::new(self.checked))
            .child(self.label)
            .when_some(self.on_click, |d, handler| d.on_click(handler))
    }
}

/// A macOS-style pill toggle switch (`RenderOnce`).
#[derive(IntoElement)]
pub struct Toggle {
    on: bool,
}

impl Toggle {
    pub fn new(on: bool) -> Self {
        Self { on }
    }
}

impl RenderOnce for Toggle {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let thumb_bg = if self.on {
            theme.colors.on_accent
        } else if theme.dark {
            theme.colors.text
        } else {
            gpui::white()
        };
        h_flex()
            .flex_none()
            .w(px(32.))
            .h(px(18.))
            .p(px(2.))
            .rounded_full()
            .when(self.on, |d| d.justify_end().bg(theme.colors.accent))
            .when(!self.on, |d| d.justify_start().bg(theme.colors.control_fill))
            .child(div().size(px(14.)).rounded_full().bg(thumb_bg).shadow(theme.control_shadow()))
    }
}

/// A small outlined pill badge (e.g. Beta tag in Sync settings).
#[derive(IntoElement)]
pub struct Badge {
    label: SharedString,
    color: Option<Hsla>,
    style: StyleRefinement,
}

impl Badge {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self { label: label.into(), color: None, style: StyleRefinement::default() }
    }

    pub fn color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }
}

impl Styled for Badge {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Badge {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let c = self.color.unwrap_or(theme.colors.accent);
        let mut el = div()
            .bg(c.opacity(0.10))
            .border_1()
            .border_color(c.opacity(0.42))
            .rounded(theme.radius.sm)
            .px(px((5. * theme.ui_scale).round()))
            .py(px((1. * theme.ui_scale).round()))
            .text_color(c)
            .text_size(px((10.5 * theme.ui_scale).round()))
            .font_weight(FontWeight::SEMIBOLD)
            .child(self.label);
        el.style().refine(&self.style);
        el
    }
}

/// One token of a shortcut: an icon name (key glyph) or a text label.
enum KeyToken {
    Icon(&'static str, f32),
    Text(String),
}

/// The pieces of one keystroke: macOS's key glyphs as icons there, the
/// platform's key names elsewhere (see `platform::key_name`).
fn tokens(stroke: &str) -> Vec<KeyToken> {
    use KeyToken::{Icon, Text};
    if stroke.starts_with("mouse-") {
        return vec![Text(platform::key_name(stroke))];
    }
    let mac = platform::is_mac_like();
    let (mods, key) = platform::split_stroke(stroke);
    let mut out: Vec<KeyToken> = mods
        .iter()
        .map(|m| match (mac, *m) {
            (true, "ctrl") => Icon("chevron-up", 0.0),
            (true, "alt") => Icon("option", 0.0),
            (true, "shift") => Icon("arrow-big-up", 0.0),
            (true, "cmd") => Icon("command", 0.0),
            (_, m) => Text(platform::modifier_name(m).into()),
        })
        .collect();
    out.push(match (mac, key) {
        (_, "up") => Icon("arrow-up", 0.0),
        (_, "down") => Icon("arrow-down", 0.0),
        (_, "left") => Icon("arrow-left", 0.0),
        (_, "right") => Icon("arrow-right", 0.0),
        (true, "enter") => Icon("corner-down-left", 0.0),
        (true, "backspace") => Icon("delete", 0.0),
        (true, "delete") => Icon("delete", 180.0),
        (true, "tab") => Icon("arrow-right-to-line", 0.0),
        (true, "space") => Icon("space", 0.0),
        (true, "escape") => Text("esc".into()),
        (true, k) if k.len() > 1 => Text(k.to_string()),
        (_, k) => Text(platform::key_name(k)),
    });
    out
}

/// A shortcut ("cmd-shift-up") as the platform writes it: bare glyphs on
/// macOS, as menus show it; "Ctrl + Shift + ↑" elsewhere (`RenderOnce`).
#[derive(IntoElement)]
pub struct Shortcut {
    keys: SharedString,
    color: Hsla,
    hover: Option<(&'static str, Hsla)>,
}

impl Shortcut {
    pub fn new(keys: impl Into<SharedString>, color: Hsla) -> Self {
        Self { keys: keys.into(), color, hover: None }
    }

    pub fn hover_in(mut self, group: &'static str, color: Hsla) -> Self {
        self.hover = Some((group, color));
        self
    }
}

impl RenderOnce for Shortcut {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let color = self.color;
        let hover = self.hover;
        let strokes = self.keys.split_whitespace().map(|stroke| {
            let items = tokens(stroke);
            let sep = !platform::is_mac_like();
            let mut children: Vec<AnyElement> = Vec::with_capacity(items.len() * 2);
            for (ix, t) in items.into_iter().enumerate() {
                if sep && ix > 0 {
                    children.push(
                        div()
                            .flex_none()
                            .text_size(px(11.))
                            .line_height(px(KEY + 2.0))
                            .text_color(color.opacity(0.6))
                            .when_some(hover, |d, (group, c)| d.group_hover(group, |s| s.text_color(c)))
                            .child("+")
                            .into_any_element(),
                    );
                }
                children.push(match t {
                    KeyToken::Icon(name, angle) => {
                        let mut glyph = icon(name, KEY, color).with_transformation(Transformation::rotate(radians(angle.to_radians())));
                        if let Some((group, c)) = hover {
                            glyph = glyph.group_hover(group, |s| s.text_color(c));
                        }
                        h_flex().flex_none().size(px(KEY + 2.0)).justify_center().child(glyph).into_any_element()
                    }
                    KeyToken::Text(t) => div()
                        .flex_none()
                        .min_w(px(KEY + 2.0))
                        .flex()
                        .justify_center()
                        .text_size(px(if sep { 11. } else { 12. }))
                        .line_height(px(KEY + 2.0))
                        .text_color(color)
                        .when_some(hover, |d, (group, c)| d.group_hover(group, |s| s.text_color(c)))
                        .child(t)
                        .into_any_element(),
                });
            }
            h_flex().gap(px(if sep { 2. } else { 1. })).children(children)
        });
        h_flex().flex_none().gap(px(4.)).children(strokes)
    }
}

/// Per-token keycap pills (`RenderOnce`) for command palettes and `/` menus:
/// every single-character key or modifier glyph renders in a uniform `20×20px` cap so
/// vertical columns of keys (`⌘`, `⇧`, `⌥`, `B`, `I`, `E`, `↩`) align to the pixel.
#[derive(IntoElement)]
pub struct ShortcutCaps {
    keys: SharedString,
    selected: bool,
    dimmed: bool,
}

impl ShortcutCaps {
    pub fn new(keys: impl Into<SharedString>, selected: bool) -> Self {
        Self { keys: keys.into(), selected, dimmed: false }
    }

    pub fn dimmed(mut self, dimmed: bool) -> Self {
        self.dimmed = dimmed;
        self
    }
}

impl RenderOnce for ShortcutCaps {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let (fg, bg, border) = if self.selected {
            (theme.colors.on_accent, theme.colors.on_accent.opacity(0.18), theme.colors.on_accent.opacity(0.28))
        } else if self.dimmed {
            (theme.colors.faint, theme.colors.hover.opacity(0.6), theme.colors.border.opacity(0.6))
        } else {
            (theme.colors.muted, theme.colors.hover, theme.colors.border)
        };
        let strokes = self.keys.split_whitespace().map(|stroke| {
            let caps = tokens(stroke).into_iter().map(|tok| match tok {
                KeyToken::Icon(name, angle) => {
                    let glyph = icon(name, KEY, fg).with_transformation(Transformation::rotate(radians(angle.to_radians())));
                    h_flex()
                        .flex_none()
                        .size(px(20.))
                        .justify_center()
                        .rounded(px(4.))
                        .bg(bg)
                        .border_1()
                        .border_color(border)
                        .child(glyph)
                        .into_any_element()
                }
                KeyToken::Text(t) => {
                    let single = t.chars().count() <= 1;
                    h_flex()
                        .flex_none()
                        .h(px(20.))
                        .when(single, |d| d.w(px(20.)))
                        .when(!single, |d| d.min_w(px(20.)).px(px(5.)))
                        .justify_center()
                        .rounded(px(4.))
                        .bg(bg)
                        .border_1()
                        .border_color(border)
                        .text_size(px(11.))
                        .line_height(px(18.))
                        .text_color(fg)
                        .child(t)
                        .into_any_element()
                }
            });
            h_flex().flex_none().gap(px(3.)).children(caps)
        });
        h_flex().flex_none().gap(px(6.)).children(strokes)
    }
}

/// A key cap (`RenderOnce`): the shortcut's glyphs on an inset cap.
/// `border` marks a state (recording, conflict); `None` uses `theme.colors.border`.
#[derive(IntoElement)]
pub struct Keycap {
    keys: SharedString,
    border: Option<Hsla>,
}

impl Keycap {
    pub fn new(keys: impl Into<SharedString>) -> Self {
        Self { keys: keys.into(), border: None }
    }

    pub fn border_color(mut self, border: Option<Hsla>) -> Self {
        self.border = border;
        self
    }
}

impl RenderOnce for Keycap {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        h_flex()
            .flex_none()
            .h(px(20.))
            .px(px(4.))
            .rounded(theme.radius.sm)
            .bg(theme.colors.elevated)
            .border_1()
            .border_color(self.border.unwrap_or(theme.colors.border))
            .child(Shortcut::new(self.keys, theme.colors.text.opacity(0.85)))
    }
}

/// The search field's frame; `focused` adds the accent border and ring.
pub fn search_field(theme: Theme, id: impl Into<ElementId>, focused: bool) -> Stateful<Div> {
    h_flex()
        .id(id)
        .h(theme.control.row())
        .gap_2()
        .px_2()
        .rounded(theme.radius.md)
        .bg(theme.colors.input_bg)
        .border_1()
        .text_size(theme.font_size.body)
        .cursor_text()
        .when(focused, |d| d.border_color(theme.colors.accent).shadow(theme.focus_ring()))
        .when(!focused, |d| d.border_color(theme.colors.border))
}
