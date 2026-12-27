//! State, suppression checks, placement, and command dispatch for `NodePage`'s
//! floating text-selection formatting toolbar.

use std::ops::Range;

use flowie_editor::rich_edit::{self, CaretToggle};
use flowie_editor::selection_format::{inspect_selection_formats, FormatSlotState, SelectionFormatState};
use gpui::{point, px, size, AnyElement, App, Bounds, Context, Pixels, Window};

use crate::actions::{keymap, ActionId};
use crate::page::{PageEvent, ShellOverlayActive};
use flowie_ui::components::outline::selection_toolbar::{
    selection_format_toolbar, SelectionToolbarItem, SelectionToolbarMetrics, SelectionToolbarPlacement, TOOLBAR_EDGE_MARGIN,
};
use flowie_ui::t;
use flowie_ui::ui::anim::{EnterAnim, MotionFrame};
use flowie_ui::ui::icons::VisualIcon;
use flowie_ui::ui::theme::ActiveTheme;

use super::{Edit, NodePage, Target};

/// Inline formatting operations exposed on the floating selection bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SelectionToolbarAction {
    Bold,
    Italic,
    Strikethrough,
    Highlight,
    InlineCode,
    Link,
    /// Text color, `None` for no color.
    Color(Option<u8>),
    Clear,
}

const COLOR_ACTIONS: [ActionId; 7] = [
    ActionId::ColorRed,
    ActionId::ColorOrange,
    ActionId::ColorYellow,
    ActionId::ColorGreen,
    ActionId::ColorBlue,
    ActionId::ColorPurple,
    ActionId::ColorGray,
];
/// Bare keys that pick a color in the format bar; 0 takes the color off.
const COLOR_KEYS: [&str; 8] = ["0", "1", "2", "3", "4", "5", "6", "7"];

impl SelectionToolbarAction {
    pub const ALL: [Self; 6] = [Self::Bold, Self::Italic, Self::Strikethrough, Self::Highlight, Self::InlineCode, Self::Link];

    pub const fn action_id(self) -> Option<ActionId> {
        match self {
            Self::Bold => Some(ActionId::Bold),
            Self::Italic => Some(ActionId::Italic),
            Self::Strikethrough => Some(ActionId::Strikethrough),
            Self::Highlight => Some(ActionId::Highlight),
            Self::InlineCode => Some(ActionId::InlineCode),
            Self::Link => Some(ActionId::Link),
            Self::Color(Some(c)) => Some(COLOR_ACTIONS[c as usize]),
            Self::Color(None) => Some(ActionId::ColorNone),
            Self::Clear => None,
        }
    }

    pub const fn group_break_before(self) -> bool {
        matches!(self, Self::Highlight | Self::Link | Self::Color(Some(0)) | Self::Clear)
    }

    pub const fn wrap_delims(self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Bold => Some(("**", "**")),
            Self::Italic => Some(("*", "*")),
            Self::Strikethrough => Some(("~~", "~~")),
            Self::Highlight => Some(("==", "==")),
            Self::InlineCode => Some(("`", "`")),
            Self::Link | Self::Color(_) | Self::Clear => None,
        }
    }

    pub const fn slot(self, state: &SelectionFormatState) -> FormatSlotState {
        match self {
            Self::Bold => state.bold,
            Self::Italic => state.italic,
            Self::Strikethrough => state.strikethrough,
            Self::Highlight => state.highlight,
            Self::InlineCode => state.code,
            Self::Link => state.link,
            Self::Color(_) | Self::Clear => FormatSlotState::new(false, true),
        }
    }
}

/// What the toolbar is open for. It never outlives that selection.
#[derive(Clone, PartialEq, Eq)]
struct Shown {
    target: Target,
    sel: Range<usize>,
    /// Opened by its shortcut: it also takes a bare caret, shows colors and reads single keys.
    keys: bool,
}

/// Ephemeral UI state and single-pass format cache for the floating selection toolbar.
#[derive(Default)]
pub struct SelectionToolbarState {
    shown: Option<Shown>,
    last_color: u8,
    active_target: Option<Target>,
    pub(crate) entrance: Option<EnterAnim>,
    cached_formats: Option<(u64, Target, Range<usize>, Option<SelectionFormatState>)>,
    pub last_placement: Option<SelectionToolbarPlacement>,
    pub last_formats: Option<SelectionFormatState>,
}

impl SelectionToolbarState {
    pub fn reset(&mut self) {
        self.shown = None;
        self.active_target = None;
        self.entrance = None;
        self.cached_formats = None;
        self.last_placement = None;
        self.last_formats = None;
    }

    fn clear_visible(&mut self) {
        self.active_target = None;
        self.entrance = None;
        self.last_placement = None;
        self.last_formats = None;
    }

    fn matching(&self, edit: Option<&Edit>) -> Option<&Shown> {
        let e = edit?;
        self.shown.as_ref().filter(|s| s.target == e.target && s.sel == e.sel && (s.keys || !e.sel.is_empty()))
    }

    pub fn sync_selection(&mut self, edit: Option<&Edit>) {
        if self.matching(edit).is_none() {
            self.shown = None;
            self.clear_visible();
        }
    }

    pub fn show(&mut self, edit: Option<&Edit>, keys: bool) {
        self.shown = edit.map(|e| Shown { target: e.target, sel: e.sel.clone(), keys });
    }

    pub fn is_shown_for(&self, edit: &Edit) -> bool {
        self.matching(Some(edit)).is_some()
    }

    pub fn set_last_color(&mut self, color: u8) {
        self.last_color = color;
    }

    fn dismiss(&mut self) -> bool {
        let was_visible = self.last_placement.is_some() || self.shown.is_some();
        self.shown = None;
        self.clear_visible();
        was_visible
    }

    pub fn is_animating(&self) -> bool {
        self.last_placement.is_some() && self.entrance.as_ref().is_some_and(|anim| anim.is_running())
    }

    pub fn settle_motion(&mut self) {
        if let Some(anim) = self.entrance.as_mut() {
            anim.finish();
        }
    }

    fn formats_for(&mut self, revision: u64, target: Target, sel: &Range<usize>, raw: &str) -> Option<SelectionFormatState> {
        if let Some((rev, t, cached_sel, result)) = &self.cached_formats {
            if *rev == revision && *t == target && cached_sel == sel {
                return *result;
            }
        }
        let inspected = inspect_selection_formats(raw, sel.clone());
        self.cached_formats = Some((revision, target, sel.clone(), inspected));
        inspected
    }
}

impl NodePage {
    /// Dismiss the floating selection formatting toolbar if it is currently visible.
    /// Preserves active editor focus and text selection so a subsequent `Escape` exits to block selection.
    pub fn dismiss_selection_toolbar(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.selection_toolbar.sync_selection(self.edit.as_ref());
        if !self.selection_toolbar.dismiss() {
            return false;
        }
        cx.notify();
        true
    }

    /// Whether the toolbar is open for the current selection, and if so whether by its shortcut.
    pub(super) fn toolbar_open(&self) -> Option<bool> {
        self.selection_toolbar.matching(self.edit.as_ref()).map(|s| s.keys)
    }

    /// Formatting rewrites the selection's offsets: carry an open toolbar over to the new ones.
    pub(super) fn keep_toolbar(&mut self, open: Option<bool>) {
        if let Some(keys) = open {
            self.selection_toolbar.show(self.edit.as_ref(), keys);
        }
    }

    pub(super) fn toggle_format_bar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.toolbar_open() == Some(true) {
            self.dismiss_selection_toolbar(window, cx);
            return;
        }
        if !self.edit_allows_inline_formatting(cx) || self.math_bar.is_some() || self.capsule_panel.is_some() {
            return;
        }
        // Inside a formula there is nothing to format. An unseen bar must not take keys.
        let Some((target, sel)) = self.edit.as_ref().map(|e| (e.target, e.sel.clone())) else { return };
        if self.selection_formats(target, &sel, cx).is_none() {
            return;
        }
        self.close_inline();
        self.popover.close();
        self.selection_toolbar.show(self.edit.as_ref(), true);
        self.follow_edit();
        cx.notify();
    }

    /// A key typed while the format bar is open. Returns false for keys it has no use for.
    pub(super) fn format_bar_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.toolbar_open() != Some(true) {
            return false;
        }
        let action = match key {
            "enter" => SelectionToolbarAction::Color(Some(self.selection_toolbar.last_color)),
            "backspace" => SelectionToolbarAction::Clear,
            // No color has these numbers; typing them would replace the selected text.
            "8" | "9" => return true,
            _ => match COLOR_KEYS.iter().position(|k| *k == key) {
                Some(ix) => SelectionToolbarAction::Color((ix as u8).checked_sub(1)),
                None => {
                    // Typing goes on in the text.
                    self.selection_toolbar.dismiss();
                    return false;
                }
            },
        };
        self.run_color_or_clear(action, window, cx);
        true
    }

    fn run_color_or_clear(&mut self, action: SelectionToolbarAction, window: &mut Window, cx: &mut Context<Self>) {
        match action {
            // Unlike the menus, the bar names a color: picking it twice keeps it.
            SelectionToolbarAction::Color(color) => self.apply_color(color, cx),
            _ => self.clear_formatting(cx),
        }
        self.selection_toolbar.dismiss();
        window.focus(&self.focus, cx);
        cx.emit(PageEvent::StateInvalidated);
        cx.notify();
    }

    /// Hide the floating selection formatting toolbar when the outline scrolls so anchored
    /// overlays never lag behind virtualized row frames or linger offscreen.
    pub(super) fn dismiss_selection_toolbar_on_scroll(&mut self) -> bool {
        self.selection_toolbar.last_placement.is_some() && self.selection_toolbar.dismiss()
    }

    // Only committed text participates: never apply a stale mouse click to a new IME
    // composition, a block selection, or a formula draft.
    fn can_show_selection_toolbar(&self, window: &Window, cx: &App) -> bool {
        !self.reading_mode
            && self.edit_allows_inline_formatting(cx)
            && self.inline.is_none()
            && self.capsule_panel.is_none()
            && self.math_bar.is_none()
            && self.math_menu.is_none()
            && self.model.block.is_none()
            && !self.popover.any_open()
            && self.menu_target.is_none()
            && self.drag_state.is_none()
            && !cx.has_active_drag()
            && !self.wheel.running()
            && !cx.try_global::<ShellOverlayActive>().is_some_and(|g| g.0)
            && self.focus.is_focused(window)
            && self.edit.as_ref().is_some_and(|e| {
                self.selection_toolbar.is_shown_for(e) && !e.selecting_with_mouse && e.marked.is_none() && e.preedit.is_none()
            })
    }

    fn selection_formats(&mut self, target: Target, sel: &Range<usize>, cx: &App) -> Option<(u64, SelectionFormatState)> {
        let session = self.session.read(cx);
        let tree = &session.ws.tree;
        let node = tree.get(tree.source(target.node()))?;
        let raw = match target {
            Target::Text(_) => &node.text,
            Target::Note(_) => &node.note,
        };
        let rev = tree.revision();
        if sel.is_empty() {
            return Some((rev, self.caret_formats(raw, sel.start)));
        }
        self.selection_toolbar.formats_for(rev, target, sel, raw).map(|f| (rev, f))
    }

    fn caret_formats(&self, raw: &str, at: usize) -> SelectionFormatState {
        let styles = self.caret_styles(raw).0;
        let slot = |open: &'static str| {
            let active = styles.iter().any(|s| s.0 == open);
            FormatSlotState::new(active, active || rich_edit::toggle_at_caret(raw, at, (open, open)) != CaretToggle::Refused)
        };
        SelectionFormatState {
            bold: slot("**"),
            italic: slot("*"),
            strikethrough: slot("~~"),
            highlight: slot("=="),
            code: slot("`"),
            link: FormatSlotState::new(false, true),
        }
    }

    /// The color of the whole selection, or of the text typed next. `None` when it is mixed.
    fn current_color(&self, cx: &App) -> Option<Option<u8>> {
        let sel = self.edit.as_ref()?.sel.clone();
        let raw = self.edit_text(cx);
        if sel.is_empty() {
            return Some(self.caret_styles(&raw).1);
        }
        let colors = flowie_core::markup::colors_in(&raw, sel);
        let first = *colors.first()?;
        colors.iter().all(|c| *c == first).then_some(first)
    }

    pub fn apply_selection_toolbar_action(&mut self, action: SelectionToolbarAction, window: &mut Window, cx: &mut Context<Self>) {
        if !self.can_show_selection_toolbar(window, cx) {
            return;
        }
        let Some(edit) = self.edit.as_ref() else { return };
        let Some((_, formats)) = self.selection_formats(edit.target, &edit.sel.clone(), cx) else { return };
        if !action.slot(&formats).enabled {
            window.focus(&self.focus, cx);
            return;
        }

        if matches!(action, SelectionToolbarAction::Color(_) | SelectionToolbarAction::Clear) {
            self.run_color_or_clear(action, window, cx);
            return;
        }
        if let Some((open, close)) = action.wrap_delims() {
            self.wrap(open, close, cx);
            window.focus(&self.focus, cx);
        } else {
            self.link_or_edit_capsule(window, cx);
        }
        self.selection_toolbar.sync_selection(self.edit.as_ref());
        cx.emit(PageEvent::StateInvalidated);
    }

    /// Bounds of the selected text on its first and last visual lines, or of a bare caret.
    fn selection_lines(&self, sel: &Range<usize>, cx: &App) -> Option<(Bounds<Pixels>, Bounds<Pixels>)> {
        let map = self.edit_map(cx);
        let layout = self.edit.as_ref()?.layout.as_ref()?;
        if sel.is_empty() {
            let (at, line_height) = layout.position_for_raw(sel.start, &map)?;
            let caret = Bounds::new(at, size(px(1.), line_height));
            return Some((caret, caret));
        }
        let all = layout.selection_bounds(sel, &map)?;
        let raw = self.edit_text(cx);
        let line = |range: Range<usize>| if range.is_empty() { None } else { layout.selection_bounds(&range, &map) };
        let first = line(sel.start..layout.visual_line_edge(&raw, sel.start, &map, true).min(sel.end)).unwrap_or(all);
        let last = line(layout.visual_line_edge(&raw, sel.end, &map, false).max(sel.start)..sel.end).unwrap_or(all);
        // Keep the full height even where an edge lands on the neighbouring line.
        Some((
            Bounds::new(point(first.left(), all.top()), size(first.size.width, first.size.height)),
            Bounds::new(point(last.left(), all.bottom() - last.size.height), size(last.size.width, last.size.height)),
        ))
    }

    pub(super) fn render_selection_toolbar(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.selection_toolbar.sync_selection(self.edit.as_ref());

        if !self.can_show_selection_toolbar(window, cx) {
            self.selection_toolbar.clear_visible();
            return None;
        }
        let edit = self.edit.as_ref()?;
        let (target, sel, layout_rev) = (edit.target, edit.sel.clone(), edit.layout_rev);

        // Ensure the edited row is currently mounted inside the virtualized list and its cached
        // editor bounds match the live row slot (preventing stale offscreen ghost anchors).
        let Some(list_ix) = self.list_item(target.node()) else {
            self.selection_toolbar.clear_visible();
            return None;
        };
        let Some(item_bounds) = self.list.bounds_for_item(list_ix) else {
            self.selection_toolbar.clear_visible();
            return None;
        };
        let editor_bounds = self.edit.as_ref().and_then(|e| e.bounds);
        if editor_bounds.is_none_or(|eb| eb.bottom() < item_bounds.top() - px(4.) || eb.top() > item_bounds.bottom() + px(4.)) {
            self.selection_toolbar.clear_visible();
            return None;
        }

        let Some((revision, formats)) = self.selection_formats(target, &sel, cx) else {
            self.selection_toolbar.clear_visible();
            return None;
        };

        let keys = self.toolbar_open() == Some(true);
        let color = if keys { self.current_color(cx) } else { None };
        let theme = cx.theme();
        let mut items: Vec<SelectionToolbarItem<SelectionToolbarAction>> = {
            let cfg = self.config.read(cx).config();
            let colors = (0..COLOR_ACTIONS.len() as u8).map(Some).chain([None]).map(SelectionToolbarAction::Color);
            let extra = colors.chain([SelectionToolbarAction::Clear]).filter(|_| keys);
            SelectionToolbarAction::ALL
                .into_iter()
                .chain(extra)
                .enumerate()
                .map(|(ix, act)| {
                    let action_id = act.action_id();
                    let slot = act.slot(&formats);
                    SelectionToolbarItem {
                        id: ("selection-toolbar-btn", ix).into(),
                        token: act,
                        icon: match (act, action_id) {
                            (SelectionToolbarAction::Color(None), _) => VisualIcon::Svg("circle"),
                            (_, Some(id)) => id.icon(),
                            _ => VisualIcon::Svg("eraser"),
                        },
                        label: action_id.map_or_else(|| t!("menu.format.clear").to_string(), |id| id.label().to_string()).into(),
                        shortcut: match act {
                            SelectionToolbarAction::Clear => Some("⌫".into()),
                            _ => action_id.and_then(|id| keymap::primary_key_for_action(id, cfg)),
                        },
                        key: match act {
                            SelectionToolbarAction::Color(c) => Some(COLOR_KEYS[c.map_or(0, |c| c as usize + 1)]),
                            _ => None,
                        },
                        active: slot.active || matches!(act, SelectionToolbarAction::Color(c) if c.is_some() && color == Some(c)),
                        enabled: slot.enabled,
                        group_break_before: act.group_break_before(),
                    }
                })
                .collect()
        };
        let mut metrics = SelectionToolbarMetrics::compute(theme.ui_scale, &items);
        if keys && metrics.size.width + TOOLBAR_EDGE_MARGIN * 2. > window.viewport_size().width {
            // A narrow window keeps the colors: the styles have shortcuts of their own.
            items.drain(..SelectionToolbarAction::ALL.len());
            metrics = SelectionToolbarMetrics::compute(theme.ui_scale, &items);
        }

        let placement = if layout_rev == Some(revision) {
            let Some((first, last)) = self.selection_lines(&sel, cx) else {
                self.selection_toolbar.clear_visible();
                return None;
            };
            let viewport = window.viewport_size();
            let list_vp = self.list.viewport_bounds();
            let (safe_top, safe_bottom) =
                if list_vp.size.height > px(0.) { (list_vp.top(), list_vp.bottom()) } else { (px(0.), viewport.height) };
            SelectionToolbarPlacement::resolve_lines(first, last, viewport, safe_top, safe_bottom, metrics.size).or_else(|| {
                // The bar reads keys, so it stays in sight even when the selection fills the page.
                let origin = point(
                    ((viewport.width - metrics.size.width) * 0.5).max(px(0.)).round(),
                    (safe_bottom - TOOLBAR_EDGE_MARGIN - metrics.size.height).round(),
                );
                keys.then(|| SelectionToolbarPlacement { origin, bounds: Bounds::new(origin, metrics.size), above: true })
            })
        } else if self.selection_toolbar.active_target == Some(target) {
            // Keep the bar steady for the single frame between an in-place format toggle and `on_painted`.
            self.selection_toolbar.last_placement
        } else {
            None
        };

        let Some(placement) = placement else {
            self.selection_toolbar.clear_visible();
            return None;
        };

        if self.selection_toolbar.active_target != Some(target) || self.selection_toolbar.entrance.is_none() {
            self.selection_toolbar.active_target = Some(target);
            self.selection_toolbar.entrance = Some(EnterAnim::start(cx));
        }
        let motion = self.selection_toolbar.entrance.as_mut().map_or(MotionFrame::SETTLED, |anim| anim.sample(window, cx));

        self.selection_toolbar.last_placement = Some(placement);
        self.selection_toolbar.last_formats = Some(formats);

        let entity = cx.entity();
        Some(selection_format_toolbar(&theme, metrics, placement, motion, items, move |action, window, cx| {
            entity.update(cx, |this, cx| {
                // An undo, remote change, or focus switch may land between down and up.
                if this.selection_toolbar.last_placement.is_some()
                    && this.edit.as_ref().is_some_and(|e| e.target == target && e.sel == sel)
                    && this.session.read(cx).ws.tree.revision() == revision
                {
                    this.apply_selection_toolbar_action(action, window, cx);
                }
            });
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AppConfig;
    use crate::services::config_store::ConfigStore;
    use crate::services::session::DocumentSession;
    use flowie_core::{BlockKind, Tree, ROOT};
    use flowie_doc::Workspace;
    use gpui::{point, prelude::*, size, EntityInputHandler, Modifiers, TestAppContext};

    #[gpui::test]
    fn selection_toolbar_clicks_preserve_focus_escape_and_one_step_undo(cx: &mut TestAppContext) {
        let host = flowie_ui::platform::create_host();
        cx.update(|cx| {
            flowie_ui::platform::install_platform(host.clone(), cx);
            keymap::KeymapEngine::install(&AppConfig::default(), host.as_ref(), cx);
        });
        let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
        let (row, code) = session.update(cx, |s, cx| {
            let row = s.ws.tree.create_at(ROOT, 0, "中文 Flowie");
            let code = s.ws.tree.create_at(ROOT, 1, "let n = 1;");
            s.ws.tree.set_kind(code, BlockKind::Code);
            s.commit_structure(None, None, None, false, false, cx);
            (row, code)
        });
        let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
        let (page, cx) =
            cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx).with_ephemeral("Home"));
        cx.simulate_resize(size(px(960.), px(700.)));
        cx.run_until_parked();

        // Extending a selection from the keyboard never brings the toolbar up. Releasing the
        // mouse on one does, on the next frame.
        page.update_in(cx, |p, window, cx| {
            p.start_edit(Target::Text(row), "中文".len(), window, cx);
            p.move_caret(0, true, cx);
        });
        cx.run_until_parked();
        page.update_in(cx, |p, window, cx| {
            assert!(p.selection_toolbar.last_placement.is_none());
            p.edit.as_mut().unwrap().selecting_with_mouse = true;
            p.finish_edit_pointer_selection(false, window, cx);
        });
        cx.run_until_parked();
        let bold = page.read_with(cx, |p, app| {
            let bar = p.selection_toolbar.last_placement.expect("new selection is anchored");
            let edit = p.edit.as_ref().unwrap();
            let bounds = edit.layout.as_ref().unwrap().selection_bounds(&edit.sel, &p.edit_map(app)).unwrap();
            assert!(bar.bounds.bottom() <= bounds.top() || bar.bounds.top() >= bounds.bottom());
            assert!(edit.reversed);
            assert!(!p.selection_toolbar.last_formats.unwrap().bold.active);
            point(bar.origin.x + bar.bounds.size.height * 0.5, bar.bounds.center().y)
        });
        cx.simulate_click(bold, Modifiers::none());
        cx.run_until_parked();
        page.update_in(cx, |p, window, cx| {
            assert_eq!(p.edit_text(cx), "**中文** Flowie");
            assert!(p.focus.is_focused(window));
            assert!(p.selection_toolbar.last_formats.unwrap().bold.active);
            let selected = p.edit.as_ref().unwrap().sel.clone();
            assert_eq!(&p.edit_text(cx)[selected.clone()], "中文");
            p.escape(window, cx);
            assert_eq!(p.edit.as_ref().unwrap().sel, selected);
            assert!(p.selection_toolbar.last_placement.is_none());
        });
        cx.run_until_parked();
        page.read_with(cx, |p, _| assert!(p.selection_toolbar.last_placement.is_none()));
        session.update(cx, |s, cx| s.undo(cx));
        cx.run_until_parked();
        assert_eq!(session.read_with(cx, |s, _| s.ws.tree.node(row).text.clone()), "中文 Flowie");

        // No stale button can rewrite an IME draft, a code block, or an inactive editor.
        page.update_in(cx, |p, window, cx| {
            p.start_edit(Target::Text(row), 0, window, cx);
            p.move_caret("中文".len(), true, cx);
            p.replace_and_mark_text_in_range(None, "zhong", Some(0..5), window, cx);
            assert!(p.is_composing());
            p.apply_selection_toolbar_action(SelectionToolbarAction::Bold, window, cx);
            assert!(p.is_composing());
            assert_eq!(p.edit_text(cx), "zhong Flowie");
            p.cancel_composition(Some(window), cx);
            assert_eq!(p.edit_text(cx), "中文 Flowie");
            p.start_edit(Target::Text(code), 0, window, cx);
            p.move_caret(3, true, cx);
            p.apply_selection_toolbar_action(SelectionToolbarAction::Bold, window, cx);
            assert_eq!(p.edit_text(cx), "let n = 1;");
        });
        cx.run_until_parked();
        page.read_with(cx, |p, _| assert!(p.selection_toolbar.last_placement.is_none()));
    }
}
