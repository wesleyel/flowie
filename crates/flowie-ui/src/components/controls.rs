//! Small stateless controls (`RenderOnce`): checkboxes, toggle switches, key caps, badges, and search frame.

use gpui::{
    div, prelude::*, px, radians, AnyElement, App, ClickEvent, Div, ElementId, FontWeight, Hsla, IntoElement, SharedString, Stateful,
    StyleRefinement, Transformation, Window,
};

use crate::platform;
use crate::ui::anim::PRESET;
use crate::ui::icons::{icon, KEY};
use crate::ui::styled::h_flex;
use crate::ui::theme::{ActiveTheme, Theme};

/// A 16px macOS checkbox (`RenderOnce`).
#[derive(IntoElement)]
pub struct Checkbox {
    checked: bool,
    size: f32,
    outline: bool,
    /// Optional eased completion progress (`0.0..=1.0`) for animating fill and checkmark path draw
    /// while keeping the outer square frame completely stationary.
    progress: Option<f32>,
}

impl Checkbox {
    pub fn new(checked: bool) -> Self {
        Self { checked, size: 16., outline: false, progress: None }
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

    /// Attach eased `0.0..=1.0` completion progress (`None` renders the settled state).
    pub fn progress(mut self, progress: Option<f32>) -> Self {
        self.progress = progress.map(|p| p.clamp(0.0, 1.0));
        self
    }
}

impl RenderOnce for Checkbox {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let rest_border = if self.outline { theme.colors.muted } else { theme.colors.border };
        let Some(p) = self.progress.filter(|&p| p < 1.0) else {
            return h_flex()
                .flex_none()
                .size(px(self.size))
                .rounded(theme.radius.sm)
                .justify_center()
                .when(self.checked, |d| d.bg(theme.colors.accent).child(icon("check", self.size * 0.75, theme.colors.on_accent)))
                .when(!self.checked && self.outline, |d| d.border_1().border_color(theme.colors.muted))
                .when(!self.checked && !self.outline, |d| d.bg(theme.colors.input_bg).border_1().border_color(theme.colors.border))
                .into_any_element();
        };

        // Keep the outer square frame stationary while fill opacity and left-to-right
        // checkmark reveal animate smoothly along the Paper curve.
        let fill_k = if self.checked { p } else { 1.0 - p };
        let check_size = self.size * 0.75;
        let check_alpha = if self.checked { PRESET.opacity + (1.0 - PRESET.opacity) * p } else { 1.0 - p };
        let clip_w = (check_size * fill_k).max(0.0);

        h_flex()
            .relative()
            .flex_none()
            .size(px(self.size))
            .rounded(theme.radius.sm)
            .justify_center()
            .items_center()
            .when(!self.outline, |d| d.bg(theme.colors.input_bg))
            .border_1()
            .border_color(rest_border.opacity((1.0 - fill_k).clamp(0.0, 1.0)))
            .child(div().absolute().inset_0().rounded(theme.radius.sm).bg(theme.colors.accent.opacity(fill_k)))
            .child(
                div().relative().w(px(check_size)).h(px(check_size)).flex().items_center().opacity(check_alpha).child(
                    div()
                        .w(px(clip_w))
                        .h(px(check_size))
                        .overflow_hidden()
                        .flex()
                        .items_center()
                        .child(icon("check", check_size, theme.colors.on_accent).flex_none()),
                ),
            )
            .into_any_element()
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

/// A switch drawn on the page. The enclosing `Switch` owns the hit area.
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
        let c = theme.colors;
        let size = theme.control.icon_large.max(px(16.)).min(px(20.));
        // Keep state legible without colour: a hollow stop on the left or
        // a checked stop on the right. The rail never runs through the hole.
        let stop = h_flex()
            .flex_none()
            .size(size)
            .justify_center()
            .rounded_full()
            .when(self.on, |d| d.bg(c.accent).child(icon("check", f32::from(size) * 0.75, c.on_accent)))
            .when(!self.on, |d| d.border_2().border_color(c.muted));
        let rail = div().flex_1().h(px(4.)).rounded_full().bg(if self.on { c.accent } else { c.faint });
        let track = h_flex().flex_none().w(size * 2.).h(size.max(px(18.))).gap(px(2.));
        if self.on {
            track.child(rail).child(stop)
        } else {
            track.child(stop).child(rail)
        }
    }
}

/// A compact status annotation, not a second selectable control.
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
        // A theme preview can have the opposite appearance to the page.
        // Preserve the swatch's own ink when supplied.
        let mark = self.color.unwrap_or(theme.colors.accent);
        let dot = px((4. * theme.ui_scale).round());
        let mut el = h_flex()
            .flex_none()
            .gap(dot)
            .px(px(2.))
            .whitespace_nowrap()
            .text_color(self.color.unwrap_or(theme.colors.text))
            .text_size(theme.font_size.xs)
            .line_height(theme.control.icon_medium)
            .font_weight(FontWeight::MEDIUM)
            .child(div().flex_none().size(dot).rounded_full().bg(mark))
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
        let sep = !platform::is_mac_like();
        let slot = px(KEY + 2.);
        // Menu hints and recorded keys share one baseline and the same
        // glyph slots. Keep literal '+' separators as legible as the keys.
        let strokes = self.keys.split_whitespace().map(|stroke| {
            let items = tokens(stroke);
            let mut children: Vec<AnyElement> = Vec::with_capacity(items.len() * 2);
            for (ix, t) in items.into_iter().enumerate() {
                if sep && ix > 0 {
                    children.push(
                        div()
                            .flex_none()
                            .text_size(px(KEY))
                            .line_height(slot)
                            .text_color(color)
                            .when_some(hover, |d, (group, c)| d.group_hover(group, |s| s.text_color(c)))
                            .child("+")
                            .into_any_element(),
                    );
                }
                let key = h_flex().flex_none().min_w(slot).h(slot).justify_center();
                children.push(match t {
                    KeyToken::Icon(name, angle) => {
                        let mut glyph = icon(name, KEY, color).with_transformation(Transformation::rotate(radians(angle.to_radians())));
                        if let Some((group, c)) = hover {
                            glyph = glyph.group_hover(group, |s| s.text_color(c));
                        }
                        key.child(glyph).into_any_element()
                    }
                    KeyToken::Text(t) => key
                        .text_size(px(if sep { KEY } else { KEY + 1. }))
                        .line_height(slot)
                        .text_color(color)
                        .when_some(hover, |d, (group, c)| d.group_hover(group, |s| s.text_color(c)))
                        .child(t)
                        .into_any_element(),
                });
            }
            h_flex().flex_none().gap(px(if sep { 2. } else { 1. })).children(children)
        });
        h_flex().flex_none().whitespace_nowrap().gap(px(4.)).children(strokes)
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

/// One recorded binding. Reserve the full border for an explicit status.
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
            .h(theme.control.small)
            .px(px(5.))
            .rounded(theme.radius.sm)
            .bg(theme.colors.code_bg)
            .border_b_1()
            .border_color(theme.colors.border)
            // Trade the two side insets for the status border without
            // shifting the keys or wrapping adjacent bindings.
            .when_some(self.border, |d, ink| d.px(px(4.)).border_1().border_color(ink).bg(ink.opacity(0.1)))
            .child(Shortcut::new(self.keys, theme.colors.text))
    }
}

/// The same writing rule as Find. Focus darkens and thickens the whole rule
/// without changing the field's geometry or the selection in the list below it.
pub fn search_field(theme: Theme, id: impl Into<ElementId>, focused: bool) -> Stateful<Div> {
    h_flex()
        .id(id)
        .relative()
        .h(theme.control.row())
        .gap_2()
        .px(px(7.))
        .border_b_1()
        .border_color(if focused { theme.colors.accent } else { theme.colors.border })
        .text_size(theme.font_size.body)
        .cursor_text()
        // Sits on the 1px border, so the focused rule is 2px in total.
        .when(focused, |d| d.child(div().absolute().left_0().right_0().bottom_0().h(px(1.)).bg(theme.colors.accent)))
}
