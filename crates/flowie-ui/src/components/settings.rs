//! Settings layout components (`RenderOnce`): the sidebar's [`NavSection`] and
//! [`NavItem`], and the content's [`SettingsGroup`] cards of [`SettingRow`]s.
//!
//! A row puts its title and description on the left and its control on the right;
//! a `stacked` row puts a wide control (a gallery, a code block) under the text.
//! A group draws its rows on one tinted card with dividers between them.

use gpui::{
    div, prelude::*, px, AnyElement, App, ClickEvent, ElementId, FontWeight, IntoElement, Pixels, SharedString, StyleRefinement, Window,
};

use crate::components::Toggle;
use crate::ui::icons::icon;
use crate::ui::styled::{h_flex, v_flex};
use crate::ui::theme::{ActiveTheme, Theme};

type OnClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// A spacing step at the interface size (`n` points at the default 13 px).
fn step(theme: &Theme, n: f32) -> Pixels {
    px((n * theme.ui_scale).round())
}

/// A muted category label over a run of [`NavItem`]s.
#[derive(IntoElement)]
pub struct NavSection {
    label: SharedString,
    style: StyleRefinement,
}

impl NavSection {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self { label: label.into(), style: StyleRefinement::default() }
    }
}

impl Styled for NavSection {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for NavSection {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let mut base = div()
            .px(step(&theme, 8.))
            .pt(step(&theme, 14.))
            .pb(step(&theme, 4.))
            .text_size(theme.font_size.caption)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(theme.colors.muted)
            .child(self.label);
        base.style().refine(&self.style);
        base
    }
}

/// A sidebar entry: icon, label and an optional trailing element (a badge).
/// The selected entry gets a neutral fill, so the accent stays for controls.
#[derive(IntoElement)]
pub struct NavItem {
    id: ElementId,
    icon: &'static str,
    label: SharedString,
    selected: bool,
    trailing: Option<AnyElement>,
    on_click: Option<OnClick>,
}

impl NavItem {
    pub fn new(id: impl Into<ElementId>, icon: &'static str, label: impl Into<SharedString>) -> Self {
        Self { id: id.into(), icon, label: label.into(), selected: false, trailing: None, on_click: None }
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    pub fn trailing(mut self, element: impl IntoElement) -> Self {
        self.trailing = Some(element.into_any_element());
        self
    }

    pub fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for NavItem {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let icon_size = f32::from(theme.control.icon_large);
        h_flex()
            .id(self.id)
            .flex_none()
            .h(step(&theme, 30.))
            .px(step(&theme, 8.))
            .gap(step(&theme, 9.))
            .rounded(theme.radius.md)
            .cursor_pointer()
            .text_size(theme.font_size.body)
            .text_color(theme.colors.text)
            .when(self.selected, |d| d.bg(theme.colors.pressed).font_weight(FontWeight::MEDIUM))
            .when(!self.selected, |d| d.hover(|s| s.bg(theme.colors.hover)))
            .child(icon(self.icon, icon_size, if self.selected { theme.colors.text } else { theme.colors.muted }))
            .child(div().flex_1().min_w_0().truncate().child(self.label))
            .when_some(self.trailing, |d, t| d.child(t))
            .when_some(self.on_click, |d, h| d.on_click(h))
    }
}

/// A titled card of settings rows, with dividers between the rows and an optional
/// description above and footer note below the card.
#[derive(IntoElement)]
pub struct SettingsGroup {
    title: Option<SharedString>,
    title_trailing: Option<AnyElement>,
    description: Option<SharedString>,
    footer: Option<SharedString>,
    rows: Vec<AnyElement>,
    style: StyleRefinement,
}

impl SettingsGroup {
    pub fn new() -> Self {
        Self { title: None, title_trailing: None, description: None, footer: None, rows: Vec::new(), style: StyleRefinement::default() }
    }

    pub fn title(mut self, title: impl Into<SharedString>) -> Self {
        self.title = Some(title.into());
        self
    }

    /// Drawn after the title (a badge, a link).
    pub fn title_trailing(mut self, element: impl IntoElement) -> Self {
        self.title_trailing = Some(element.into_any_element());
        self
    }

    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description = Some(description.into());
        self
    }

    pub fn footer(mut self, footer: impl Into<SharedString>) -> Self {
        self.footer = Some(footer.into());
        self
    }
}

impl Default for SettingsGroup {
    fn default() -> Self {
        Self::new()
    }
}

impl Styled for SettingsGroup {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for SettingsGroup {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.rows.extend(elements);
    }
}

impl RenderOnce for SettingsGroup {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let pad = step(&theme, 16.);
        let has_header = self.title.is_some() || self.title_trailing.is_some();
        let header = has_header.then(|| {
            h_flex()
                .gap_2()
                .px(step(&theme, 2.))
                .when_some(self.title, |d, t| d.child(div().font_weight(FontWeight::SEMIBOLD).child(t)))
                .when_some(self.title_trailing, |d, t| d.child(t))
        });
        let note =
            |text: SharedString| div().px(step(&theme, 2.)).text_size(theme.font_size.caption).text_color(theme.colors.muted).child(text);
        let rows = self.rows.into_iter().enumerate().map(|(ix, row)| {
            // Dividers sit inside the card's padding, like a grouped table.
            div().when(ix > 0, |d| d.border_t_1().border_color(theme.colors.divider)).child(row)
        });
        let card = v_flex()
            .px(pad)
            .py(step(&theme, 2.))
            .rounded(theme.radius.lg)
            .bg(theme.colors.input_bg)
            .border_1()
            .border_color(theme.colors.divider)
            .children(rows);

        let mut base = v_flex()
            .gap(step(&theme, 6.))
            .when_some(header, |d, h| d.child(h))
            .when_some(self.description, |d, t| d.child(note(t)))
            .child(card)
            .when_some(self.footer, |d, t| d.child(note(t)));
        base.style().refine(&self.style);
        base
    }
}

/// One setting: a title and muted description, with its control on the right
/// (or below, when `stacked`). Extra children go under the description.
#[derive(IntoElement)]
pub struct SettingRow {
    title: Option<SharedString>,
    description: Vec<SharedString>,
    control: Option<AnyElement>,
    stacked: bool,
    children: Vec<AnyElement>,
    style: StyleRefinement,
}

impl SettingRow {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self { title: Some(title.into()), ..Self::untitled() }
    }

    /// A row with no title: a preview or status block inside a group.
    pub fn untitled() -> Self {
        Self {
            title: None,
            description: Vec::new(),
            control: None,
            stacked: false,
            children: Vec::new(),
            style: StyleRefinement::default(),
        }
    }

    /// A muted line under the title; call again for another paragraph.
    pub fn description(mut self, description: impl Into<SharedString>) -> Self {
        self.description.push(description.into());
        self
    }

    pub fn control(mut self, control: impl IntoElement) -> Self {
        self.control = Some(control.into_any_element());
        self
    }

    /// Put the control under the text, full width.
    pub fn stacked(mut self) -> Self {
        self.stacked = true;
        self
    }
}

impl Styled for SettingRow {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for SettingRow {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl RenderOnce for SettingRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let has_text = self.title.is_some() || !self.description.is_empty() || !self.children.is_empty();
        let text = has_text.then(|| {
            v_flex()
                .flex_1()
                .min_w_0()
                .gap(step(&theme, 3.))
                .when_some(self.title, |d, t| d.child(div().text_color(theme.colors.text).child(t)))
                .children(
                    self.description
                        .into_iter()
                        .map(|line| div().text_size(theme.font_size.caption).text_color(theme.colors.muted).child(line)),
                )
                .children(self.children)
        });
        let gap = step(&theme, 24.);
        // In a narrow viewport labels and controls get their own lines, rather
        // than competing for the same row. Explicitly stacked rows stay stacked.
        let stack_for_width = f32::from(window.viewport_size().width) < 560. * theme.ui_scale;
        let mut base = if self.stacked || (stack_for_width && self.control.is_some()) {
            v_flex().gap(step(&theme, 10.)).when_some(text, |d, t| d.child(t)).when_some(self.control, |d, c| d.child(c))
        } else {
            h_flex()
                .gap(gap)
                .when_some(text, |d, t| d.child(t))
                .when_some(self.control, |d, c| d.child(div().flex_none().flex().justify_end().child(c)))
        };
        base = base.py(step(&theme, 12.)).text_size(theme.font_size.body);
        base.style().refine(&self.style);
        base
    }
}

/// An interactive [`Toggle`] switch.
#[derive(IntoElement)]
pub struct Switch {
    id: ElementId,
    on: bool,
    on_click: Option<OnClick>,
}

impl Switch {
    pub fn new(id: impl Into<ElementId>, on: bool) -> Self {
        Self { id: id.into(), on, on_click: None }
    }

    pub fn on_click(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for Switch {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        div().id(self.id).flex_none().cursor_pointer().child(Toggle::new(self.on)).when_some(self.on_click, |d, h| d.on_click(h))
    }
}
