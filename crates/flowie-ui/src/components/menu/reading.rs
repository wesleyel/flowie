//! Keyboard- and pointer-navigable reading menus (bullet context menu and
//! inline text format menu) driven by plain row/strip projections.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    anchored, deferred, div, point, prelude::*, px, size, Anchor, AnyElement, App, Bounds, Context, ElementId, FocusHandle, FontWeight,
    KeyDownEvent, MouseDownEvent, Pixels, Point, Render, ScrollHandle, SharedString, Size, Window,
};

use super::{MenuCard, MenuCell, MenuItem, MenuSeparator, MENU_FADE_H};
use crate::components::controls::Shortcut;
use crate::ui::anim::{MotionAxis, MotionFrame};
use crate::ui::icons::{icon, VisualIcon, VisualIconSlot, SM};
use crate::ui::styled::{h_flex, v_flex};
use crate::ui::theme::{ActiveTheme, Theme};

pub type MenuKey = (&'static str, usize);

/// Target visible row cap (~12 visible rows before scrolling kicks in).
pub const MAX_VISIBLE_MENU_ROWS: f32 = 12.0;
/// Window margin kept clear around docked reading menus.
pub const MENU_WINDOW_MARGIN: f32 = 8.0;
/// Breathing gap kept between the clicked row bounds and the menu edge so the row is never covered.
pub const MENU_ROW_GAP: f32 = 4.0;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MenuCursor {
    pub active: Option<MenuKey>,
    pub hover: Option<MenuKey>,
}

impl MenuCursor {
    pub fn current(self) -> Option<MenuKey> {
        self.active.or(self.hover)
    }

    pub fn set_hover(&mut self, key: MenuKey, hovered: bool) -> bool {
        let next_hover = if hovered { Some(key) } else { self.hover.filter(|&id| id != key) };
        let next_active = if hovered { None } else { self.active };
        if self.hover != next_hover || self.active != next_active {
            self.hover = next_hover;
            self.active = next_active;
            true
        } else {
            false
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MenuChoice<T> {
    pub key: MenuKey,
    pub row: usize,
    pub token: T,
}

pub fn step<T>(actions: &[MenuChoice<T>], selected: Option<MenuKey>, key: &str, shift: bool) -> Option<usize> {
    let end = actions.len().checked_sub(1)?;
    let current = selected.and_then(|id| actions.iter().position(|c| c.key == id));
    match key {
        "home" => return Some(0),
        "end" => return Some(end),
        "tab" if shift => return Some(current.map_or(end, |ix| ix.checked_sub(1).unwrap_or(end))),
        "tab" => return Some(current.map_or(0, |ix| (ix + 1) % actions.len())),
        "left" | "right" | "up" | "down" => {}
        _ => return None,
    }
    let Some(ix) = current else { return Some(if key == "up" { end } else { 0 }) };
    let row = actions[ix].row;
    let start = actions.partition_point(|action| action.row < row);
    let last = actions.partition_point(|action| action.row <= row) - 1;
    let col = ix - start;
    Some(match key {
        "left" => ix.saturating_sub(1).max(start),
        "right" => (ix + 1).min(last),
        "up" if start > 0 => {
            let previous = actions[start - 1].row;
            (actions.partition_point(|action| action.row < previous) + col).min(start - 1)
        }
        "down" if last < end => {
            let next = actions[last + 1].row;
            (last + 1 + col).min(actions.partition_point(|action| action.row <= next) - 1)
        }
        _ => ix,
    })
}

pub fn menu_width(viewport: Pixels, scale: f32) -> Pixels {
    px((268. * scale).round().max(240.)).min((viewport - px(2. * MENU_WINDOW_MARGIN)).max(px(0.)))
}

pub fn cell_size(width: Pixels, count: usize, scale: f32) -> Pixels {
    // The surface has 6px padding and a 1px edge on each side, plus
    // 4px of breathing room on each side of a strip.
    px(((f32::from(width) - 22.) / count as f32).floor().max(0.).min((28. * scale).max(24.)))
}

/// Default height cap showing ~12 visible rows (plus card padding and section dividers) before scrolling.
pub fn max_visible_menu_height(row_h: Pixels, ui_scale: f32) -> Pixels {
    row_h * MAX_VISIBLE_MENU_ROWS + px((44.0 * ui_scale).round())
}

/// Resolved window-space placement for a reading menu docked above or below a row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ReadingMenuPlacement {
    pub anchor: Anchor,
    pub origin: Point<Pixels>,
    pub max_height: Pixels,
    pub above: bool,
    /// Clear gap between `origin.y` and the clicked row edge (`<= MENU_ROW_GAP`), bounding entrance travel so Frame 0 never overlaps `row`.
    pub row_clearance: Pixels,
}

/// Dock a menu directly below or above `row` without ever covering `[row.top(), row.bottom()]`.
///
/// - Prefers docking below `row` when `needed_height` fits below `row.bottom() + MENU_ROW_GAP`.
/// - Flips above `row` when space below is short and space above is larger.
/// - In tiny windows where neither side fits `needed_height`, picks the larger side and shrinks
///   `max_height` to fit within `MENU_WINDOW_MARGIN` of the window edge while still keeping `row` uncovered.
pub fn dock_around_row(
    anchor_x: Pixels,
    row: Bounds<Pixels>,
    viewport: Size<Pixels>,
    card_width: Pixels,
    cap_height: Pixels,
    needed_height: Pixels,
) -> ReadingMenuPlacement {
    let win_w = viewport.width.max(px(0.));
    let win_h = viewport.height.max(px(0.));
    let margin_x = px(MENU_WINDOW_MARGIN).min(win_w * 0.5);
    let margin_y = px(MENU_WINDOW_MARGIN).min(win_h * 0.25);
    let gap = px(MENU_ROW_GAP);

    let x_max = (win_w - margin_x - card_width).max(margin_x);
    let x = anchor_x.clamp(margin_x, x_max);

    let row_top = row.top().clamp(px(0.), win_h);
    let row_bottom = row.bottom().max(row_top).clamp(px(0.), win_h);

    let below_y = (row_bottom + gap).min(win_h);
    let below_space = (win_h - margin_y - below_y).max(px(0.));

    let above_y = (row_top - gap).max(px(0.));
    let above_space = (above_y - margin_y).max(px(0.));

    let cap = cap_height.max(px(0.));
    let target_h = needed_height.clamp(px(0.), cap);
    let above = below_space < target_h && above_space > below_space;

    if above {
        ReadingMenuPlacement {
            anchor: Anchor::BottomLeft,
            origin: point(x, above_y),
            max_height: above_space.min(cap),
            above: true,
            row_clearance: (row_top - above_y).max(px(0.)),
        }
    } else {
        ReadingMenuPlacement {
            anchor: Anchor::TopLeft,
            origin: point(x, below_y),
            max_height: below_space.min(cap),
            above: false,
            row_clearance: (below_y - row_bottom).max(px(0.)),
        }
    }
}

/// Point-only fallback when only a click `y` and `line` height are available: reserves one line
/// around `y` and grows into the larger side without covering that line.
pub fn selection_dock(y: Pixels, height: Pixels, line: f32) -> (Anchor, Pixels, Pixels) {
    let margin = px(MENU_WINDOW_MARGIN);
    let y = y.clamp(px(0.), height);
    let above = y > height * 0.5;
    let space = if above { y } else { height - y };
    let gap = px(line).min((space - margin - px(44.)).max(px(0.)));
    let limit = (space - margin - gap).max(px(0.));
    if above {
        (Anchor::BottomLeft, y - gap, limit)
    } else {
        (Anchor::TopLeft, y + gap, limit)
    }
}

/// Compute the updated `scroll_top` (`0.0..=max_scroll`) that keeps an item spanning
/// `[item_top, item_bottom]` (in content coordinates from the top of the scroller) visible
/// inside `viewport_h`, clearing `edge_pad` (the top/bottom fade hint zone) whenever room allows.
pub fn scroll_follow_offset(scroll_top: f32, viewport_h: f32, max_scroll: f32, item_top: f32, item_bottom: f32, edge_pad: f32) -> f32 {
    let max_scroll = max_scroll.max(0.0);
    if max_scroll <= 0.0 || viewport_h <= 0.0 {
        return 0.0;
    }
    let cur = scroll_top.clamp(0.0, max_scroll);
    let item_h = (item_bottom - item_top).max(0.0);
    if item_h >= viewport_h {
        return item_top.clamp(0.0, max_scroll);
    }
    let pad = edge_pad.max(0.0).min((viewport_h - item_h) * 0.5);
    let vis_top = cur + pad;
    let vis_bottom = cur + viewport_h - pad;
    let next = if item_top < vis_top {
        item_top - pad
    } else if item_bottom > vis_bottom {
        item_bottom + pad - viewport_h
    } else {
        cur
    };
    next.clamp(0.0, max_scroll)
}

fn follow_choice_in_scroll<T>(scroll: &ScrollHandle, choices: &[MenuChoice<T>], choice_ix: usize, edge_pad: f32) {
    let Some(choice) = choices.get(choice_ix) else { return };
    let first_row = choices.first().map_or(0, |c| c.row);
    let last_row = choices.last().map_or(0, |c| c.row);
    let max_scroll = f32::from(scroll.max_offset().y).max(0.0);
    let viewport = scroll.bounds();
    let viewport_h = f32::from(viewport.size.height);

    if viewport_h <= 0.0 {
        scroll.scroll_to_item(choice.row);
        return;
    }
    if max_scroll <= 0.0 {
        return;
    }
    if choice.row == first_row {
        scroll.set_offset(point(scroll.offset().x, px(0.0)));
        return;
    }
    if choice.row == last_row {
        scroll.set_offset(point(scroll.offset().x, px(-max_scroll)));
        return;
    }
    let Some(child) = scroll.bounds_for_item(choice.row) else {
        scroll.scroll_to_item(choice.row);
        return;
    };
    let item_top = f32::from(child.top() - viewport.top());
    let item_bottom = f32::from(child.bottom() - viewport.top());
    let cur_top = f32::from(-scroll.offset().y);
    let next_top = scroll_follow_offset(cur_top, viewport_h, max_scroll, item_top, item_bottom, edge_pad);
    scroll.set_offset(point(scroll.offset().x, px(-next_top)));
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StripCellTone {
    /// Accent when `selected`, muted otherwise (e.g. block kind strip).
    Toggle,
    /// Primary text ink (e.g. inline formatting strip).
    Text,
    /// Muted ink / swatch dot (e.g. color strip and clear-color cell).
    Muted,
}

#[derive(Clone, Debug)]
pub struct ReadingCell<T> {
    pub id: ElementId,
    pub icon: VisualIcon,
    pub tone: StripCellTone,
    pub selected: bool,
    pub round: bool,
    pub label: SharedString,
    pub shortcut: Option<String>,
    pub token: T,
}

#[derive(Clone, Debug)]
pub struct ReadingStrip<T> {
    pub id: &'static str,
    pub title: SharedString,
    pub cells: Vec<ReadingCell<T>>,
}

#[derive(Clone, Debug)]
pub struct ReadingItem<T> {
    pub key: MenuKey,
    pub icon: VisualIcon,
    pub label: SharedString,
    pub shortcut: Option<String>,
    pub danger: bool,
    pub disabled: bool,
    pub checked: bool,
    pub token: T,
}

impl<T> ReadingItem<T> {
    pub fn new(key: MenuKey, icon: VisualIcon, label: impl Into<SharedString>, shortcut: Option<String>, token: T) -> Self {
        Self { key, icon, label: label.into(), shortcut, danger: false, disabled: false, checked: false, token }
    }

    pub fn danger(mut self, danger: bool) -> Self {
        self.danger = danger;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = checked;
        self
    }
}

#[derive(Clone, Debug)]
pub enum ReadingRow<T> {
    Header(SharedString),
    Separator,
    Item(ReadingItem<T>),
    Strip(ReadingStrip<T>),
    Facts(Vec<SharedString>),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ReadingMenuDock {
    /// Dock directly above or below `row` (never covering `row`), aligned horizontally to `anchor_x`.
    Row { anchor_x: Pixels, row: Bounds<Pixels> },
    /// Point fallback when row bounds are unavailable (reserves one line around `at`).
    Point(Point<Pixels>),
    /// Selection point fallback when line/row bounds are unavailable.
    Selection(Point<Pixels>),
}

impl ReadingMenuDock {
    pub fn resolve(
        self,
        viewport: Size<Pixels>,
        card_width: Pixels,
        cap_height: Pixels,
        needed_height: Pixels,
        fallback_line_h: f32,
    ) -> ReadingMenuPlacement {
        match self {
            ReadingMenuDock::Row { anchor_x, row } => dock_around_row(anchor_x, row, viewport, card_width, cap_height, needed_height),
            ReadingMenuDock::Point(at) | ReadingMenuDock::Selection(at) => {
                let half = px((fallback_line_h * 0.5).max(11.0));
                let synthetic = Bounds::new(point(at.x, at.y - half), size(px(1.0), half * 2.0));
                dock_around_row(at.x, synthetic, viewport, card_width, cap_height, needed_height)
            }
        }
    }
}

/// Enter / exit phase passed to an optional menu motion decorator (`b2/motion` hook).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum MenuMotionPhase {
    #[default]
    Enter,
    Exit,
}

/// Placement metadata exposed to an optional menu motion decorator without coupling menu layout to animation.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MenuMotionSlot {
    pub phase: MenuMotionPhase,
    pub above: bool,
    pub anchor: Anchor,
}

pub type MenuMotionDecorator = Box<dyn FnOnce(AnyElement, MenuMotionSlot, &Window, &App) -> AnyElement>;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReadingMenuIntent<T> {
    Pick(T),
    CursorChanged(MenuCursor),
    Close,
}

struct CellTooltip {
    label: SharedString,
    shortcut: Option<String>,
}

impl Render for CellTooltip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        h_flex()
            .gap_2()
            .px_2()
            .py_1()
            .bg(theme.colors.elevated)
            .rounded(theme.radius.sm)
            .border_1()
            .border_color(theme.colors.border)
            .shadow(theme.popover_shadow())
            .text_size(theme.font_size.caption)
            .text_color(theme.colors.text)
            .child(self.label.clone())
            .when_some(self.shortcut.clone(), |d, keys| d.child(Shortcut::new(keys, theme.colors.muted)))
    }
}

pub struct ReadingMenu<T> {
    pub id: ElementId,
    pub scroll_bar_id: ElementId,
    pub dock: ReadingMenuDock,
    pub cursor: MenuCursor,
    pub rows: Vec<ReadingRow<T>>,
    pub motion: MotionFrame,
    pub motion_phase: MenuMotionPhase,
    motion_hook: Option<MenuMotionDecorator>,
}

impl<T: Clone + 'static> ReadingMenu<T> {
    pub fn new(id: impl Into<ElementId>, dock: ReadingMenuDock, cursor: MenuCursor) -> Self {
        Self {
            id: id.into(),
            scroll_bar_id: "menu-bar".into(),
            dock,
            cursor,
            rows: Vec::new(),
            motion: MotionFrame::SETTLED,
            motion_phase: MenuMotionPhase::Enter,
            motion_hook: None,
        }
    }

    /// Attach sampled entrance motion for this menu surface.
    pub fn with_motion(mut self, frame: MotionFrame) -> Self {
        self.motion = frame;
        self
    }

    pub fn motion_phase(mut self, phase: MenuMotionPhase) -> Self {
        self.motion_phase = phase;
        self
    }

    /// Optional enter/exit motion wrapper hook. Menu docking, clamping, focus, and scroll bounds
    /// are resolved independently before this decorator wraps the rendered card.
    pub fn with_motion_hook(mut self, hook: impl FnOnce(AnyElement, MenuMotionSlot, &Window, &App) -> AnyElement + 'static) -> Self {
        self.motion_hook = Some(Box::new(hook));
        self
    }

    pub fn push(&mut self, row: ReadingRow<T>) {
        self.rows.push(row);
    }

    pub fn header(&mut self, label: impl Into<SharedString>) {
        self.rows.push(ReadingRow::Header(label.into()));
    }

    pub fn separator(&mut self) {
        self.rows.push(ReadingRow::Separator);
    }

    pub fn item(&mut self, item: ReadingItem<T>) {
        self.rows.push(ReadingRow::Item(item));
    }

    pub fn strip(&mut self, id: &'static str, title: impl Into<SharedString>, cells: Vec<ReadingCell<T>>) {
        self.rows.push(ReadingRow::Strip(ReadingStrip { id, title: title.into(), cells }));
    }

    pub fn facts(&mut self, lines: Vec<SharedString>) {
        self.rows.push(ReadingRow::Facts(lines));
    }

    pub fn estimated_height(&self, theme: &Theme, width: Pixels) -> Pixels {
        let row_h = f32::from(theme.control.row());
        let caption_h = f32::from(theme.control.medium);
        let sep_h = 9.0;
        let mut total = 14.0; // 6px top/bottom padding + 1px top/bottom border
        for row in &self.rows {
            total += match row {
                ReadingRow::Header(_) => caption_h,
                ReadingRow::Separator => sep_h,
                ReadingRow::Item(_) => row_h,
                ReadingRow::Strip(strip) => {
                    let cells_h = f32::from(cell_size(width, strip.cells.len().max(1), theme.ui_scale));
                    if strip.title.is_empty() {
                        cells_h
                    } else {
                        caption_h + cells_h
                    }
                }
                ReadingRow::Facts(lines) => 8.0 + lines.len() as f32 * (16.0 * theme.ui_scale).round(),
            };
        }
        px(total.ceil())
    }

    pub fn paint(
        mut self,
        focus: &FocusHandle,
        scroll: &ScrollHandle,
        window: &Window,
        cx: &App,
        on_intent: impl Fn(&ReadingMenuIntent<T>, &mut Window, &mut App) + 'static,
    ) -> AnyElement {
        let theme = cx.theme();
        let viewport = window.viewport_size();
        let width = menu_width(viewport.width, theme.ui_scale);
        let cap_h = max_visible_menu_height(theme.control.row(), theme.ui_scale);
        let est_h = self.estimated_height(&theme, width);
        let placement = self.dock.resolve(viewport, width, cap_h, est_h, theme.content.body.line_height);
        let mut motion = self.motion;
        motion.offset_px = motion.offset_px.min(f32::from(placement.row_clearance));
        let axis = if placement.above { MotionAxis::YUp } else { MotionAxis::YDown };
        let motion_phase = self.motion_phase;
        let motion_hook = self.motion_hook.take();

        let card_el = self.paint_card(focus, scroll, placement.max_height, window, cx, on_intent).motion(motion, axis).into_any_element();
        let decorated = match motion_hook {
            Some(hook) => {
                hook(card_el, MenuMotionSlot { phase: motion_phase, above: placement.above, anchor: placement.anchor }, window, cx)
            }
            None => card_el,
        };

        deferred(anchored().anchor(placement.anchor).position(placement.origin).snap_to_window().child(decorated))
            .with_priority(2)
            .into_any_element()
    }

    pub fn paint_card(
        self,
        focus: &FocusHandle,
        scroll: &ScrollHandle,
        max_h: Pixels,
        window: &Window,
        cx: &App,
        on_intent: impl Fn(&ReadingMenuIntent<T>, &mut Window, &mut App) + 'static,
    ) -> MenuCard {
        let theme = cx.theme();
        let width = menu_width(window.viewport_size().width, theme.ui_scale);
        let emit = Rc::new(on_intent);
        let live_cursor = Rc::new(Cell::new(self.cursor));
        let highlighted_key = self.cursor.current();

        let mut elements: Vec<AnyElement> = Vec::new();
        let mut choices: Vec<MenuChoice<T>> = Vec::new();

        for row in self.rows {
            match row {
                ReadingRow::Header(label) => {
                    elements.push(
                        div()
                            .flex_none()
                            .px_2()
                            .py_1()
                            .text_size(theme.font_size.caption)
                            .font_weight(FontWeight::SEMIBOLD)
                            .min_w_0()
                            .truncate()
                            .child(label)
                            .into_any_element(),
                    );
                }
                ReadingRow::Separator => {
                    elements.push(MenuSeparator::new().into_any_element());
                }
                ReadingRow::Item(item) => {
                    let key = item.key;
                    let token = item.token;
                    let is_selected = !item.disabled && highlighted_key == Some(key);
                    if !item.disabled {
                        choices.push(MenuChoice { key, row: elements.len(), token: token.clone() });
                    }
                    let on_pick = emit.clone();
                    let on_hover = emit.clone();
                    let hover_cursor = live_cursor.clone();
                    let menu_item = if item.checked {
                        MenuItem::command(key, item.label, true).action_icon(item.icon)
                    } else {
                        MenuItem::new(key, item.icon, item.label)
                    }
                    .disabled(item.disabled)
                    .selected(is_selected)
                    .shortcut(item.shortcut)
                    .danger(item.danger)
                    .on_hover(move |hovered: &bool, window, cx| {
                        let mut cur = hover_cursor.get();
                        if cur.set_hover(key, *hovered) {
                            hover_cursor.set(cur);
                            on_hover(&ReadingMenuIntent::CursorChanged(cur), window, cx);
                        }
                    })
                    .on_click(move |_, window, cx| on_pick(&ReadingMenuIntent::Pick(token.clone()), window, cx));

                    elements.push(menu_item.into_any_element());
                }
                ReadingRow::Strip(strip) => {
                    let cell_count = strip.cells.len().max(1);
                    let size = cell_size(width, cell_count, theme.ui_scale);
                    let icon_only = strip.title.is_empty();
                    if !icon_only {
                        let preview = highlighted_key.filter(|key| key.0 == strip.id).and_then(|key| strip.cells.get(key.1));
                        let (name, hint) = match preview {
                            Some(cell) => (cell.label.clone(), cell.shortcut.clone()),
                            None => (strip.title, None),
                        };
                        elements.push(
                            h_flex()
                                .flex_none()
                                .px_2()
                                .h(theme.control.medium)
                                .text_size(theme.font_size.caption)
                                .text_color(theme.colors.muted)
                                .child(div().flex_1().min_w_0().truncate().child(name))
                                .when_some(hint, |h, keys| {
                                    h.child(
                                        div().max_w(gpui::relative(0.48)).overflow_hidden().child(Shortcut::new(keys, theme.colors.muted)),
                                    )
                                })
                                .into_any_element(),
                        );
                    }

                    let strip_row = elements.len();
                    let mut line = h_flex().flex_none().px(px(4.)).justify_between();
                    for (i, cell) in strip.cells.into_iter().enumerate() {
                        let key = (strip.id, i);
                        let token = cell.token;
                        choices.push(MenuChoice { key, row: strip_row, token: token.clone() });
                        let highlighted = highlighted_key == Some(key);
                        let toggle_ink = if cell.selected {
                            theme.colors.accent
                        } else if highlighted {
                            theme.colors.text
                        } else {
                            theme.colors.muted
                        };
                        let glyph: AnyElement = match (cell.tone, cell.icon) {
                            (StripCellTone::Toggle, VisualIcon::Svg(svg_name)) => {
                                icon(svg_name, SM * theme.ui_scale, toggle_ink).into_any_element()
                            }
                            _ => {
                                let fg = match cell.tone {
                                    StripCellTone::Toggle => toggle_ink,
                                    StripCellTone::Text => theme.colors.text,
                                    StripCellTone::Muted => {
                                        if highlighted {
                                            theme.colors.text
                                        } else {
                                            theme.colors.muted
                                        }
                                    }
                                };
                                VisualIconSlot::new(cell.icon).size(SM).color(fg).into_any_element()
                            }
                        };

                        let on_pick = emit.clone();
                        let on_hover = emit.clone();
                        let hover_cursor = live_cursor.clone();
                        let aria_label = cell.label.clone();
                        let tip_label = cell.label;
                        let tip_shortcut = cell.shortcut;
                        let menu_cell = MenuCell::new(cell.id, cell.selected)
                            .highlighted(highlighted)
                            .size(size)
                            .when(cell.round, |c| c.rounded_full())
                            .child(glyph)
                            .on_click(move |_, window, cx| on_pick(&ReadingMenuIntent::Pick(token.clone()), window, cx));

                        let slot = div()
                            .relative()
                            .flex_none()
                            .id(("reading-menu-cell", choices.len()))
                            .role(gpui::Role::Button)
                            .aria_label(aria_label)
                            .when(icon_only, |d| {
                                d.tooltip(move |_, cx| {
                                    let label = tip_label.clone();
                                    let shortcut = tip_shortcut.clone();
                                    cx.new(|_| CellTooltip { label, shortcut }).into()
                                })
                            })
                            .child(menu_cell)
                            .on_hover(move |hovered: &bool, window, cx| {
                                let mut cur = hover_cursor.get();
                                if cur.set_hover(key, *hovered) {
                                    hover_cursor.set(cur);
                                    on_hover(&ReadingMenuIntent::CursorChanged(cur), window, cx);
                                }
                            });
                        line = line.child(slot);
                    }
                    elements.push(line.into_any_element());
                }
                ReadingRow::Facts(lines) => {
                    elements.push(
                        v_flex()
                            .flex_none()
                            .px_2()
                            .py_1()
                            .text_size(theme.font_size.xs)
                            .line_height(px((16. * theme.ui_scale).round()))
                            .text_color(theme.colors.muted)
                            .children(lines.into_iter().map(|f| div().child(f)))
                            .into_any_element(),
                    );
                }
            }
        }

        let on_out = emit.clone();
        let on_key = emit;
        let scroll_for_keys = scroll.clone();
        let edge_pad = (MENU_FADE_H * theme.ui_scale).round();
        MenuCard::new(self.id)
            .w(width)
            .track_focus(focus)
            .scrollable(self.scroll_bar_id, scroll, max_h)
            .on_mouse_down_out(move |_: &MouseDownEvent, window, cx| on_out(&ReadingMenuIntent::Close, window, cx))
            .on_key_down(move |ev: &KeyDownEvent, window, cx| {
                let key = ev.keystroke.key.as_str();
                let mods = ev.keystroke.modifiers;
                if mods.control || mods.alt || mods.platform || mods.function || (mods.shift && key != "tab") {
                    return;
                }
                let mut cur = live_cursor.get();
                match key {
                    "escape" => on_key(&ReadingMenuIntent::Close, window, cx),
                    "enter" | "space" => {
                        let target = cur.current();
                        if let Some(choice) = choices.iter().find(|c| Some(c.key) == target) {
                            on_key(&ReadingMenuIntent::Pick(choice.token.clone()), window, cx);
                        }
                    }
                    _ => {
                        let Some(next) = step(&choices, cur.current(), key, mods.shift) else { return };
                        cur.active = Some(choices[next].key);
                        cur.hover = None;
                        live_cursor.set(cur);
                        follow_choice_in_scroll(&scroll_for_keys, &choices, next, edge_pad);
                        on_key(&ReadingMenuIntent::CursorChanged(cur), window, cx);
                    }
                }
                window.prevent_default();
                cx.stop_propagation();
            })
            .children(elements)
    }
}

#[cfg(test)]
mod tests {
    use gpui::{MouseButton, ScrollDelta, ScrollEvent, TestAppContext, TouchPhase};

    use super::*;
    use crate::ui::theme::set_active_theme;

    #[test]
    fn movement_skips_non_actions_and_preserves_columns() {
        let actions: Vec<_> =
            [0, 0, 0, 2, 4, 4, 7].into_iter().enumerate().map(|(i, row)| MenuChoice { key: ("entry", i), row, token: i }).collect();
        let move_from = |i, key| step(&actions, Some(("entry", i)), key, false);
        assert_eq!(step(&actions, None, "down", false), Some(0));
        assert_eq!(move_from(1, "right"), Some(2));
        assert_eq!(move_from(2, "right"), Some(2));
        assert_eq!(move_from(2, "down"), Some(3));
        assert_eq!(move_from(3, "down"), Some(4));
        assert_eq!(move_from(6, "up"), Some(4));
        assert_eq!(move_from(6, "tab"), Some(0));
        assert_eq!(step(&actions, Some(("entry", 0)), "tab", true), Some(6));
        assert_eq!(move_from(10, "enter"), None);
        assert_eq!(step::<()>(&[], None, "home", false), None);
    }

    #[test]
    fn every_kind_and_swatch_fits_with_room_for_the_menu_edges() {
        for width in [320., 390., 1280.] {
            for scale in [11. / 13., 1., 18. / 13.] {
                let card = menu_width(px(width), scale);
                assert!(card <= px(width - 16.));
                for count in [6, 7, 8] {
                    let cell = cell_size(card, count, scale);
                    assert!(cell >= px(24.));
                    assert!(cell * count as f32 + px(22.) <= card);
                }
            }
        }
    }

    #[test]
    fn dock_around_row_flips_clamps_in_tiny_windows_and_never_covers_clicked_row() {
        let card_w = px(268.);
        let cap_h = max_visible_menu_height(px(28.), 1.0); // 380px (~12 rows)

        // 1. Row near top -> docks directly below row.bottom() + gap.
        let top_row = Bounds::new(point(px(120.), px(64.)), size(px(520.), px(28.)));
        let p_top = dock_around_row(px(140.), top_row, size(px(1000.), px(760.)), card_w, cap_h, px(480.));
        assert!(!p_top.above);
        assert_eq!(p_top.anchor, Anchor::TopLeft);
        assert_eq!(p_top.origin, point(px(140.), top_row.bottom() + px(MENU_ROW_GAP)));
        assert_eq!(p_top.max_height, cap_h);

        // 2. Row near bottom -> flips directly above row.top() - gap.
        let bot_row = Bounds::new(point(px(120.), px(640.)), size(px(520.), px(28.)));
        let p_bot = dock_around_row(px(900.), bot_row, size(px(1000.), px(760.)), card_w, cap_h, px(480.));
        assert!(p_bot.above);
        assert_eq!(p_bot.anchor, Anchor::BottomLeft);
        assert_eq!(p_bot.origin.y, bot_row.top() - px(MENU_ROW_GAP));
        // Right-edge click clamps horizontally within 8px window margin.
        assert_eq!(p_bot.origin.x, px(1000. - MENU_WINDOW_MARGIN - 268.));
        assert_eq!(p_bot.max_height, cap_h);

        // 3. Exhaustive sweep across normal and tiny windows: menu interval never overlaps [row.top(), row.bottom()]
        //    and always fits inside the window by shrinking `max_height`.
        for win_h in [180.0_f32, 260., 360., 600., 800.] {
            for win_w in [300., 640., 1200.] {
                let cw = menu_width(px(win_w), 1.0);
                for row_y in [16., win_h * 0.28, win_h * 0.5, win_h * 0.72, (win_h - 44.).max(16.)] {
                    let row = Bounds::new(point(px(40.), px(row_y)), size(px(220.), px(28.)));
                    for needed in [160., 380., 520.] {
                        let p = dock_around_row(px(win_w - 20.), row, size(px(win_w), px(win_h)), cw, cap_h, px(needed));
                        assert!(p.origin.x >= px(0.) && p.origin.x + cw <= px(win_w));
                        assert!(p.max_height <= cap_h);
                        if p.above {
                            let menu_bottom = p.origin.y;
                            let menu_top = menu_bottom - p.max_height;
                            assert!(menu_bottom <= row.top(), "above-docked menu covered row: {menu_bottom:?} > {:?}", row.top());
                            assert!(menu_top >= px(0.), "above-docked menu overflowed top: {menu_top:?}");
                        } else {
                            let menu_top = p.origin.y;
                            let menu_bottom = menu_top + p.max_height;
                            assert!(menu_top >= row.bottom(), "below-docked menu covered row: {menu_top:?} < {:?}", row.bottom());
                            assert!(menu_bottom <= px(win_h), "below-docked menu overflowed bottom: {menu_bottom:?} > {win_h}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn scroll_follow_offset_keeps_selected_item_clear_of_fades_and_clamps_in_tiny_viewports() {
        let viewport_h = 340.0;
        let max_scroll = 180.0;
        let fade_pad = 22.0;

        // Already visible inside [scroll_top + fade_pad .. scroll_top + viewport_h - fade_pad] -> no jump.
        assert_eq!(scroll_follow_offset(0.0, viewport_h, max_scroll, 60.0, 88.0, fade_pad), 0.0);

        // Moving down to an item encroaching the bottom fade scrolls minimally to clear `fade_pad`.
        let down = scroll_follow_offset(0.0, viewport_h, max_scroll, 305.0, 333.0, fade_pad);
        assert_eq!(down, 333.0 + fade_pad - viewport_h);

        // Moving further down past the end clamps cleanly to `max_scroll`.
        assert_eq!(scroll_follow_offset(down, viewport_h, max_scroll, 486.0, 514.0, fade_pad), max_scroll);

        // Moving back up into the top fade scrolls up minimally to clear `fade_pad`.
        let up = scroll_follow_offset(120.0, viewport_h, max_scroll, 110.0, 138.0, fade_pad);
        assert_eq!(up, 110.0 - fade_pad);

        // Tiny viewport (smaller than 2 * fade_pad + item_h) shrinks effective pad without oscillating.
        let tiny = scroll_follow_offset(0.0, 44.0, 400.0, 60.0, 88.0, fade_pad);
        assert!(tiny > 0.0 && tiny <= 60.0);
        // Re-running at `tiny` is a fixed point (zero oscillation).
        assert_eq!(scroll_follow_offset(tiny, 44.0, 400.0, 60.0, 88.0, fade_pad), tiny);
    }

    #[test]
    fn dock_preserves_the_clicked_line_above_and_below() {
        for h in [320., 600., 800., 844.] {
            for line in [24., 38.] {
                for y in [1., h * 0.5, h * 0.6, h - 1.] {
                    let (anchor, edge, limit) = selection_dock(px(y), px(h), line);
                    assert!(limit > px(44.));
                    match anchor {
                        Anchor::TopLeft => assert!(edge >= px(y + line) && edge + limit <= px(h - 8.)),
                        Anchor::BottomLeft => assert!(edge <= px(y - line) && edge - limit >= px(8.)),
                        _ => panic!("format actions should stay above or below the click"),
                    }
                }
            }
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum ConsumerToken {
        Kind(usize),
        Action(usize),
    }

    struct StandaloneReadingMenuHost {
        cursor: MenuCursor,
        dock: ReadingMenuDock,
        focus: FocusHandle,
        scroll: ScrollHandle,
        picked: Vec<ConsumerToken>,
        closed: usize,
        motion_slots: Rc<Cell<Option<MenuMotionSlot>>>,
    }

    impl StandaloneReadingMenuHost {
        fn on_intent(&mut self, intent: &ReadingMenuIntent<ConsumerToken>, _: &mut Window, cx: &mut Context<Self>) {
            match *intent {
                ReadingMenuIntent::Pick(tok) => self.picked.push(tok),
                ReadingMenuIntent::CursorChanged(cur) => self.cursor = cur,
                ReadingMenuIntent::Close => self.closed += 1,
            }
            cx.notify();
        }
    }

    impl Render for StandaloneReadingMenuHost {
        fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let recorded = self.motion_slots.clone();
            let mut menu = ReadingMenu::new("standalone-reading-menu", self.dock, self.cursor).with_motion_hook(move |el, slot, _, _| {
                recorded.set(Some(slot));
                el
            });
            // Icon-only top block-type strip (empty title -> no title row above strip).
            menu.strip(
                "kind-strip",
                "",
                vec![
                    ReadingCell {
                        id: ("kind-strip", 0usize).into(),
                        icon: VisualIcon::Svg("list"),
                        tone: StripCellTone::Toggle,
                        selected: true,
                        round: false,
                        label: "Bullet".into(),
                        shortcut: None,
                        token: ConsumerToken::Kind(0),
                    },
                    ReadingCell {
                        id: ("kind-strip", 1usize).into(),
                        icon: VisualIcon::Svg("code"),
                        tone: StripCellTone::Toggle,
                        selected: false,
                        round: false,
                        label: "Code".into(),
                        shortcut: Some("cmd-alt-c".into()),
                        token: ConsumerToken::Kind(1),
                    },
                ],
            );
            menu.separator();
            // 16 actions in one flat list so >12 rows overflow and scroll.
            for ix in 0..16 {
                menu.item(
                    ReadingItem::new(
                        ("menu-item", ix),
                        VisualIcon::Svg(if ix == 15 { "trash" } else { "copy" }),
                        format!("Action {ix}"),
                        (ix == 0).then(|| "cmd-c".into()),
                        ConsumerToken::Action(ix),
                    )
                    .danger(ix == 15),
                );
            }

            div().relative().size_full().child(menu.paint(&self.focus, &self.scroll, window, cx, cx.listener(Self::on_intent)))
        }
    }

    #[gpui::test]
    fn standalone_reading_menu_docks_scrolls_follows_keys_and_emits_typed_intents(cx: &mut TestAppContext) {
        cx.update(|app| set_active_theme(Theme::light(), app));
        let top_row = Bounds::new(point(px(60.), px(64.)), size(px(360.), px(28.)));
        let (view, cx) = cx.add_window_view(|window, cx| {
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            StandaloneReadingMenuHost {
                cursor: MenuCursor::default(),
                dock: ReadingMenuDock::Row { anchor_x: px(60.), row: top_row },
                focus,
                scroll: ScrollHandle::new(),
                picked: Vec::new(),
                closed: 0,
                motion_slots: Rc::new(Cell::new(None)),
            }
        });
        cx.simulate_resize(size(px(800.), px(600.)));
        cx.update(|window, cx| window.draw(cx).clear(cx));

        // 1. Menu docks below `top_row`, caps height to ~12 visible rows (< 400px), and exposes motion slot (`above = false`).
        let (card_bounds, max_scroll) = view.read_with(cx, |v, _| {
            assert_eq!(v.motion_slots.get(), Some(MenuMotionSlot { phase: MenuMotionPhase::Enter, above: false, anchor: Anchor::TopLeft }));
            (v.scroll.bounds(), f32::from(v.scroll.max_offset().y))
        });
        assert!(card_bounds.top() >= top_row.bottom(), "menu must not cover clicked row");
        assert!(card_bounds.size.height <= px(390.), "menu must cap at ~12 visible rows: {:?}", card_bounds.size.height);
        assert!(max_scroll > 80.0, "16 actions + strip must overflow ~12 visible rows and scroll: {max_scroll}");

        // 2. Keyboard navigation across top strip and down to the 16th item scrolls to keep selection visible.
        cx.simulate_keystrokes("down right enter");
        cx.run_until_parked();
        for _ in 0..16 {
            cx.simulate_keystrokes("down");
        }
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));

        view.read_with(cx, |v, _| {
            assert_eq!(v.cursor.active, Some(("menu-item", 15)));
            assert_eq!(v.picked, vec![ConsumerToken::Kind(1), ConsumerToken::Action(15)]);
            let scrolled = f32::from(-v.scroll.offset().y);
            assert!((scrolled - max_scroll).abs() < 1.5, "keyboard down to last item must scroll to bottom ({scrolled} vs {max_scroll})");
        });

        // Pressing Home returns to top strip and scrolls all the way back to 0.
        cx.simulate_keystrokes("home");
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        view.read_with(cx, |v, _| {
            assert_eq!(v.cursor.active, Some(("kind-strip", 0)));
            assert_eq!(v.scroll.offset().y, px(0.));
        });

        // 3. Mouse wheel scrolling advances the list offset.
        cx.simulate_event(ScrollEvent {
            position: card_bounds.center(),
            delta: ScrollDelta::Pixels(point(px(0.), px(-72.))),
            touch_phase: TouchPhase::Moved,
            ..Default::default()
        });
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        let after_wheel = view.read_with(cx, |v, _| f32::from(-v.scroll.offset().y));
        assert!(after_wheel >= 60.0, "mouse wheel must scroll the menu ({after_wheel})");

        // 4. Flipping above a bottom row never covers that row and sets `above = true` on the motion hook.
        let bottom_row = Bounds::new(point(px(120.), px(520.)), size(px(360.), px(28.)));
        view.update(cx, |v, cx| {
            v.dock = ReadingMenuDock::Row { anchor_x: px(120.), row: bottom_row };
            cx.notify();
        });
        cx.update(|window, cx| {
            let focus = view.read(cx).focus.clone();
            window.focus(&focus, cx);
            window.draw(cx).clear(cx);
        });
        view.read_with(cx, |v, _| {
            let b = v.scroll.bounds();
            assert!(b.bottom() <= bottom_row.top(), "flipped menu must sit above clicked bottom row ({b:?} vs {bottom_row:?})");
            assert_eq!(v.motion_slots.get().map(|s| s.above), Some(true));
        });

        // Outside mouse down + Escape emit Close.
        cx.simulate_mouse_down(point(px(760.), px(560.)), MouseButton::Left, Default::default());
        cx.simulate_mouse_up(point(px(760.), px(560.)), MouseButton::Left, Default::default());
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        view.read_with(cx, |v, _| assert_eq!(v.closed, 2));
    }
}
