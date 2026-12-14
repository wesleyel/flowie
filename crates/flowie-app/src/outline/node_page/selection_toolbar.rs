//! State, suppression checks, placement, and command dispatch for `NodePage`'s
//! floating text-selection formatting toolbar.

use std::ops::Range;

use flowie_editor::selection_format::{inspect_selection_formats, FormatSlotState, SelectionFormatState};
use gpui::{prelude::*, px, AnyElement, App, Context, Window};

use crate::actions::{keymap, ActionId};
use crate::page::{PageEvent, ShellOverlayActive};
use flowie_ui::components::outline::selection_toolbar::{
    selection_format_toolbar, SelectionToolbarItem, SelectionToolbarMetrics, SelectionToolbarPlacement,
};
use flowie_ui::ui::anim::{EnterAnim, MotionFrame};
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
}

impl SelectionToolbarAction {
    pub const ALL: [Self; 6] = [Self::Bold, Self::Italic, Self::Strikethrough, Self::Highlight, Self::InlineCode, Self::Link];

    pub const fn action_id(self) -> ActionId {
        match self {
            Self::Bold => ActionId::Bold,
            Self::Italic => ActionId::Italic,
            Self::Strikethrough => ActionId::Strikethrough,
            Self::Highlight => ActionId::Highlight,
            Self::InlineCode => ActionId::InlineCode,
            Self::Link => ActionId::Link,
        }
    }

    pub const fn group_break_before(self) -> bool {
        matches!(self, Self::Highlight | Self::Link)
    }

    pub const fn wrap_delims(self) -> Option<(&'static str, &'static str)> {
        match self {
            Self::Bold => Some(("**", "**")),
            Self::Italic => Some(("*", "*")),
            Self::Strikethrough => Some(("~~", "~~")),
            Self::Highlight => Some(("==", "==")),
            Self::InlineCode => Some(("`", "`")),
            Self::Link => None,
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
        }
    }
}

/// Ephemeral UI state and single-pass format cache for the floating selection toolbar.
#[derive(Default)]
pub struct SelectionToolbarState {
    dismissed_for: Option<(Target, Range<usize>)>,
    active_target: Option<Target>,
    pub(crate) entrance: Option<EnterAnim>,
    cached_formats: Option<(u64, Target, Range<usize>, Option<SelectionFormatState>)>,
    pub last_placement: Option<SelectionToolbarPlacement>,
    pub last_formats: Option<SelectionFormatState>,
}

impl SelectionToolbarState {
    pub fn reset(&mut self) {
        self.dismissed_for = None;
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

    pub fn sync_selection(&mut self, edit: Option<&Edit>) {
        let Some(e) = edit else {
            self.dismissed_for = None;
            self.clear_visible();
            return;
        };
        if self.dismissed_for.as_ref().is_some_and(|(t, sel)| *t != e.target || *sel != e.sel) {
            self.dismissed_for = None;
        }
        if e.sel.is_empty() {
            self.dismissed_for = None;
            self.clear_visible();
        }
    }

    pub fn is_dismissed(&self, target: Target, sel: &Range<usize>) -> bool {
        self.dismissed_for.as_ref().is_some_and(|(t, s)| *t == target && s == sel)
    }

    pub fn dismiss_for_edit(&mut self, edit: Option<&Edit>) -> bool {
        let Some(e) = edit.filter(|e| !e.sel.is_empty()) else {
            let had = self.last_placement.is_some();
            self.clear_visible();
            return had;
        };
        let was_visible = self.last_placement.is_some() || !self.is_dismissed(e.target, &e.sel);
        self.dismissed_for = Some((e.target, e.sel.clone()));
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
        if self.selection_toolbar.last_placement.is_none() {
            return false;
        }
        self.selection_toolbar.dismiss_for_edit(self.edit.as_ref());
        cx.notify();
        true
    }

    /// Hide the floating selection formatting toolbar when the outline scrolls so anchored
    /// overlays never lag behind virtualized row frames or linger offscreen.
    pub(super) fn dismiss_selection_toolbar_on_scroll(&mut self) -> bool {
        if self.selection_toolbar.last_placement.is_none() {
            return false;
        }
        self.selection_toolbar.dismiss_for_edit(self.edit.as_ref())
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
            && (self.focus.is_focused(window) || window.focused(cx).is_none())
            && self.edit.as_ref().is_some_and(|e| {
                !e.sel.is_empty()
                    && !e.selecting_with_mouse
                    && e.marked.is_none()
                    && e.preedit.is_none()
                    && !self.selection_toolbar.is_dismissed(e.target, &e.sel)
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
        self.selection_toolbar.formats_for(rev, target, sel, raw).map(|f| (rev, f))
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

        if let Some((open, close)) = action.wrap_delims() {
            self.wrap(open, close, cx);
            window.focus(&self.focus, cx);
        } else {
            self.link_or_edit_capsule(window, cx);
        }
        self.selection_toolbar.sync_selection(self.edit.as_ref());
        cx.emit(PageEvent::StateInvalidated);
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

        let theme = cx.theme();
        let items: Vec<SelectionToolbarItem<SelectionToolbarAction>> = {
            let cfg = self.config.read(cx).config();
            SelectionToolbarAction::ALL
                .into_iter()
                .enumerate()
                .map(|(ix, act)| {
                    let action_id = act.action_id();
                    let slot = act.slot(&formats);
                    SelectionToolbarItem {
                        id: ("selection-toolbar-btn", ix).into(),
                        token: act,
                        icon: action_id.icon(),
                        label: action_id.label().into(),
                        shortcut: keymap::primary_key_for_action(action_id, cfg),
                        active: slot.active,
                        enabled: slot.enabled,
                        group_break_before: act.group_break_before(),
                    }
                })
                .collect()
        };
        let metrics = SelectionToolbarMetrics::compute(theme.ui_scale, &items);

        let placement = if layout_rev == Some(revision) {
            let sel_bounds = {
                let map = self.edit_map(cx);
                self.edit.as_ref().and_then(|e| e.layout.as_ref()).and_then(|layout| layout.selection_bounds(&sel, &map))
            };
            let Some(sel_bounds) = sel_bounds else {
                self.selection_toolbar.clear_visible();
                return None;
            };
            let viewport = window.viewport_size();
            let list_vp = self.list.viewport_bounds();
            let (safe_top, safe_bottom) =
                if list_vp.size.height > px(0.) { (list_vp.top(), list_vp.bottom()) } else { (px(0.), viewport.height) };
            SelectionToolbarPlacement::resolve(sel_bounds, viewport, safe_top, safe_bottom, metrics.size)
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
                this.apply_selection_toolbar_action(action, window, cx);
            });
        }))
    }
}
