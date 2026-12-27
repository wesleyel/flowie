//! Settings layout components (`RenderOnce`): the sidebar's [`NavSection`] and
//! [`NavItem`], and the content’s [`SettingsGroup`] sections of [`SettingRow`]s.
//!
//! A row puts its title and description on the left and its control on the right;
//! a `stacked` row puts a wide control (a gallery, a code block) under the text.
//! Section spacing and a common text edge carry the hierarchy, not nested boxes.

use std::rc::Rc;

use gpui::{
    div, prelude::*, px, AnyElement, App, ClickEvent, ElementId, Entity, FontWeight, IntoElement, Pixels, ScrollHandle, SharedString,
    StyleRefinement, Window,
};

use crate::components::sidebar::{DockIntent, SidebarDockChrome, SidebarRail};
use crate::components::{Badge, Button, CodeBlock, HoverRow, IconButton, Keycap, ScrollArea, TextField, Toggle, Variant};
use crate::ui::anim::{apply_enter_motion, MotionAxis, MotionFrame};
use crate::ui::icons::{icon, VisualIcon, VisualIconSlot, MD};
use crate::ui::styled::{h_flex, v_flex, StyledExt};
use crate::ui::theme::{ActiveTheme, Theme, ThemeSwatch};

pub mod tabs;
pub use tabs::*;

type OnClick = Box<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>;

/// Optional active Settings content pane width (excluding any docked desktop sidebar),
/// set by the host before rendering Settings so responsive row stacking and swatch
/// columns reflect the actual reading pane width rather than the full window width.
#[derive(Clone, Copy, Debug)]
pub struct SettingsPaneWidth(pub f32);

impl gpui::Global for SettingsPaneWidth {}

pub fn set_settings_pane_width(width: Option<f32>, cx: &mut App) {
    match width {
        Some(w) => cx.set_global(SettingsPaneWidth(w)),
        None => {
            if cx.has_global::<SettingsPaneWidth>() {
                cx.remove_global::<SettingsPaneWidth>();
            }
        }
    }
}

pub fn settings_pane_width(window: &Window, cx: &App) -> f32 {
    cx.try_global::<SettingsPaneWidth>().map_or_else(|| f32::from(window.viewport_size().width), |g| g.0)
}

/// A spacing step at the interface size (`n` points at the default 13 px).
fn step(theme: &Theme, n: f32) -> Pixels {
    px((n * theme.ui_scale).round())
}

/// A muted category label over a run of [`NavItem`]s. The whole row folds the
/// section when [`Self::foldable`] is set.
#[derive(IntoElement)]
pub struct NavSection {
    id: ElementId,
    label: SharedString,
    collapsed: Option<bool>,
    on_toggle: Option<OnClick>,
    style: StyleRefinement,
}

impl NavSection {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self { id: id.into(), label: label.into(), collapsed: None, on_toggle: None, style: StyleRefinement::default() }
    }

    pub fn foldable(mut self, collapsed: bool, on_toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.collapsed = Some(collapsed);
        self.on_toggle = Some(Box::new(on_toggle));
        self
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
        let mut base = h_flex()
            .id(self.id)
            .flex_none()
            .w_full()
            .justify_between()
            .px(step(&theme, 8.))
            .pt(step(&theme, 14.))
            .pb(step(&theme, 4.))
            .text_size(theme.font_size.caption)
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(theme.colors.muted)
            .child(self.label)
            .when_some(self.collapsed, |d, collapsed| {
                let glyph = if collapsed { "chevron-right" } else { "chevron-down" };
                d.child(icon(glyph, f32::from(theme.control.icon_small), theme.colors.muted))
            })
            .when_some(self.on_toggle, |d, h| d.cursor_pointer().hover(|s| s.text_color(theme.colors.text)).on_click(h));
        base.style().refine(&self.style);
        base
    }
}

/// A sidebar entry: icon, label and an optional trailing element (a badge).
/// A short ink marker distinguishes the current destination from hover.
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
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        let icon_size = f32::from(theme.control.icon_medium);
        let compact = f32::from(window.viewport_size().width) < 720. * theme.ui_scale;
        let height = step(&theme, 30.).max(px(if compact { 42. } else { 28. }));
        h_flex()
            .id(self.id)
            .flex_none()
            .relative()
            .min_h(height)
            .px(step(&theme, 8.))
            .gap(step(&theme, 9.))
            .rounded(theme.radius.md)
            .cursor_pointer()
            .text_size(theme.font_size.body)
            .text_color(theme.colors.text)
            .when(self.selected, |d| {
                d.bg(theme.colors.row_selected)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(div().absolute().left_0().w(px(2.)).h(step(&theme, 14.)).rounded_full().bg(theme.colors.accent))
            })
            .when(!self.selected, |d| d.hover(|s| s.bg(theme.colors.hover)))
            .child(icon(self.icon, icon_size, if self.selected { theme.colors.accent } else { theme.colors.muted }))
            .child(div().flex_1().min_w_0().py(step(&theme, 4.)).child(self.label))
            .when_some(self.trailing, |d, t| d.child(t))
            .when_some(self.on_click, |d, h| d.on_click(h))
    }
}

/// A named section in the same reading column as the surrounding settings.
#[derive(IntoElement)]
pub struct SettingsGroup {
    title: Option<SharedString>,
    title_trailing: Option<AnyElement>,
    description: Option<SharedString>,
    footer: Option<SharedString>,
    rows: Vec<AnyElement>,
    shortcut_inset: Option<Pixels>,
    style: StyleRefinement,
}

impl SettingsGroup {
    pub fn new() -> Self {
        Self {
            title: None,
            title_trailing: None,
            description: None,
            footer: None,
            rows: Vec::new(),
            shortcut_inset: None,
            style: StyleRefinement::default(),
        }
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
        let has_header = self.title.is_some() || self.title_trailing.is_some();
        let header = has_header.then(|| {
            h_flex()
                .gap_2()
                .flex_wrap()
                .pb(step(&theme, 4.))
                .when_some(self.title, |d, t| d.child(div().text_size(theme.font_size.heading).font_weight(FontWeight::SEMIBOLD).child(t)))
                .when_some(self.title_trailing, |d, t| d.child(t))
        });
        let note =
            |text: SharedString| div().py(step(&theme, 3.)).text_size(theme.font_size.caption).text_color(theme.colors.muted).child(text);
        let rows = self.rows.into_iter().enumerate().map(|(ix, row)| {
            div()
                .min_w_0()
                .when(ix > 0, |d| match self.shortcut_inset {
                    None => d.border_t_1().border_color(theme.colors.divider),
                    // Reserve exactly the pixel formerly occupied by the full border.
                    Some(left) => {
                        d.relative().pt(px(1.)).child(div().absolute().top_0().left(left).right_0().h(px(1.)).bg(theme.colors.divider))
                    }
                })
                .child(row)
        });
        let mut base = v_flex()
            .w_full()
            .min_w_0()
            .flex_none()
            .when_some(header, |d, h| d.child(h))
            .when_some(self.description, |d, t| d.child(note(t)))
            .children(rows)
            .when_some(self.footer, |d, t| d.child(note(t)));
        base.style().refine(&self.style);
        base
    }
}

/// Shortcut groups keep a clear icon column on desktop. The same geometry
/// positions the label and starts the rule; wrapped bindings keep a full rule.
/// Callers supply the command, key controls, status and click handlers.
pub struct ShortcutList<'a> {
    theme: &'a Theme,
    compact: bool,
}

impl<'a> ShortcutList<'a> {
    pub fn new(theme: &'a Theme, compact: bool) -> Self {
        Self { theme, compact }
    }

    fn padding(&self) -> Pixels {
        px(4. * self.theme.ui_scale)
    }

    fn gap(&self) -> Pixels {
        self.theme.rem_size() * 0.5
    }

    pub fn group(&self, title: impl Into<SharedString>) -> SettingsGroup {
        let mut group = SettingsGroup::new().title(title);
        if !self.compact {
            // VisualIconSlot scales both the glyph and its 4px allowance.
            group.shortcut_inset = Some(self.padding() + px((MD + 4.) * self.theme.ui_scale) + self.gap());
        }
        group
    }

    /// An optional second line carries a hint and whether it is a warning.
    /// Return the existing interactive row, not a second click target.
    pub fn row(
        &self,
        id: impl Into<ElementId>,
        icon: VisualIcon,
        title: impl Into<SharedString>,
        description: Option<(SharedString, bool)>,
        recording: bool,
    ) -> HoverRow {
        let theme = self.theme;
        let k = theme.ui_scale;
        let title = title.into();
        let row = HoverRow::new(id)
            .h_flex()
            .gap(self.gap())
            .px(self.padding())
            .my(px(2. * k))
            .py_1()
            .when(self.compact, |d| d.flex_wrap())
            .when(recording, |d| d.bg(theme.colors.row_selected));
        let glyph = VisualIconSlot::new(icon).size(MD);
        if let Some((hint, warning)) = description {
            row.min_h(px(36. * k)).child(glyph).child(
                v_flex().flex_1().min_w_0().when(self.compact, |d| d.min_w(gpui::relative(0.76))).child(div().child(title)).child(
                    div()
                        .text_size(theme.font_size.xs)
                        .text_color(if warning { theme.colors.danger } else { theme.colors.muted })
                        .child(hint),
                ),
            )
        } else {
            row.min_h(px(30. * k)).child(
                h_flex()
                    .gap(self.gap())
                    .min_w_0()
                    .when(self.compact, |d| d.w_full())
                    .when(!self.compact, |d| d.flex_1())
                    .child(glyph)
                    .child(div().min_w_0().flex_1().child(title)),
            )
        }
    }

    /// Render one projected shortcut binding row (either a single-chord global
    /// shortcut or a multi-slot action shortcut) and emit typed [`ShortcutRowIntent`]s.
    pub fn binding_row(
        &self,
        row: ShortcutBindingRow,
        on_intent: impl Fn(ShortcutRowIntent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        self.binding_row_with_conflicts(row, &[], on_intent)
    }

    /// Mark individual keycaps without changing their hit areas or the existing
    /// whole-row warning mode. Indices are the same ones emitted by SelectSlot.
    pub fn binding_row_with_conflicts(
        &self,
        row: ShortcutBindingRow,
        conflicts: &[usize],
        on_intent: impl Fn(ShortcutRowIntent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let theme = self.theme;
        let touch = theme.control.medium.max(px(if self.compact { 36. } else { 24. }));
        let press_keys = row.press_keys_label;
        let recording_mark =
            || div().absolute().bottom(px(1.)).w(theme.control.icon_medium).h(px(2.)).rounded_full().bg(theme.colors.accent);
        let recording_chip = || {
            h_flex()
                .relative()
                .justify_center()
                .flex_none()
                .min_h(touch)
                .px(px(7.))
                .py(px(1.))
                .text_size(theme.font_size.xs)
                .text_color(theme.colors.link)
                .whitespace_nowrap()
                .child(press_keys)
                .child(recording_mark())
                .into_any_element()
        };

        let on_intent = Rc::new(on_intent);
        let controls: AnyElement = match row.controls {
            ShortcutControlsView::SingleKey { stroke, danger, recording, disabled_label } => {
                let chip: AnyElement = if recording {
                    recording_chip()
                } else if let Some(key) = stroke {
                    Keycap::new(key).border_color(danger.then(|| theme.colors.danger.opacity(0.6))).into_any_element()
                } else {
                    div().text_size(theme.font_size.xs).text_color(theme.colors.muted).child(disabled_label).into_any_element()
                };
                div().flex().items_center().justify_end().child(chip).into_any_element()
            }
            ShortcutControlsView::MultiKey { slots, add_id, adding, danger } => {
                let mut chips: Vec<AnyElement> = slots
                    .into_iter()
                    .map(|slot| {
                        let chip: AnyElement = if slot.recording {
                            recording_chip()
                        } else {
                            let warn = danger || conflicts.contains(&slot.index);
                            Keycap::new(slot.stroke).border_color(warn.then(|| theme.colors.danger.opacity(0.6))).into_any_element()
                        };
                        let handler = on_intent.clone();
                        let index = slot.index;
                        div()
                            .id(slot.id)
                            .cursor_pointer()
                            .min_h(touch)
                            .flex()
                            .items_center()
                            .child(chip)
                            .on_click(move |_, window, cx| {
                                cx.stop_propagation();
                                handler(ShortcutRowIntent::SelectSlot(index), window, cx);
                            })
                            .into_any_element()
                    })
                    .collect();
                let add_handler = on_intent.clone();
                chips.push(
                    Button::link(add_id, if adding { press_keys } else { "+" })
                        .when(adding, |b| b.variant(Variant::Plain).relative().text_color(theme.colors.link).child(recording_mark()))
                        .min_h(touch)
                        .min_w(touch)
                        .on_click(move |_, window, cx| {
                            cx.stop_propagation();
                            add_handler(ShortcutRowIntent::AddBinding, window, cx);
                        })
                        .into_any_element(),
                );
                let controls_width = gpui::relative(0.6);
                h_flex()
                    .min_w_0()
                    .flex_wrap()
                    .when(!self.compact, |d| d.justify_end().max_w(controls_width))
                    .when(self.compact, |d| d.flex_1())
                    // A two-line label can otherwise share the first line with
                    // a zero-width key group. Wrap the keys and reset together.
                    .when(self.compact && !conflicts.is_empty(), |d| d.min_w(controls_width))
                    .gap_1()
                    .children(chips)
                    .into_any_element()
            }
        };

        let reset_handler = on_intent.clone();
        let row_handler = on_intent;
        self.row(row.id, row.icon, row.title, row.subtitle, row.recording)
            .when_some(row.warning_note, |d, msg| d.child(div().text_size(theme.font_size.xs).text_color(theme.colors.danger).child(msg)))
            .child(controls)
            .child(div().flex_none().size(touch).when_some(row.reset_id, |d, reset_id| {
                d.child(IconButton::new(reset_id, "rotate-ccw").size(touch).color(theme.colors.muted).on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    reset_handler(ShortcutRowIntent::Reset, window, cx);
                }))
            }))
            .on_click(move |_, window, cx| row_handler(ShortcutRowIntent::ToggleRow, window, cx))
            .into_any_element()
    }

    /// Muted empty-state message shown when a shortcut search matches no bindings.
    pub fn empty_state(&self, message: impl Into<SharedString>) -> AnyElement {
        div().px_2().py_4().text_color(self.theme.colors.muted).child(message.into()).into_any_element()
    }

    /// Sticky header (hint, optional reset-all action, and search box) above the
    /// scrollable shortcut list body.
    pub fn page_frame(
        &self,
        hint: SharedString,
        reset_all_label: Option<&'static str>,
        search: Entity<TextField>,
        scroll: &ScrollHandle,
        body: AnyElement,
        on_reset_all: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let theme = self.theme;
        let k = theme.ui_scale;
        let narrow = self.compact;
        let header_row = h_flex()
            .w_full()
            .max_w(px(760. * k))
            .mx_auto()
            .when(narrow, |d| d.flex_col().items_start())
            .justify_between()
            .pt(px(16. * k))
            .pb(px(12. * k))
            .gap_3()
            .child(
                div().when(!narrow, |d| d.flex_1()).min_w_0().text_size(theme.font_size.caption).text_color(theme.colors.muted).child(hint),
            )
            .child(
                h_flex()
                    .when(narrow, |d| d.w_full().flex_wrap())
                    .gap_2()
                    .when_some(reset_all_label, |d, label| d.child(Button::link("reset-all", label).on_click(on_reset_all)))
                    .child(div().when(narrow, |d| d.w_full()).when(!narrow, |d| d.w(px(210. * k))).child(search)),
            );
        v_flex()
            .size_full()
            .child(div().flex_none().w_full().px(px(20. * k)).divider_b(theme).child(header_row))
            .child(ScrollArea::new("settings-bar", scroll, body).flex_1().min_h_0())
            .into_any_element()
    }
}

/// One projected keycap slot in a multi-binding shortcut row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortcutKeySlot {
    pub id: SharedString,
    pub index: usize,
    pub stroke: SharedString,
    pub recording: bool,
}

/// Projected trailing controls for a [`ShortcutBindingRow`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShortcutControlsView {
    SingleKey { stroke: Option<SharedString>, danger: bool, recording: bool, disabled_label: SharedString },
    MultiKey { slots: Vec<ShortcutKeySlot>, add_id: SharedString, adding: bool, danger: bool },
}

/// Typed interaction intent emitted by [`ShortcutList::binding_row`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShortcutRowIntent {
    ToggleRow,
    SelectSlot(usize),
    AddBinding,
    Reset,
}

/// Pure display projection of one row inside the Shortcuts settings tab.
pub struct ShortcutBindingRow {
    pub id: SharedString,
    pub icon: VisualIcon,
    pub title: SharedString,
    pub subtitle: Option<(SharedString, bool)>,
    pub warning_note: Option<SharedString>,
    pub recording: bool,
    pub controls: ShortcutControlsView,
    pub reset_id: Option<SharedString>,
    pub press_keys_label: &'static str,
}

/// A resolved sample. The host chooses the order, selection and stable keys.
pub struct ThemeSample {
    pub id: SharedString,
    pub key: &'static str,
    pub name: &'static str,
    pub swatch: ThemeSwatch,
    pub eye_care: Option<&'static str>,
    pub selected: bool,
}

pub struct ThemePick(pub &'static str);

/// A miniature outline, not a snapshot of a document. The child markers
/// align with the title ink; the rule hangs from the title marker.
struct SampleGrid {
    height: Pixels,
    line: Pixels,
    dot: Pixels,
    child_dot: Pixels,
    gap: Pixels,
    pad: Pixels,
}

impl SampleGrid {
    fn new(theme: &Theme) -> Self {
        Self {
            height: step(theme, 52.),
            line: step(theme, 12.),
            dot: step(theme, 6.),
            child_dot: step(theme, 4.),
            gap: step(theme, 5.),
            pad: step(theme, 3.),
        }
    }

    fn indent(&self) -> Pixels {
        self.dot + self.gap - self.child_dot * 0.5 - self.pad
    }

    fn guide(&self) -> (Pixels, Pixels, Pixels) {
        let left = px(f32::from(self.dot * 0.5).floor());
        let top = (self.line + self.dot) * 0.5 + self.pad;
        (left, top, self.line * 0.5)
    }

    fn preview(&self, theme: &Theme, sample: &ThemeSample) -> gpui::Div {
        let swatch = sample.swatch;
        let heading = h_flex()
            .h(self.line)
            .gap(self.gap)
            .child(div().flex_none().size(self.dot).rounded_full().bg(swatch.accent))
            .child(div().flex_1().min_w_0().max_w(step(theme, 60.)).h(step(theme, 3.)).rounded_full().bg(swatch.text));
        let child = |first: bool| {
            let ink = if first { swatch.text } else { swatch.muted };
            h_flex()
                .w_full()
                .max_w(step(theme, 84.))
                .h(self.line)
                .px(self.pad)
                .gap(self.gap)
                .when(first, |row| row.bg(swatch.elevated).rounded(theme.radius.sm))
                .child(div().flex_none().size(self.child_dot).rounded_full().bg(swatch.muted))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(div().w(gpui::relative(if first { 1. } else { 0.64 })).h(step(theme, 2.)).rounded_full().bg(ink)),
                )
        };
        // Only the two strokes shrink. Keep an independent gap before
        // the badge, even when its label is wider than the illustration.
        let children = h_flex()
            .pl(self.indent())
            .gap(self.gap)
            .child(v_flex().flex_1().min_w_0().overflow_hidden().child(child(true)).child(child(false)))
            .when_some(sample.eye_care, |row, label| row.child(Badge::new(label).color(swatch.accent).flex_none().whitespace_nowrap()));
        let (left, top, bottom) = self.guide();
        let guide = div().absolute().left(left).top(top).bottom(bottom).w(px(1.)).bg(swatch.border);
        v_flex()
            .w_full()
            .h(self.height)
            .rounded(theme.radius.md)
            .overflow_hidden()
            .bg(swatch.bg)
            .border_1()
            .border_color(swatch.border)
            .px(step(theme, 8.))
            .justify_center()
            .child(v_flex().relative().gap(self.pad).child(heading).child(children).child(guide))
    }
}

/// One set of uniformly sized slots, including a short final row.
pub struct ThemeGallery<'a> {
    theme: &'a Theme,
    columns: usize,
}

impl<'a> ThemeGallery<'a> {
    pub fn new(theme: &'a Theme, columns: usize) -> Self {
        Self { theme, columns: columns.max(1) }
    }

    /// Bind by key rather than by label or filtered position. The entire
    /// sample, including its caption, remains a single click target.
    pub fn render<H>(self, entries: impl IntoIterator<Item = ThemeSample>, bind: impl Fn(ThemePick) -> H) -> gpui::Div
    where
        H: Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    {
        let theme = self.theme;
        let k = theme.ui_scale;
        let slot = gpui::relative(1. / self.columns as f32);
        let grid = SampleGrid::new(theme);
        div().flex().w_full().flex_wrap().children(entries.into_iter().map(|sample| {
            let preview = grid.preview(theme, &sample);
            let active = sample.selected;
            v_flex()
                .id(sample.id)
                .w(slot)
                .min_w_0()
                .p(px(4. * k))
                .gap(px(5. * k))
                .rounded(theme.radius.md)
                .cursor_pointer()
                .hover(|s| s.bg(theme.colors.hover))
                .child(preview)
                .child(
                    h_flex()
                        .min_w_0()
                        .gap(px(3. * k))
                        .text_size(theme.font_size.caption)
                        .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                        .text_color(theme.colors.text)
                        .child(div().flex_1().truncate_line().child(sample.name))
                        .when(active, |d| d.child(icon("check", f32::from(theme.control.icon_small), theme.colors.accent))),
                )
                .on_click(bind(ThemePick(sample.key)))
        }))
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
    compact_control: bool,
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
            compact_control: false,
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

    /// A short value or toggle can share a line with the label even on phones.
    pub fn inline_control(mut self, control: impl IntoElement) -> Self {
        self.compact_control = true;
        self.control(control)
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
        let narrow = settings_pane_width(window, cx) < 580. * theme.ui_scale;
        let stacked = self.stacked || (narrow && self.control.is_some() && !self.compact_control);
        let has_text = self.title.is_some() || !self.description.is_empty() || !self.children.is_empty();
        let text = has_text.then(|| {
            v_flex()
                .when(!stacked, |d| d.flex_1())
                .min_w_0()
                .gap(step(&theme, 3.))
                .when_some(self.title, |d, t| d.child(div().font_weight(FontWeight::MEDIUM).text_color(theme.colors.text).child(t)))
                .children(
                    self.description
                        .into_iter()
                        .map(|line| div().text_size(theme.font_size.caption).text_color(theme.colors.muted).child(line)),
                )
                .children(self.children)
        });
        let mut base = if stacked {
            v_flex().gap(step(&theme, 8.)).when_some(text, |d, t| d.child(t)).when_some(self.control, |d, c| d.child(c))
        } else {
            h_flex()
                .gap(step(&theme, if narrow { 12. } else { 24. }))
                .when_some(text, |d, t| d.child(t))
                .when_some(self.control, |d, c| d.child(div().flex_none().flex().justify_end().max_w(gpui::relative(0.60)).child(c)))
        };
        base = base.min_w_0().py(step(&theme, 12.)).text_size(theme.font_size.body);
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
        h_flex()
            .id(self.id)
            .flex_none()
            .min_h(px(36.))
            .min_w(px(40.))
            .justify_end()
            .cursor_pointer()
            .child(Toggle::new(self.on))
            .when_some(self.on_click, |d, h| d.on_click(h))
    }
}

/// Below this width, giving the Settings sidebar a permanent column squeezes the form.
pub fn compact_settings_layout(width: f32, scale: f32) -> bool {
    width < 720. * scale
}

/// Step forward or backward through visible Settings destinations, clamping at both edges.
pub fn stepped_nav_tab<Id: Copy + PartialEq>(matches: &[Id], current: Id, backwards: bool) -> Option<Id> {
    if matches.is_empty() {
        return None;
    }
    let next = match matches.iter().position(|&id| id == current) {
        Some(i) if backwards => i.saturating_sub(1),
        Some(i) => (i + 1).min(matches.len() - 1),
        None if backwards => matches.len() - 1,
        None => 0,
    };
    Some(matches[next])
}

/// A tab's scrolling body: standard page padding and max reading width around a column of groups.
pub fn settings_tab_body(
    id: &'static str,
    scroll: &ScrollHandle,
    theme: &Theme,
    groups: impl IntoIterator<Item = AnyElement>,
) -> AnyElement {
    let k = theme.ui_scale;
    div()
        .id(id)
        .size_full()
        .overflow_y_scroll()
        .track_scroll(scroll)
        .px(px(20. * k))
        .pt(px(10. * k))
        .text_size(theme.font_size.body)
        .child(v_flex().w_full().max_w(px(760. * k)).mx_auto().pb(px(40. * k)).gap(px(20. * k)).children(groups))
        .into_any_element()
}

/// Full-height Paper Settings navigation sidebar rendered inside `PageHost` alongside
/// `SettingsPage`, sharing [`SidebarRail`]'s width, recessed desk surface, Paper tab
/// selection with inner bookmark spine, mountain landscape, and bottom tool dock.
pub struct SettingsSidebar<'a, Id> {
    pub width: f32,
    pub sections: Vec<SettingsNavSection<Id>>,
    pub active_tab: Id,
    pub cursor_tab: Option<Id>,
    pub empty_label: &'static str,
    pub reveal_active: bool,
    pub search_field: Entity<TextField>,
    pub scroll: &'a ScrollHandle,
    pub dock: SidebarDockChrome,
}

impl<Id: Copy + PartialEq + 'static> SettingsSidebar<'_, Id> {
    pub fn paint(
        self,
        theme: Theme,
        on_select_tab: impl Fn(Id, &mut Window, &mut App) + 'static,
        on_toggle_section: impl Fn(&'static str, &mut Window, &mut App) + 'static,
        on_dock: impl Fn(DockIntent, &mut Window, &mut App) + 'static,
    ) -> (gpui::Stateful<gpui::Div>, bool) {
        let rail = SidebarRail::for_theme(self.width, theme);
        let k = theme.ui_scale;
        let on_select = Rc::new(on_select_tab);
        let on_toggle = Rc::new(on_toggle_section);
        let mut revealed = false;
        let mut rows: Vec<AnyElement> = Vec::new();

        for section in self.sections {
            if section.items.is_empty() {
                continue;
            }
            let toggle = Rc::clone(&on_toggle);
            let section_id = section.id;
            rows.push(rail.section_heading(
                SharedString::from(format!("settings-nav-sec-{section_id}")),
                section.title,
                section.collapsed,
                theme,
                move |window, cx| toggle(section_id, window, cx),
            ));
            if section.collapsed == Some(true) {
                continue;
            }
            for item in section.items {
                let tab_id = item.tab;
                if tab_id == self.active_tab && self.reveal_active {
                    self.scroll.scroll_to_item(rows.len());
                    revealed = true;
                }
                let pick = Rc::clone(&on_select);
                let trailing = item.badge.map(|badge| Badge::new(badge).into_any_element());
                rows.push(rail.nav_item(
                    item.element_id,
                    item.icon,
                    item.label,
                    trailing,
                    tab_id == self.active_tab,
                    self.cursor_tab == Some(tab_id),
                    theme,
                    move |window, cx| pick(tab_id, window, cx),
                ));
            }
        }

        if rows.is_empty() {
            rows.push(
                div()
                    .pl(px(10. * k))
                    .pr(px(14. * k))
                    .py(px(12. * k))
                    .text_size(theme.font_size.caption)
                    .text_color(theme.colors.muted)
                    .child(self.empty_label)
                    .into_any_element(),
            );
        }

        let list = v_flex()
            .id("settings-nav")
            .track_scroll(self.scroll)
            .w_full()
            .size_full()
            .overflow_y_scroll()
            .pl(px(8. * k))
            .pt(px(4. * k))
            .pb(px(8. * k))
            .children(rows)
            .into_any_element();

        let panel = rail.custom_panel(
            "settings-sidebar",
            self.search_field.into_any_element(),
            "settings-nav-bar",
            self.scroll,
            list,
            self.dock,
            theme,
            on_dock,
        );
        (panel, revealed)
    }
}

/// Content pane frame for the active Settings tab when its navigation sidebar is
/// hosted by `PageHost`: centers the active tab heading and scrollable tab body on
/// the shared 760-unit reading column without rendering a second sidebar.
pub fn settings_content_pane(
    active_label: Option<SharedString>,
    body: AnyElement,
    body_scroll: &ScrollHandle,
    self_scrolling_body: bool,
    theme: &Theme,
) -> gpui::Div {
    settings_content_pane_with_motion(active_label, body, body_scroll, self_scrolling_body, theme, MotionFrame::SETTLED)
}

/// The heading, navigation and their hit targets never move or fade.
pub fn settings_content_pane_with_motion(
    active_label: Option<SharedString>,
    body: AnyElement,
    body_scroll: &ScrollHandle,
    self_scrolling_body: bool,
    theme: &Theme,
    frame: MotionFrame,
) -> gpui::Div {
    let k = theme.ui_scale;
    let wrapped =
        if self_scrolling_body { body } else { ScrollArea::new("settings-bar", body_scroll, body).size_full().into_any_element() };
    v_flex()
        .w_full()
        .h_full()
        .min_w_0()
        .min_h_0()
        .when_some(active_label, |d, selected_title| {
            let title_el = div()
                .font_family(theme.fonts.heading)
                .text_size(theme.font_size.display)
                .font_weight(FontWeight::BOLD)
                .text_color(theme.colors.text)
                .child(selected_title);
            d.child(
                div()
                    .flex_none()
                    .w_full()
                    .px(px(20. * k))
                    .child(h_flex().w_full().max_w(px(760. * k)).mx_auto().pt(px(16. * k)).pb(px(6. * k)).gap(px(8. * k)).child(title_el)),
            )
        })
        .child(settings_form(wrapped, frame))
}

fn settings_form(content: AnyElement, frame: MotionFrame) -> gpui::Div {
    apply_enter_motion(v_flex().relative().flex_1().min_h_0(), frame, MotionAxis::None).child(content)
}

/// One projected destination in the Settings navigation rail.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsNavItem<Id> {
    pub tab: Id,
    pub element_id: SharedString,
    pub icon: &'static str,
    pub label: SharedString,
    pub badge: Option<SharedString>,
}

/// One projected category section in the Settings navigation rail.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SettingsNavSection<Id> {
    pub id: &'static str,
    pub title: SharedString,
    /// Whether the section shows only its heading; `None` makes the heading static.
    pub collapsed: Option<bool>,
    pub items: Vec<SettingsNavItem<Id>>,
}

/// Typed navigation intent emitted by [`SettingsShell`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsShellIntent<Id> {
    SelectTab(Id),
    ToggleSection(&'static str),
    ToggleCompactNav,
}

/// Responsive two-column / compact-picker Settings shell. The host projects visible
/// navigation sections and active tab content, and owns routing, search matching,
/// and persistence.
pub struct SettingsShell<'a, Id> {
    pub sections: Vec<SettingsNavSection<Id>>,
    pub active_tab: Id,
    pub active_label: Option<SharedString>,
    pub heading_label: &'static str,
    pub back_label: &'static str,
    pub empty_label: &'static str,
    pub side_pad: f32,
    pub max_width: Option<f32>,
    pub compact_navigation_open: bool,
    pub reveal_active: bool,
    pub search_field: Entity<TextField>,
    pub navigation_scroll: &'a ScrollHandle,
    pub body_scroll: &'a ScrollHandle,
    pub self_scrolling_body: bool,
}

impl<Id: Copy + PartialEq + 'static> SettingsShell<'_, Id> {
    /// Paint the Settings shell and return `(element, did_reveal_active)` so the host
    /// can clear its one-shot reveal flag when the selected tab is scrolled into view.
    pub fn paint(
        self,
        content: Option<AnyElement>,
        window: &Window,
        cx: &App,
        on_intent: impl Fn(SettingsShellIntent<Id>, &mut Window, &mut App) + 'static,
    ) -> (gpui::Div, bool) {
        self.paint_with_tab_motion(content, MotionFrame::SETTLED, window, cx, on_intent)
    }

    /// Apply the same form-only entrance as the shared-sidebar layout.
    pub fn paint_with_tab_motion(
        self,
        content: Option<AnyElement>,
        frame: MotionFrame,
        window: &Window,
        cx: &App,
        on_intent: impl Fn(SettingsShellIntent<Id>, &mut Window, &mut App) + 'static,
    ) -> (gpui::Div, bool) {
        let theme = cx.theme();
        let k = theme.ui_scale;
        let compact = compact_settings_layout(f32::from(window.viewport_size().width), k);
        let navigation_open = compact && self.compact_navigation_open;
        let on_intent = Rc::new(on_intent);
        let mut revealed = false;

        let mut nav: Vec<AnyElement> = Vec::new();
        for section in self.sections {
            if section.items.is_empty() {
                continue;
            }
            let section_id = section.id;
            let toggle = on_intent.clone();
            nav.push(
                NavSection::new(SharedString::from(format!("settings-nav-sec-{section_id}")), section.title)
                    .when_some(section.collapsed, |d, collapsed| {
                        d.foldable(collapsed, move |_, window, cx| toggle(SettingsShellIntent::ToggleSection(section_id), window, cx))
                    })
                    .into_any_element(),
            );
            if section.collapsed == Some(true) {
                continue;
            }
            for item in section.items {
                let tab_id = item.tab;
                if tab_id == self.active_tab && self.reveal_active && (!compact || navigation_open) {
                    self.navigation_scroll.scroll_to_item(nav.len());
                    revealed = true;
                }
                let pick = on_intent.clone();
                nav.push(
                    NavItem::new(item.element_id, item.icon, item.label)
                        .selected(tab_id == self.active_tab)
                        .when_some(item.badge, |d, badge| d.trailing(Badge::new(badge)))
                        .on_click(move |_, window, cx| pick(SettingsShellIntent::SelectTab(tab_id), window, cx))
                        .into_any_element(),
                );
            }
        }
        if nav.is_empty() {
            nav.push(
                div()
                    .px(px(8. * k))
                    .py(px(12. * k))
                    .text_size(theme.font_size.caption)
                    .text_color(theme.colors.muted)
                    .child(self.empty_label)
                    .into_any_element(),
            );
        }

        let side_pad = self.side_pad;
        let sidebar = v_flex()
            .when(compact, |d| d.w_full().flex_1().min_h_0().px(px((16. * k).min(20.))))
            .when(!compact, |d| d.w(px(side_pad + 218. * k)).flex_none().h_full().pl(px(side_pad)).pr(px(10. * k)))
            .child(div().when(!compact, |d| d.pr(px(12. * k))).pt(px(16. * k)).pb(px(6. * k)).child(self.search_field))
            .child(
                v_flex()
                    .id("settings-nav")
                    .track_scroll(self.navigation_scroll)
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .when(!compact, |d| d.pr(px(12. * k)))
                    .pb(px(12. * k))
                    .gap(px(2. * k))
                    .children(nav),
            );

        let active_label = self.active_label;
        let compact_bar = compact.then(|| {
            let label: SharedString =
                if navigation_open { self.back_label.into() } else { active_label.clone().unwrap_or_else(|| self.heading_label.into()) };
            let toggle = on_intent.clone();
            h_flex().flex_none().w_full().px(px(10.)).py(px(3.)).border_b_1().border_color(theme.colors.divider).child(
                Button::plain("settings-compact-sections", label)
                    .w_full()
                    .min_h(px(42.))
                    .when(navigation_open, |d| d.icon("chevron-left").justify_start())
                    .when(!navigation_open, |d| {
                        d.justify_between().font_weight(FontWeight::SEMIBOLD).child(icon("chevron-down", 13. * k, theme.colors.muted))
                    })
                    .on_click(move |_, window, cx| toggle(SettingsShellIntent::ToggleCompactNav, window, cx)),
            )
        });

        let wrapped_content = content.map(|body| {
            if self.self_scrolling_body {
                body
            } else {
                ScrollArea::new("settings-bar", self.body_scroll, body).size_full().into_any_element()
            }
        });

        let body = div()
            .w_full()
            .when_some(self.max_width, |d, max| d.max_w(px(max)))
            .h_full()
            .flex()
            .when(compact, |d| d.flex_col())
            .when_some(compact_bar, |d, bar| d.child(bar))
            .when(!compact || navigation_open, |d| d.child(sidebar))
            .when_some(wrapped_content, |d, content| {
                d.child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .when(!compact, |d| d.h_full())
                        .when_some(active_label.filter(|_| !compact), |d, selected_title| {
                            d.child(
                                h_flex()
                                    .flex_none()
                                    .px(px(20. * k))
                                    .pt(px(18. * k))
                                    .pb(px(6. * k))
                                    .gap(px(8. * k))
                                    .text_size(theme.font_size.display)
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(theme.colors.text)
                                    .child(selected_title),
                            )
                        })
                        .child(settings_form(content, frame)),
                )
            });

        (body, revealed)
    }
}

/// Visual tone of a projected sync status card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncStatusTone {
    Idle,
    Active,
    Problem,
}

/// Pure display projection of the Sync connection status block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncStatusView {
    pub icon: &'static str,
    pub tone: SyncStatusTone,
    pub title: SharedString,
    pub time: Option<SharedString>,
    pub detail: Option<SharedString>,
    pub store_action_label: Option<&'static str>,
}

impl SyncStatusView {
    pub fn paint(self, theme: &Theme, on_open_store: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> AnyElement {
        let color = match self.tone {
            SyncStatusTone::Idle => theme.colors.muted,
            SyncStatusTone::Active => theme.colors.accent,
            SyncStatusTone::Problem => theme.colors.danger,
        };
        div()
            .flex()
            .items_start()
            .gap_3()
            .py_1()
            .child(h_flex().flex_none().h(px(20.)).child(icon(self.icon, MD, color)))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_0p5()
                    .child(
                        h_flex()
                            .justify_between()
                            .flex_wrap()
                            .gap_2()
                            .min_h(px(20.))
                            .child(
                                div()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(if self.tone == SyncStatusTone::Problem { theme.colors.danger } else { theme.colors.text })
                                    .child(self.title),
                            )
                            .when_some(self.time, |d, time| {
                                d.child(div().flex_none().text_size(theme.font_size.caption).text_color(theme.colors.muted).child(time))
                            }),
                    )
                    .when_some(self.detail, |d, detail| {
                        d.child(div().text_size(theme.font_size.caption).text_color(theme.colors.muted).child(detail))
                    })
                    .when_some(self.store_action_label, |d, label| {
                        d.child(div().pt_1p5().child(Button::secondary("open-app-store", label).on_click(on_open_store)))
                    }),
            )
            .into_any_element()
    }
}

/// Hero header for the About settings tab: application name in display type
/// paired on the same baseline with a muted version prefix and selectable/custom
/// version element.
#[derive(IntoElement)]
pub struct AboutHero {
    app_name: SharedString,
    version_prefix: SharedString,
    version: AnyElement,
}

impl AboutHero {
    pub fn new(app_name: impl Into<SharedString>, version_prefix: impl Into<SharedString>, version: impl IntoElement) -> Self {
        Self { app_name: app_name.into(), version_prefix: version_prefix.into(), version: version.into_any_element() }
    }
}

impl RenderOnce for AboutHero {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let theme = cx.theme();
        h_flex()
            .flex_wrap()
            .min_w_0()
            .gap_3()
            .items_baseline()
            .child(
                div().text_size(theme.font_size.display).font_weight(FontWeight::BOLD).text_color(theme.colors.text).child(self.app_name),
            )
            .child(
                h_flex()
                    .gap_1p5()
                    .text_size(theme.font_size.caption)
                    .text_color(theme.colors.muted)
                    .child(self.version_prefix)
                    .child(self.version),
            )
    }
}

/// Monospaced [`CodeBlock`] with a top-right copy [`IconButton`] (`"{id}-copy"`).
#[derive(IntoElement)]
pub struct CopyableCodeBlock {
    copy_id: ElementId,
    mono_font: Option<SharedString>,
    content: AnyElement,
    on_copy: Option<OnClick>,
}

impl CopyableCodeBlock {
    pub fn new(id: impl Into<SharedString>, content: impl IntoElement) -> Self {
        let id = id.into();
        Self {
            copy_id: SharedString::from(format!("{id}-copy")).into(),
            mono_font: None,
            content: content.into_any_element(),
            on_copy: None,
        }
    }

    pub fn font_family(mut self, font: impl Into<SharedString>) -> Self {
        self.mono_font = Some(font.into());
        self
    }

    pub fn on_copy(mut self, handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.on_copy = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for CopyableCodeBlock {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let mut block = CodeBlock::new().pr(px(36.));
        if let Some(font) = self.mono_font {
            block = block.font_family(font);
        }
        let mut copy = IconButton::new(self.copy_id, "copy");
        if let Some(handler) = self.on_copy {
            copy = copy.on_click(handler);
        }
        div().relative().child(block.child(self.content)).child(div().absolute().top(px(4.)).right(px(4.)).child(copy))
    }
}

/// Typed action intent emitted by a [`LostCopyCard`] / [`SyncConflictView`] row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncConflictIntent {
    Restore(usize),
    Dismiss(usize),
}

/// Pure display projection of one sync conflict / overwritten copy card.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SyncConflictView {
    pub index: usize,
    pub summary: SharedString,
    pub excerpt: SharedString,
    pub restore_label: &'static str,
    pub dismiss_label: &'static str,
}

/// Card element rendering one overwritten sync conflict copy with Restore and
/// Dismiss link actions inside a [`SettingRow`].
#[derive(IntoElement)]
pub struct LostCopyCard {
    view: SyncConflictView,
    on_intent: Option<Rc<dyn Fn(SyncConflictIntent, &mut Window, &mut App) + 'static>>,
}

impl LostCopyCard {
    pub fn new(view: SyncConflictView) -> Self {
        Self { view, on_intent: None }
    }

    pub fn on_intent(mut self, handler: impl Fn(SyncConflictIntent, &mut Window, &mut App) + 'static) -> Self {
        self.on_intent = Some(Rc::new(handler));
        self
    }

    pub fn into_row(self) -> SettingRow {
        let ix = self.view.index;
        let on_restore = self.on_intent.clone();
        let on_dismiss = self.on_intent;
        SettingRow::untitled().description(self.view.summary).child(CodeBlock::new().child(self.view.excerpt)).child(
            div()
                .flex()
                .flex_wrap()
                .gap_3()
                .child(
                    Button::link(("lost-restore", ix), self.view.restore_label)
                        .when_some(on_restore, |b, cb| b.on_click(move |_, window, cx| cb(SyncConflictIntent::Restore(ix), window, cx))),
                )
                .child(
                    Button::link(("lost-dismiss", ix), self.view.dismiss_label)
                        .when_some(on_dismiss, |b, cb| b.on_click(move |_, window, cx| cb(SyncConflictIntent::Dismiss(ix), window, cx))),
                ),
        )
    }
}

impl RenderOnce for LostCopyCard {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        self.into_row()
    }
}

/// Render one projected sync conflict copy inside a [`SettingRow`].
pub fn sync_conflict_row(view: SyncConflictView, on_intent: impl Fn(SyncConflictIntent, &mut Window, &mut App) + 'static) -> SettingRow {
    LostCopyCard::new(view).on_intent(on_intent).into_row()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::{ThemeOptions, ThemeRegistry, UI_SIZES};

    #[test]
    fn only_unwrapped_shortcut_groups_start_rules_at_the_label() {
        let registry = ThemeRegistry::builtin();
        assert_eq!(SettingsGroup::new().shortcut_inset, None);
        for ui_size in UI_SIZES {
            for dark in [false, true] {
                let theme = registry.resolve(&ThemeOptions { ui_size, dark, ..Default::default() });
                let list = ShortcutList::new(&theme, false);
                let left = list.group("Editing").shortcut_inset.unwrap();
                let slot = px(MD * theme.ui_scale + 4. * theme.ui_scale);
                assert_eq!(left, px(4. * theme.ui_scale) + slot + theme.rem_size() * 0.5);
                if ui_size == 13 {
                    assert_eq!(left, px(32.));
                }
                assert_eq!(ShortcutList::new(&theme, true).group("Editing").shortcut_inset, None);
            }
        }
    }

    #[test]
    fn sample_rule_clears_the_parent_and_tracks_both_child_rows() {
        let registry = ThemeRegistry::builtin();
        for ui_size in UI_SIZES {
            let theme = registry.resolve(&ThemeOptions { ui_size, ..Default::default() });
            let grid = SampleGrid::new(&theme);
            assert_eq!(grid.height, px((52. * theme.ui_scale).round()));
            let stack = grid.line * 3. + grid.pad;
            assert!(stack + px(2.) <= grid.height);
            assert!(grid.line * 2. >= theme.control.icon_medium);
            let (left, top, bottom) = grid.guide();
            assert!(top > (grid.line + grid.dot) * 0.5);
            assert!(top < grid.line + grid.pad + grid.line * 0.5);
            assert_eq!(stack - bottom, grid.line * 2.5 + grid.pad);
            assert!(left + px(1.) < grid.indent());
            assert_eq!(grid.indent() + grid.pad + grid.child_dot * 0.5, grid.dot + grid.gap);
        }
    }

    #[test]
    fn identical_captions_bind_distinct_keys_in_the_given_order() {
        fn ignore(_: &ClickEvent, _: &mut Window, _: &mut App) {}
        let registry = ThemeRegistry::builtin();
        let theme = registry.resolve(&ThemeOptions::default());
        let swatch = registry.themes()[0].swatch;
        let sample =
            |key: &'static str, selected| ThemeSample { id: SharedString::from(key), key, name: "Paper", swatch, eye_care: None, selected };
        let bound = std::cell::RefCell::new(Vec::new());
        let entries = [sample("second", false), sample("first", true)];
        let _gallery = ThemeGallery::new(&theme, 4).render(entries, |ThemePick(key)| {
            bound.borrow_mut().push(key);
            ignore
        });
        assert_eq!(bound.into_inner(), ["second", "first"]);
    }

    #[test]
    fn compact_layout_and_stepped_navigation_are_pure_ui_helpers() {
        assert!(compact_settings_layout(390., 1.));
        assert!(!compact_settings_layout(720., 1.));
        assert!(compact_settings_layout(850., 1.25));
        assert!(!compact_settings_layout(900., 1.25));

        let tabs = [10usize, 20, 30];
        assert_eq!(stepped_nav_tab(&tabs, 10, true), Some(10));
        assert_eq!(stepped_nav_tab(&tabs, 10, false), Some(20));
        assert_eq!(stepped_nav_tab(&tabs, 30, false), Some(30));
        assert_eq!(stepped_nav_tab(&tabs, 99, false), Some(10));
        assert_eq!(stepped_nav_tab::<usize>(&[], 10, false), None);
    }
}
