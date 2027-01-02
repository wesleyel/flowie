//! Main outline editing page (`NodePage`): zoomed subtree view, inline editor,
//! block selection, virtualized height-mapped list, search filter, and drag-and-drop.

pub mod backlinks;
pub mod blocks;
pub mod capsule;
pub mod clipboard;
pub mod display;
pub mod edit_trace;
pub mod editing;
pub mod editor_view;
pub mod footer;
pub mod header;
pub mod heights;
pub mod images;
pub mod inline;
pub mod math;
pub mod navigation;
pub mod popover;
pub mod rows;
pub mod selection;
pub mod selection_toolbar;
pub mod structure;
#[cfg(test)]
mod tests;

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use flowie_core::{io, Caret, NodeId, ROOT};
use gpui::{
    canvas, div, list, prelude::*, px, AnyElement, App, Bounds, Context, DispatchPhase, Entity, EventEmitter, FocusHandle, HitboxBehavior,
    KeyDownEvent, ListAlignment, ListState, MouseButton, MouseDownEvent, Pixels, Point, Render, ScrollEvent, ScrollHandle, Window,
};

use crate::actions::parse_block_kind;
use crate::command_schema::{CommandArgs, CommandId, CommandState};
use crate::page::{in_content_column, Page, PageEvent, PageKeyContext, PageRoute, PageScroll, PageViewState, SavedEdit};
use crate::services::config_store::{ConfigEvent, ConfigStore};
use crate::services::session::{DocumentSession, SessionEvent};
use flowie_ui::command_schema::DispatchTarget;
use flowie_ui::components::{TextField, TextFieldEvent};
use flowie_ui::i18n::t;
use flowie_ui::platform::prefers_reduced_motion;
use flowie_ui::ui::anim::{apply_enter_motion, KeyedAnims, MotionAxis, MotionFrame, Tween, PRESET};
use flowie_ui::ui::theme::ActiveTheme;

use flowie_editor::page_model::PageModel;
use flowie_editor::reconcile::{self, EditSpan};
pub use flowie_editor::{BlockSel, Target};
pub type Anims = KeyedAnims<NodeId>;
use heights::Heights;
use inline::Inline;
use navigation::WheelScroll;
use popover::PopoverState;
use structure::DropTarget;

pub const HEAD: usize = 1;

/// Commands that mutate outline content or structure and are locked during Reading Mode.
/// Folding (including whole-page depth steps), display toggles,
/// navigation, and search remain enabled.
pub(crate) fn is_mutating_outline_command(id: &str) -> bool {
    matches!(
        id,
        "edit.newline"
            | "edit.line_break"
            | "edit.note"
            | "edit.indent"
            | "edit.outdent"
            | "edit.backspace"
            | "edit.delete"
            | "edit.delete_word"
            | "edit.kill_line"
            | "edit.yank"
            | "edit.cut"
            | "edit.paste"
            | "edit.undo"
            | "edit.redo"
            | "format.wrap"
            | "format.color_cycle"
            | "format.color"
            | "format.block_kind"
            | "format.bar"
            | "format.link"
            | "format.link_to_bullet"
            | "outline.complete"
            | "outline.move_up"
            | "outline.move_down"
            | "outline.delete"
            | "outline.duplicate"
            | "outline.move_to"
            | "outline.mirror"
            | "outline.toggle_template"
    )
}

/// The outline keeps its selection while a nested field owns input. GPUI
/// resolves actions before key-down; let the field handle its own edits first,
/// then stop leftover writes (e.g. Shift+Enter) before they reach the page.
fn guard_outline_field_action(focus: FocusHandle) -> impl Fn(&DispatchTarget, &mut Window, &mut App) {
    move |action, window, cx| {
        let writes = action.target.command_id().is_some_and(|id| is_mutating_outline_command(id.as_str()));
        if !writes || !focus.is_focused(window) {
            cx.propagate();
        }
    }
}

#[derive(Clone, Debug)]
pub struct Preedit {
    pub text: String,
    pub before_caret: Option<Caret>,
    pub base_source: NodeId,
    pub base_text: String,
    pub base_sel: Range<usize>,
    pub base_reversed: bool,
    pub rev: u64,
}

impl Preedit {
    fn matches(&self, target: Target, tree: &flowie_core::Tree) -> bool {
        let id = target.node();
        if (id != ROOT && !tree.contains(id)) || tree.source(id) != self.base_source {
            return false;
        }
        let Some(node) = tree.get(self.base_source) else { return false };
        match target {
            Target::Text(_) => node.text == self.base_text,
            Target::Note(_) => node.note == self.base_text,
        }
    }
}

// Between a session event and the next input-system notification, the old
// composition can still finish. A new selection or edit supersedes this guard.
enum ImeReset {
    Retargeted,
    OldMark(Range<usize>),
}

pub struct Edit {
    pub target: Target,
    pub sel: Range<usize>,
    pub reversed: bool,
    pub marked: Option<Range<usize>>,
    pub preedit: Option<Preedit>,
    ime_reset: Option<ImeReset>,
    pub layout: Option<flowie_ui::text::editor::EditLayout>,
    pub layout_map: Option<flowie_ui::text::rich::EditMap>,
    pub layout_raw_len: usize,
    pub layout_rev: Option<u64>,
    pub bounds: Option<Bounds<Pixels>>,
    pub cached_map: Option<(u64, u64, Option<Range<usize>>, bool, flowie_ui::text::rich::EditMap)>,
    /// Where the caret last rested. The syntax shown there stays while a selection starts, so
    /// text doesn't move under the pointer or a held Shift.
    rested: Option<usize>,
    pub selecting_with_mouse: bool,
    pub mouse_dragged: bool,
    pub mouse_anchor: Option<usize>,
    pub selected_atom_on_press: Option<Range<usize>>,
    /// The link or date a click is on, which shows its card once the button is up.
    pub pressed_capsule: Option<capsule::CapsuleSpan>,
    /// Styles switched on or off at a bare caret, waiting for text to apply to.
    pending: Option<PendingStyles>,
    /// A selection just formatted, and the offset past its style where Right leaves it.
    formatted: Option<(Range<usize>, usize)>,
}

/// Styles for the text typed next at `at`. They lapse once the caret or `text` changes.
#[derive(Clone)]
struct PendingStyles {
    at: usize,
    text: String,
    styles: Vec<flowie_editor::rich_edit::StyleMarkers>,
    /// `Some(None)` takes the surrounding color off.
    color: Option<Option<u8>>,
}

impl PendingStyles {
    fn is_empty(&self) -> bool {
        self.styles.is_empty() && self.color.is_none()
    }
}

impl Edit {
    pub fn new(target: Target, offset: usize) -> Edit {
        Edit {
            target,
            sel: offset..offset,
            reversed: false,
            marked: None,
            preedit: None,
            ime_reset: None,
            layout: None,
            layout_map: None,
            layout_raw_len: 0,
            layout_rev: None,
            bounds: None,
            cached_map: None,
            rested: None,
            selecting_with_mouse: false,
            mouse_dragged: false,
            mouse_anchor: None,
            selected_atom_on_press: None,
            pressed_capsule: None,
            pending: None,
            formatted: None,
        }
    }

    fn bookmark(&self) -> SavedEdit {
        match &self.preedit {
            Some(p) => SavedEdit { target: self.target, selection: p.base_sel.clone(), reversed: p.base_reversed },
            None => SavedEdit { target: self.target, selection: self.sel.clone(), reversed: self.reversed },
        }
    }

    pub fn caret(&self) -> usize {
        if self.reversed {
            self.sel.start
        } else {
            self.sel.end
        }
    }

    /// Whether the caret is where the user left it, rather than on its way with a selection.
    fn rests(&self) -> bool {
        self.sel.is_empty() && self.marked.is_none() && !self.selecting_with_mouse
    }

    /// The place whose syntax the line shows as typed (`EditMap::revealing`). Composed text
    /// counts whole, so nothing folds or unfolds while it grows.
    pub fn reveal(&self) -> Option<Range<usize>> {
        match &self.marked {
            Some(m) => Some(self.sel.start.min(m.start)..self.sel.end.max(m.end)),
            None if self.rests() => Some(self.sel.clone()),
            None => self.rested.map(|at| at..at),
        }
    }

    fn note_rest(&mut self) {
        if self.rests() {
            self.rested = Some(self.sel.start);
        }
    }
}

pub struct NodePage {
    pub session: Entity<DocumentSession>,
    pub config: Entity<ConfigStore>,
    math_font_choice: mathglyph::MathFontChoice,
    pub focus: FocusHandle,
    /// What the page shows, apart from how it draws it.
    pub model: PageModel,
    /// A link may override saved folds for this visit only, never for a different page.
    link_folds: Option<(NodeId, bool)>,
    pub page_scrolls: HashMap<NodeId, PageScroll>,
    pub(crate) edit_trace: edit_trace::EditTrace,
    prepared_zoom: Option<navigation::PreparedZoom>,
    zoom_origin: Option<std::rc::Rc<crate::page::ZoomOrigin>>,
    child_placement: Option<navigation::ChildPlacement>,
    /// Suppress title snapping at a restored offset until the viewport moves.
    restored_top: Option<gpui::ListOffset>,
    title_settle_suppressed: std::rc::Rc<std::cell::Cell<bool>>,
    pub search_field: Entity<TextField>,
    /// Only populated when the search itself hid the editor. Never retain a live
    /// input handler, composing range or layout while the row is off screen.
    filtered_selection: Option<SavedEdit>,
    search_task: Option<gpui::Task<()>>,
    /// Refines a large page's height estimates between frames (`refine_when_idle`).
    refine_task: Option<gpui::Task<()>>,
    /// Numbers of the numbered-list rows drawn at this revision.
    numbering: flowie_doc::numbering::Numbering,
    last_completed_search: Option<navigation::CompletedSearch>,
    search_count: navigation::SearchCountCache,
    /// The reading-mode find cursor belongs to the displayed occurrence, not the editor.
    reading_match: Option<NodeId>,
    pending_find: Option<navigation::PendingFind>,
    /// A breadcrumb asked to keep the search when the page zooms to this node.
    keep_search_for: Option<NodeId>,
    pub search_open: bool,
    pub search_tween: Option<(Tween, f32)>,
    /// How many times the page read all its rows again (tests tell splices from refreshes).
    #[cfg(test)]
    full_refreshes: usize,
    pub list: ListState,
    pub edit: Option<Edit>,
    /// Last non-empty default `(stem, full)` link labels of the edited text source, so renaming a
    /// target updates unaliased backlinks even across an empty intermediate edit (`⌘A` → `⌫`).
    pending_rename_base: Option<(NodeId, String, String)>,
    pub mouse_block: bool,
    pub anims: Anims,
    pub zoom_tween: Option<Tween>,
    pub zoom_direction: i8,
    pub title_scroll: f32,
    pub title_collapsed: f32,
    pub title_settle: Option<gpui::Task<()>>,
    pub drop: Option<DropTarget>,
    pub menu_target: Option<NodeId>,
    pub(crate) drag_state: Option<structure::ActiveDragState>,
    pub inline: Option<Inline>,
    /// A slash or tag menu hidden because nothing matched, with the query that emptied it.
    /// It comes back when that query is shortened or changed into one that matches.
    inline_hidden: Option<(Inline, String)>,
    inline_link_search: Option<inline::InlineLinkSearch>,
    pub inline_entries_len: usize,
    pub popup_scroll: ScrollHandle,
    pub popover: PopoverState,
    pub popover_scroll: ScrollHandle,
    pub capsule_panel: Option<capsule::CapsulePanel>,
    pub capsule_card: Option<capsule::CapsuleCard>,
    math_preview: Option<math::MathPreview>,
    /// The arrow keys brought the caret where it is.
    passing_math: bool,
    pub capsule_menu: Option<capsule::CapsuleMenu>,
    pub selection_toolbar: selection_toolbar::SelectionToolbarState,
    pub expanded_backlinks: HashSet<NodeId>,
    /// How many backlinks, and how many mirrors, the footer lists; "Show more" adds
    /// [`footer::FOOTER_PAGE`].
    pub(crate) footer_shown: footer::FooterPages,
    /// The bullet the caret went into while it showed in the search results: it stays in them
    /// while edited, though edits make it stop matching. A bullet the caret was already in when
    /// the query changed gets no such pass.
    pub(crate) search_keep: Option<NodeId>,
    /// The footer's backlinks and mirrors in outline order, for the page and outline revision
    /// they were read at.
    footer_refs: Option<(footer::FooterKey, std::rc::Rc<footer::FooterRefs>)>,
    pub expanded_backlink_texts: HashSet<NodeId>,
    pub(crate) inline_query_pages: HashMap<NodeId, usize>,
    pub kill_buffer: String,
    pub wheel: WheelScroll,
    pub(super) scroll_active: bool,
    pub(super) scroll_idle_deadline: Option<flowie_ui::platform::Instant>,
    pub(super) scroll_idle_task: Option<gpui::Task<()>>,
    scroll_capture_top: Option<gpui::ListOffset>,
    #[cfg(test)]
    pub(super) scroll_idle_spawns: usize,
    #[cfg(test)]
    pub(super) scroll_idle_wakeups: std::cell::Cell<usize>,
    #[cfg(test)]
    pub(super) refine_wakeups: usize,
    #[cfg(test)]
    pub(super) render_count: usize,
    pub heights: Heights,
    pub follow_edit: u8,
    /// A row to bring into view over the next frames, and how many frames are left: see
    /// [`NodePage::reveal_followed`].
    pub follow_row: Option<(NodeId, u8)>,
    /// Request the edited line once it has been laid out after text input.
    reveal_input_caret: bool,
    pending_text_input_sync: bool,
    focus_subs_window: Option<gpui::AnyWindowHandle>,
    _focus_subscriptions: Vec<gpui::Subscription>,
    pub reading_mode: bool,
    pub ephemeral: bool,
    /// True when hosted inside `PageHost` alongside the shared `OutlineSidebar`
    /// (including ephemeral built-in readers like What's New, excluding modal popups).
    pub shares_host_sidebar: bool,
    pub compact_capture: bool,
    pub reference_session: Option<Entity<DocumentSession>>,
    pub(crate) show_first_capture: bool,
    pub root_title: Option<gpui::SharedString>,
    updater: Option<Entity<crate::services::updater::UpdateService>>,
    _updater_sub: Option<gpui::Subscription>,
    /// Live sidebar width override during drag resize (in scaled pixels).
    pub sidebar_inset_override: Option<f32>,
    /// Locked target reading-pane width while the desktop sidebar animates push/pull,
    /// preventing per-frame height-map invalidation and text reflow flicker.
    pub sidebar_motion_width: Option<f32>,
    /// Current animated visible desktop sidebar width (used by top chrome clearance).
    pub sidebar_visual_width: Option<f32>,
    pub(crate) calendar_button_bounds: std::rc::Rc<std::cell::Cell<Option<Bounds<Pixels>>>>,
    /// The latest `HistoryApplied` seq this page applied itself (its event is then skipped).
    history_seen: u64,
    /// `targets()` for one state of the tree, rows and selection (`selection::TargetsKey`).
    targets_cache: std::cell::RefCell<Option<selection::TargetsMemo>>,
    /// Pre-resolved row/display index spans for `self.model.block`.
    block_range_cache: std::cell::RefCell<selection::BlockRangeCache>,
    /// Active inline completion popup entries keyed by `(tree_id, content_rev, kind, node, start, query)`.
    inline_cache: std::cell::RefCell<inline::InlineCache>,
    /// Cached `{{query …}}` evaluations keyed by `(node_id, trimmed_expr)`.
    inline_query_cache: std::cell::RefCell<rows::InlineQueryCache>,
    _subscriptions: Vec<gpui::Subscription>,
}

impl NodePage {
    pub fn new(
        session: Entity<DocumentSession>,
        config: Entity<ConfigStore>,
        initial_zoom: NodeId,
        initial_scrolls: HashMap<NodeId, PageScroll>,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        let find_shortcut = crate::actions::keymap::keys_for("find", config.read(cx).config()).into_iter().next().unwrap_or_default();
        let search_field = {
            let submit_focus = focus.clone();
            let escape_focus = focus.clone();
            cx.new(move |cx| {
                let _ = find_shortcut;
                TextField::new(cx)
                    .with_placeholder_fn(|| t!("common.search").into())
                    .with_leading_icon("search")
                    .with_clear_button(true)
                    .with_width(240.)
                    .on_submit(move |_, window, cx| window.focus(&submit_focus, cx))
                    .on_escape(move |window, cx| window.focus(&escape_focus, cx))
            })
        };

        let sub_search = cx.subscribe(&search_field, |this, _, event: &TextFieldEvent, cx| match event {
            TextFieldEvent::Changed(next) => {
                this.set_query(next.clone(), cx);
            }
            TextFieldEvent::Submitted(_) => this.submit_search(cx),
            TextFieldEvent::Escape => this.dismiss_search(cx),
            TextFieldEvent::Blurred => this.filtered_selection = None,
        });

        let sub_session = cx.subscribe(&session, |this, _, event: &SessionEvent, cx| match event {
            SessionEvent::TreeChanged { origin, outcome, animate, follow } => {
                if *origin == Some(cx.entity_id()) {
                    return;
                }
                this.on_external_tree_change(outcome, *animate, *follow, cx);
            }
            SessionEvent::HistoryApplied { caret, outcome, seq } => {
                if *seq > this.history_seen {
                    this.history_seen = *seq;
                    this.on_history_applied(*caret, outcome, None, cx);
                }
            }
            SessionEvent::DisplayPrefChanged => {
                let hide = this.session.read(cx).hide_completed;
                if hide {
                    if let Some(id) = this.editing_node() {
                        let tree = &this.session.read(cx).ws.tree;
                        if !tree.contains(id) || tree.content(id).completed {
                            this.set_edit_only(None, cx);
                        }
                    }
                }
                let query_sources: Vec<NodeId> = {
                    let tree = &this.session.read(cx).ws.tree;
                    if tree.has_inline_queries() {
                        tree.inline_query_sources().collect()
                    } else {
                        Vec::new()
                    }
                };
                for qid in query_sources {
                    this.heights.invalidate_row(qid);
                }
                this.refilter(true, cx);
                cx.notify();
            }
            SessionEvent::WorkspaceReset => {
                this.heights.sync_template_slots(&this.session.read(cx).templates);
                this.model.ghosts.clear();
                this.anims.clear();
                this.drop = None;
                this.menu_target = None;
                this.drag_state = None;
                this.model.zoom = ROOT;
                this.link_folds = None;
                this.prepared_zoom = None;
                this.zoom_origin = None;
                this.child_placement = None;
                this.restored_top = None;
                this.title_settle_suppressed.set(false);
                this.page_scrolls.clear();
                this.popover.close();
                this.capsule_panel = None;
                this.capsule_card = None;
                this.capsule_menu = None;
                this.selection_toolbar.reset();
                this.expanded_backlinks.clear();
                this.footer_shown = footer::FooterPages::default();
                this.expanded_backlink_texts.clear();
                this.inline_query_pages.clear();
                this.model.block = None;
                this.set_edit_only(None, cx);
                this.clear_pending_rename();
                this.close_inline();
                this.inline_cache.borrow_mut().clear();
                this.inline_query_cache.borrow_mut().clear();
                this.clear_reading_match();
                this.model.query.clear();
                this.model.search_expanded.clear();
                this.model.search_sticky_nodes.clear();
                this.search_field.update(cx, |f, cx| f.set_text("", false, cx));
                this.refresh_reset(cx);
                cx.notify();
            }
            SessionEvent::TemplatesChanged => {
                this.heights.sync_template_slots(&this.session.read(cx).templates);
                if !this.model.query.is_empty() && this.parse_query(&this.model.query, cx).needs_templates() {
                    this.filter_rows(cx);
                }
                let query_sources: Vec<NodeId> = {
                    let tree = &this.session.read(cx).ws.tree;
                    if tree.has_inline_queries() {
                        tree.inline_query_sources().collect()
                    } else {
                        Vec::new()
                    }
                };
                for qid in query_sources {
                    this.heights.invalidate_row(qid);
                }
                cx.notify();
            }
            _ => {}
        });

        let sub_config = cx.subscribe(&config, |this, _, event: &ConfigEvent, cx| {
            if matches!(event, ConfigEvent::Changed { .. } | ConfigEvent::ReloadedFromDisk) {
                this.heights.edges.1 = None;
                this.heights.bounds_stale = true;
                this.heights.invalidate();
                let next_font = this.config.read(cx).config().math_font;
                if std::mem::replace(&mut this.math_font_choice, next_font) != next_font {
                    if let Some(edit) = this.edit.as_mut() {
                        edit.layout = None;
                        edit.layout_map = None;
                        edit.layout_rev = None;
                        edit.layout_raw_len = 0;
                        edit.bounds = None;
                    }
                }
                let footer_ix = this.model.display.len() + HEAD;
                if footer_ix < this.list.item_count() {
                    this.list.remeasure_items(footer_ix..footer_ix + 1);
                }
                cx.notify();
            }
        });

        let math_font_choice = config.read(cx).config().math_font;
        let mut page = Self {
            session,
            config,
            math_font_choice,
            focus,
            model: PageModel::new(initial_zoom),
            link_folds: None,
            page_scrolls: initial_scrolls,
            edit_trace: Default::default(),
            prepared_zoom: None,
            zoom_origin: None,
            child_placement: None,
            restored_top: None,
            title_settle_suppressed: std::rc::Rc::new(std::cell::Cell::new(false)),
            search_field,
            filtered_selection: None,
            search_task: None,
            refine_task: None,
            numbering: Default::default(),
            last_completed_search: None,
            search_count: navigation::SearchCountCache::default(),
            reading_match: None,
            pending_find: None,
            keep_search_for: None,
            search_open: false,
            search_tween: None,
            #[cfg(test)]
            full_refreshes: 0,
            list: ListState::new(0, ListAlignment::Top, px(200.)),
            edit: None,
            pending_rename_base: None,
            mouse_block: false,
            anims: Anims::default(),
            zoom_tween: None,
            zoom_direction: 1,
            title_scroll: 0.,
            title_collapsed: 0.,
            title_settle: None,
            drop: None,
            menu_target: None,
            drag_state: None,
            inline: None,
            inline_hidden: None,
            inline_link_search: None,
            inline_entries_len: 0,
            popup_scroll: ScrollHandle::new(),
            popover: PopoverState::default(),
            popover_scroll: ScrollHandle::new(),
            capsule_panel: None,
            capsule_card: None,
            math_preview: None,
            passing_math: false,
            capsule_menu: None,
            selection_toolbar: selection_toolbar::SelectionToolbarState::default(),
            expanded_backlinks: HashSet::new(),
            footer_shown: footer::FooterPages::default(),
            search_keep: None,
            footer_refs: None,
            expanded_backlink_texts: HashSet::new(),
            inline_query_pages: HashMap::new(),
            kill_buffer: String::new(),
            wheel: WheelScroll::default(),
            scroll_active: false,
            scroll_idle_deadline: None,
            scroll_idle_task: None,
            scroll_capture_top: None,
            #[cfg(test)]
            scroll_idle_spawns: 0,
            #[cfg(test)]
            scroll_idle_wakeups: std::cell::Cell::new(0),
            #[cfg(test)]
            refine_wakeups: 0,
            #[cfg(test)]
            render_count: 0,
            heights: Heights::default(),
            follow_edit: 0,
            follow_row: None,
            reveal_input_caret: false,
            pending_text_input_sync: false,
            focus_subs_window: None,
            _focus_subscriptions: Vec::new(),
            reading_mode: false,
            ephemeral: false,
            shares_host_sidebar: false,
            compact_capture: false,
            reference_session: None,
            show_first_capture: false,
            root_title: None,
            updater: None,
            _updater_sub: None,
            sidebar_inset_override: None,
            sidebar_motion_width: None,
            sidebar_visual_width: None,
            calendar_button_bounds: Default::default(),
            history_seen: 0,
            targets_cache: Default::default(),
            block_range_cache: Default::default(),
            inline_cache: Default::default(),
            inline_query_cache: Default::default(),
            _subscriptions: vec![sub_search, sub_session, sub_config],
        };
        page.refresh_reset(cx);
        page.restore_scroll();
        page
    }

    pub fn with_ephemeral(mut self, root_title: impl Into<gpui::SharedString>) -> Self {
        self.ephemeral = true;
        self.root_title = Some(root_title.into());
        self
    }

    pub fn set_updater(&mut self, updater: Entity<crate::services::updater::UpdateService>, cx: &mut Context<Self>) {
        let sub = cx.subscribe(&updater, |_, _, ev: &crate::services::updater::UpdateEvent, cx| {
            if matches!(ev, crate::services::updater::UpdateEvent::StateChanged) {
                cx.notify();
            }
        });
        self._updater_sub = Some(sub);
        self.updater = Some(updater);
    }

    /// Whether the top-bar sidebar toggle should surface the subtle accent update dot:
    /// only on non-web hosts when an unskipped update is active and the desktop sidebar is hidden
    /// (collapsed or in narrow-window drawer mode).
    pub fn show_sidebar_update_dot(&self, desktop_sidebar_visible: bool, cx: &App) -> bool {
        (!self.ephemeral || self.shares_host_sidebar)
            && !desktop_sidebar_visible
            && flowie_ui::platform::host(cx).capabilities().supports_desktop_update_badge()
            && self.updater.as_ref().is_some_and(|u| u.read(cx).indicator_release(cx).is_some())
    }

    /// Configure this `NodePage` as a compact embedded Quick Capture editor backed by its scratch
    /// `session` while consulting `reference_session` read-only for completion and link previews.
    pub fn with_compact_capture(mut self, reference_session: Entity<DocumentSession>) -> Self {
        self.ephemeral = true;
        self.compact_capture = true;
        self.reference_session = Some(reference_session);
        self
    }

    /// Session queried read-only for cross-outline autocomplete (`[[`, `#`, `@`, `/templates`)
    /// and internal-link hover previews.
    pub(super) fn lookup_session(&self) -> &Entity<DocumentSession> {
        self.reference_session.as_ref().unwrap_or(&self.session)
    }

    pub fn is_transient_popup_open(&self) -> bool {
        self.inline.is_some() || self.popover.any_open() || self.capsule_panel.is_some() || self.capsule_menu.is_some()
    }

    pub fn is_editing_note(&self) -> bool {
        matches!(self.edit_target(), Some(Target::Note(_)))
    }

    pub fn is_composing(&self) -> bool {
        self.edit.as_ref().is_some_and(|e| e.marked.is_some() || e.preedit.is_some())
    }

    fn wheel_text_size_action(&self, event: &ScrollEvent, window: &Window, cx: &App) -> Option<crate::actions::ActionId> {
        use crate::actions::ActionId;
        use gpui::{Modifiers, ScrollDelta, ScrollSource, TouchPhase};

        // A wheel notch can span several lines on Windows, Wayland and X11.
        // Resize once per whole-line event. Keep fractional and pixel input for scrolling.
        let ScrollDelta::Lines(lines) = event.delta else { return None };
        if event.modifiers != Modifiers::control()
            || lines.x != 0.
            || lines.y == 0.
            || lines.y.fract() != 0.
            || event.source != ScrollSource::Pointer
            || event.touch_phase != TouchPhase::Moved
            || !crate::actions::keymap::supports_outline_ctrl_wheel(cx.platform_info())
            || !self.focus.is_focused(window)
            || self.compact_capture
            || self.is_transient_popup_open()
            || self.is_composing()
            || cx.has_active_drag()
            || cx.try_global::<crate::page::ShellOverlayActive>().is_some_and(|g| g.0)
        {
            return None;
        }
        Some(if lines.y > 0. { ActionId::IncreaseOutlineText } else { ActionId::DecreaseOutlineText })
    }

    pub fn clear_block_to_edit(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(b) = self.model.block.take() else {
            return false;
        };
        let target_id = {
            let tree = &self.session.read(cx).ws.tree;
            if tree.contains(b.head) {
                Some(b.head)
            } else {
                self.model.rows.first().map(|r| r.id)
            }
        };
        if let Some(id) = target_id {
            let len = self.session.read(cx).ws.tree.content(id).text.len();
            self.begin_edit(Target::Text(id), len, false, cx);
        }
        cx.emit(PageEvent::StateInvalidated);
        cx.notify();
        true
    }

    pub fn caret(&self) -> Option<Caret> {
        self.edit.as_ref().map(|e| Caret { node: e.target.node(), offset: e.caret(), in_note: matches!(e.target, Target::Note(_)) })
    }

    pub fn request_caret_reveal(&mut self) {
        if self.edit.is_some() {
            self.reveal_input_caret = true;
        }
    }

    pub fn set_reading_mode(&mut self, enabled: bool, cx: &mut Context<Self>) {
        if self.reading_mode == enabled {
            return;
        }
        if enabled {
            self.cancel_composition(None, cx);
        }
        self.pending_find = None;
        self.reading_mode = enabled;
        self.clear_reading_match();
        if enabled {
            self.set_edit_only(None, cx);
            self.model.block = None;
            self.close_inline();
            self.capsule_panel = None;
            self.capsule_menu = None;
            self.drop = None;
            self.drag_state = None;
        }
        cx.emit(PageEvent::StateInvalidated);
        cx.notify();
    }

    /// Search and page history can both outlive the text or the exact mirror
    /// occurrence. Validate against the current (not filtered-out) rows.
    fn edit_from_bookmark(&self, saved: &SavedEdit, cx: &App) -> Option<Edit> {
        let tree = &self.session.read(cx).ws.tree;
        let id = saved.target.node();
        if !tree.contains(id) || (id != self.model.zoom && self.model.resolve_row_index_in(id, tree).is_none()) {
            return None;
        }
        let content = tree.content(id);
        let text = match saved.target {
            Target::Text(_) => &content.text,
            Target::Note(_) => &content.note,
        };
        let clamp = |offset: usize| text.floor_char_boundary(offset.min(text.len()));
        let mut editor = Edit::new(saved.target, 0);
        editor.sel = clamp(saved.selection.start)..clamp(saved.selection.end);
        editor.reversed = saved.reversed;
        Some(editor)
    }

    pub fn set_edit_only(&mut self, edit: Option<Edit>, cx: &mut App) {
        self.pending_find = None;
        // Any explicit selection, zoom, workspace reset or switch to reading
        // mode supersedes the editor suspended by a previous filter.
        self.filtered_selection = None;
        let edit = if self.reading_mode { None } else { edit };
        let prev = self.edit.as_ref().map(|e| e.target);
        let next = edit.as_ref().map(|e| e.target);
        let node = edit.as_ref().map(|e| e.target.node());
        self.reveal_input_caret = false;
        if node.is_some() && !self.model.query.is_empty() {
            self.search_keep = node;
        }
        self.edit = edit;
        if self.edit.is_some() {
            self.model.block = None;
        }
        if prev != next {
            self.invalidate_query_row_if_needed(prev, cx);
            self.invalidate_query_row_if_needed(next, cx);
            self.seed_pending_rename(next, cx);
        }
        self.session.update(cx, |s, _| s.set_editing_node(node));
        if node.is_none() {
            self.trace_edit(prev.map(|t| t.node()), cx);
        }
    }

    pub(super) fn seed_pending_rename(&mut self, target: Option<Target>, cx: &App) {
        self.pending_rename_base = match target {
            Some(Target::Text(id)) => {
                let s = self.session.read(cx);
                if s.ws.tree.contains(id) {
                    let src = s.ws.tree.source(id);
                    let (stem, full) = flowie_core::markup::default_link_labels_for_text(&s.ws.tree.content(id).text);
                    (!stem.is_empty() || !full.is_empty()).then_some((src, stem, full))
                } else {
                    None
                }
            }
            _ => None,
        };
    }

    pub(super) fn clear_pending_rename(&mut self) {
        self.pending_rename_base = None;
    }

    pub(super) fn seal_history(&mut self, cx: &mut App) {
        self.session.update(cx, |s, _| s.ws.history.seal());
        self.clear_pending_rename();
    }

    pub(super) fn invalidate_query_row_if_needed(&mut self, target: Option<Target>, cx: &App) {
        let Some(Target::Text(id)) = target else { return };
        let src = {
            let s = self.session.read(cx);
            s.ws.tree.is_inline_query(id).then(|| s.ws.tree.source(id))
        };
        if let Some(src) = src {
            self.heights.invalidate_row(src);
        }
    }

    pub fn set_block_only(&mut self, block: Option<BlockSel>, cx: &mut App) {
        let block = if self.reading_mode { None } else { block };
        self.model.block = block;
        if self.model.block.is_some() {
            self.pending_find = None;
            self.filtered_selection = None;
            if let Some(e) = self.edit.as_mut() {
                e.marked = None;
                e.preedit = None;
            }
            self.edit = None;
            self.clear_pending_rename();
            self.close_inline();
            self.session.update(cx, |s, _| s.set_editing_node(None));
        }
    }

    pub fn commit_structure(&mut self, before: Option<Caret>, keep_caret: bool, cx: &mut Context<Self>) {
        let (removed, local_changes) = self.session.update(cx, |s, _| {
            let removed = s.ws.tree.journal_removed();
            let local_changes = (self.search_task.is_none() && s.ws.tree.journal().len() <= display::MAX_SPLICED_CHANGES)
                .then(|| s.ws.tree.journal().to_vec());
            (removed, local_changes)
        });
        for n in removed {
            self.model.ghosts.insert(n.id, n);
        }
        if let Some(changes) = local_changes.as_deref() {
            self.heights.invalidate_backlinks(&self.session.read(cx).ws.tree, changes);
        }
        let after = self.caret();
        let follow = after != before || (keep_caret && before.is_some_and(|c| self.row_on_screen(c.node)));
        let origin = cx.entity_id();
        let mirror_step = self.session.update(cx, |s, cx| {
            // No-op commands and open transactions don't create a history step of their own.
            let mirror_step = before.zip(after).filter(|(from, to)| {
                from.node.is_virtual() && !to.node.is_virtual() && !s.ws.in_transaction() && !s.ws.tree.journal().is_empty()
            });
            s.commit_edit(Some(origin), true, follow, cx, |ws| ws.commit_with_imports(before, after, None));
            mirror_step
        });
        if !self.model.query.is_empty() {
            if let Some(changes) = local_changes {
                if !self.try_incremental_search_refresh(&changes, &[], true, cx) {
                    self.refresh(true, cx);
                }
            } else if self.search_task.is_some() {
                self.filter_rows(cx);
            } else {
                self.refresh(true, cx);
            }
        } else if let Some(changes) = local_changes {
            if !self.try_incremental_outline_refresh(&changes, true, cx) {
                self.refresh(true, cx);
            }
        } else {
            self.refresh(true, cx);
        }
        // Only the refreshed outline knows which visible occurrence the edit actually landed on.
        let remapped = self.settle_edit_on_row(before.map(|c| c.node), cx);
        if let (Some((from, to)), Some(row)) = (mirror_step, remapped.filter(|id| id.is_virtual())) {
            self.session.update(cx, |s, _| s.ws.history.settle_mirror_caret(&s.ws.tree, from, to, row));
        }
        self.trace_edit(before.map(|c| c.node), cx);
        if follow {
            self.follow_edit();
            if self.edit.is_some() {
                self.reveal_input_caret = true;
            }
        }
        cx.notify();
    }

    /// Structural edits put the caret on the real node they touched, but inside a mirror that node
    /// is shown under a virtual row id (and possibly also at its own place on the page). Move the
    /// edit onto the visible row for that node closest to the row it came from (`near`).
    fn settle_edit_on_row(&mut self, near: Option<NodeId>, cx: &mut App) -> Option<NodeId> {
        let e = self.edit.as_ref()?;
        let id = e.target.node();
        if id == self.model.zoom {
            return None;
        }
        let from_mirror = near.is_some_and(|n| n.is_virtual());
        // A supplied virtual id already names the exact occurrence. Falling
        // back to the first copy after its previous child disappears loses it.
        if (!from_mirror || id.is_virtual()) && self.model.row_index(id).is_some() {
            return None;
        }
        let best = {
            let tree = &self.session.read(cx).ws.tree;
            let real = tree.resolve(id);
            let anchor = near.and_then(|n| self.model.row_index(n));
            self.model
                .rows
                .iter()
                .enumerate()
                .filter(|(_, r)| tree.resolve(r.id) == real)
                .min_by_key(|(ix, _)| anchor.map_or(0, |a| ix.abs_diff(a)))
                .map(|(_, r)| r.id)
        };
        let row = best.filter(|&row| row != id)?;
        let mut moved = Edit::new(
            match e.target {
                Target::Note(_) => Target::Note(row),
                Target::Text(_) => Target::Text(row),
            },
            0,
        );
        moved.sel = e.sel.clone();
        moved.reversed = e.reversed;
        self.trace_remap(id, row);
        self.set_edit_only(Some(moved), cx);
        Some(row)
    }

    pub fn commit_typing(&mut self, src: NodeId, before: Option<Caret>, cx: &mut Context<Self>) {
        let after = self.caret();
        let origin = cx.entity_id();
        // The commit consumes the journal. Use the source edit itself, not
        // other rows whose default labels followed this rename.
        {
            use flowie_core::tree::Field;
            let tree = &self.session.read(cx).ws.tree;
            if let Some(edit) = tree.journal().iter().find(|c| c.id == src && matches!(c.field(), Some(Field::Text | Field::Note))) {
                self.heights.invalidate_backlinks(tree, std::slice::from_ref(edit));
            }
        }
        self.session.update(cx, |s, cx| s.commit_typing(origin, src, before, after, cx));
        self.heights.invalidate_row(src);
        let (rev, content_rev) = {
            let tree = &self.session.read(cx).ws.tree;
            (tree.revision(), tree.content_rev())
        };
        self.heights.sync_revision(rev, content_rev);
        self.reveal_input_caret = self.edit.is_some();
        if let Some(id) = self.editing_node() {
            let item_ix = {
                let tree = &self.session.read(cx).ws.tree;
                self.list_item_in(id, tree)
            };
            if let Some(item_ix) = item_ix {
                let view = self.list.viewport_bounds();
                let on_screen = self.list.bounds_for_item(item_ix).is_some_and(|b| b.top() < view.bottom() && b.bottom() > view.top());
                if !on_screen {
                    // Start layout at the unmounted row, independent of its estimated height.
                    self.list.scroll_to(gpui::ListOffset { item_ix, offset_in_item: px(0.) });
                    self.model.display_pos.set_scroll_top_row(item_ix.saturating_sub(HEAD));
                }
            }
        }
        cx.notify();
    }

    /// Bring every piece of page state that names a bullet back in line with the tree: the zoomed
    /// page, the edited text and its selection, the block selection, the inline popup, popovers and
    /// the drop target. Changes the page did not make itself (undo/redo, sync, an agent, a macro
    /// that rolled back) can remove or shorten any of them before the page hears about it.
    /// Returns whether the zoomed page was gone (the zoom is then Home and the list needs a reset).
    pub(crate) fn reconcile_with_tree(&mut self, cx: &mut App) -> bool {
        let session = self.session.clone();
        let ref_session = self.reference_session.clone();
        let marked = self.edit.as_ref().and_then(|e| e.marked.clone());
        let preserved_preedit = self.edit.as_ref().and_then(|e| {
            let p = e.preedit.as_ref()?;
            p.matches(e.target, &session.read(cx).ws.tree).then(|| e.sel.clone())
        });
        let mut dummy_popover = PopoverState::default();
        let out = reconcile::reconcile(
            &session.read(cx).ws.tree,
            reconcile::PageIds {
                zoom: &mut self.model.zoom,
                edit: self.edit.as_mut().map(|e| EditSpan { target: e.target, sel: &mut e.sel, marked: &mut e.marked }),
                block: &mut self.model.block,
                inline: &mut self.inline,
                drop: &mut self.drop,
                popover: if ref_session.is_some() { &mut dummy_popover } else { &mut self.popover },
            },
        );
        let mut dropped_preedit_node = None;
        if !out.edit_dropped {
            if let Some(e) = self.edit.as_mut() {
                if let (Some(sel), Some(p)) = (preserved_preedit, e.preedit.as_ref()) {
                    let clamp = |at: usize| p.text.floor_char_boundary(at.min(p.text.len()));
                    e.sel = clamp(sel.start)..clamp(sel.end);
                    e.marked = marked.map(|m| clamp(m.start)..clamp(m.end)).filter(|m| !m.is_empty());
                } else if let Some(p) = e.preedit.take() {
                    let s = session.read(cx);
                    let id = e.target.node();
                    let src_id = s.ws.tree.source(id);
                    let tree_text = s.ws.tree.get(src_id).map_or("", |n| match e.target {
                        Target::Text(_) => n.text.as_str(),
                        Target::Note(_) => n.note.as_str(),
                    });
                    e.ime_reset = if src_id != p.base_source {
                        Some(ImeReset::Retargeted)
                    } else {
                        use flowie_doc::utf16::to_utf16;
                        marked.map(|m| ImeReset::OldMark(to_utf16(&p.text, m.start)..to_utf16(&p.text, m.end)))
                    };
                    let at = tree_text.floor_char_boundary(p.base_sel.start.min(tree_text.len()));
                    e.sel = at..at;
                    e.reversed = false;
                    e.marked = None;
                    e.cached_map = None;
                    e.layout = None;
                    e.layout_map = None;
                    e.layout_raw_len = 0;
                    dropped_preedit_node = Some((src_id, matches!(e.target, Target::Text(_))));
                } else if e.marked.take().is_some() {
                    e.cached_map = None;
                    self.pending_text_input_sync = true;
                }
            }
        }
        if let Some((src_id, is_text)) = dropped_preedit_node {
            self.heights.invalidate_row(src_id);
            self.pending_text_input_sync = true;
            if is_text && self.inline.as_ref().is_some_and(|i| session.read(cx).ws.tree.source(i.node) == src_id) {
                self.close_inline();
            }
        }
        if let Some(ref_sess) = ref_session {
            let local_tree = &session.read(cx).ws.tree;
            let ref_tree = &ref_sess.read(cx).ws.tree;
            self.popover.close_if_gone_split(&|id| local_tree.contains(id), &|id| ref_tree.contains(id) || local_tree.contains(id));
        }
        if out.zoom_gone || self.filtered_selection.as_ref().is_some_and(|s| !session.read(cx).ws.tree.contains(s.target.node())) {
            self.filtered_selection = None;
        }
        if out.edit_dropped {
            self.pending_text_input_sync |= self.is_composing();
            self.set_edit_only(None, cx);
        }
        if self.inline.is_none() {
            self.inline_link_search = None;
        }
        if let Some(d) = self.drag_state.as_mut() {
            d.last_key = None;
        }
        self.reconcile_capsule_overlays(cx);
        {
            let tree = &session.read(cx).ws.tree;
            if out.zoom_gone || self.reading_match.is_some_and(|id| !tree.contains(id)) {
                self.clear_reading_match();
            }
            if out.zoom_gone || self.menu_target.is_some_and(|id| !tree.contains(id)) {
                self.menu_target = None;
            }
            self.expanded_backlinks.retain(|&id| tree.contains(id) && tree.has_children(tree.source(id)));
            self.expanded_backlink_texts.retain(|&id| tree.contains(id));
            self.inline_query_pages.retain(|&id, _| tree.contains(id));
            self.model.search_sticky_nodes.retain(|&id| tree.contains(id));
        }
        out.zoom_gone
    }

    /// Apply an undo/redo step this page ran itself right away, so menus and the window title
    /// synced before the session's event arrives already see it; the event is then skipped.
    fn apply_own_history(
        &mut self,
        caret: Option<Caret>,
        outcome: &flowie_doc::Outcome,
        applied_changes: Option<&[flowie_core::tree::Change]>,
        cx: &mut Context<Self>,
    ) {
        self.history_seen = self.session.read(cx).history_seq();
        self.on_history_applied(caret, outcome, applied_changes, cx);
    }

    fn on_external_tree_change(&mut self, outcome: &flowie_doc::Outcome, animate: bool, _follow: bool, cx: &mut Context<Self>) {
        let old_zoom = self.model.zoom;
        let zoom_gone = self.reconcile_with_tree(cx);
        let follow_focus = outcome
            .focus
            .filter(|focus| self.config.read(cx).config().agent_follow_edits && self.session.read(cx).ws.tree.contains(focus.node));
        if let Some(focus) = follow_focus {
            let target_zoom = {
                let s = self.session.read(cx);
                if focus.node == self.model.zoom || s.ws.tree.is_ancestor(self.model.zoom, focus.node) {
                    None
                } else {
                    Some(s.ws.tree.parent(focus.node))
                }
            };
            if let Some(z) = target_zoom {
                if z != self.model.zoom {
                    self.model.zoom = z;
                    self.model.search_expanded.clear();
                    self.model.search_sticky_nodes.clear();
                }
            }
            let (target, off) = {
                let s = self.session.read(cx);
                let content = s.ws.tree.content(focus.node);
                let text = if focus.in_note { &content.note } else { &content.text };
                let raw_off = text.floor_char_boundary(focus.offset.min(text.len()));
                let code = !focus.in_note && content.kind == flowie_core::BlockKind::Code;
                let off = flowie_ui::text::rich::EditMap::folded(text, code).snap_nearest(raw_off);
                let target = if focus.in_note { Target::Note(focus.node) } else { Target::Text(focus.node) };
                (target, off)
            };
            self.set_edit_only(Some(Edit::new(target, off)), cx);
            self.anims.start(focus.node, flowie_ui::ui::anim::Channel::Flash, flowie_ui::ui::anim::FLASH);
        }
        let hide_completed = self.session.read(cx).hide_completed;
        let focus_needs_refresh =
            follow_focus.is_some_and(|focus| focus.node != self.model.zoom && self.model.row_index(focus.node).is_none());
        let can_fast_content = !zoom_gone
            && self.model.zoom == old_zoom
            && !outcome.structure_changed
            && !(hide_completed && outcome.completed_changed)
            && self.model.query.is_empty()
            && !focus_needs_refresh;

        if zoom_gone || self.model.zoom != old_zoom {
            self.clear_reading_match();
            self.model.search_expanded.clear();
            self.model.search_sticky_nodes.clear();
            self.refresh_reset(cx);
        } else if can_fast_content {
            let (rev, content_rev, query_sources) = {
                let s = self.session.read(cx);
                let tree = &s.ws.tree;
                let q = if tree.has_inline_queries() { tree.inline_query_sources().collect::<Vec<_>>() } else { Vec::new() };
                (tree.revision(), tree.content_rev(), q)
            };
            for &id in &outcome.changed_ids {
                self.heights.invalidate_row(id);
            }
            for qid in query_sources {
                self.heights.invalidate_row(qid);
            }
            self.heights.sync_revision(rev, content_rev);
            cx.emit(PageEvent::StateInvalidated);
        } else if !self.model.query.is_empty() && !outcome.structure_changed && !focus_needs_refresh && self.model.zoom == old_zoom {
            // In search results a text change can make a row match or stop matching.
            for &id in &outcome.changed_ids {
                self.heights.invalidate_row(id);
            }
            self.refresh_search_rows(&outcome.changed_ids, animate, cx);
        } else if focus_needs_refresh || !self.splice_external(outcome, animate, cx) {
            self.refilter(animate, cx);
        }
        if follow_focus.is_some() {
            self.follow_edit();
        }
        self.seed_pending_rename(self.edit_target(), cx);
        cx.notify();
    }

    /// Splice in rows another page, the agent, an import or another device changed, from the
    /// changes the outcome lists, rather than read the whole page again. Returns whether it did.
    fn splice_external(&mut self, outcome: &flowie_doc::Outcome, animate: bool, cx: &mut Context<Self>) -> bool {
        let Some(changes) = outcome.changes.as_deref() else { return false };
        let spliced = if self.model.query.is_empty() {
            self.try_incremental_outline_refresh(changes, animate, cx)
        } else {
            self.search_task.is_none() && self.try_incremental_search_refresh(changes, &outcome.changed_ids, false, cx)
        };
        if spliced {
            for &id in &outcome.changed_ids {
                self.heights.invalidate_row(id);
            }
        }
        spliced
    }

    fn on_history_applied(
        &mut self,
        caret: Option<Caret>,
        outcome: &flowie_doc::Outcome,
        applied_changes: Option<&[flowie_core::tree::Change]>,
        cx: &mut Context<Self>,
    ) {
        let old_zoom = self.model.zoom;
        let zoom_gone = self.reconcile_with_tree(cx);
        if let Some(changes) = applied_changes {
            self.heights.invalidate_backlinks(&self.session.read(cx).ws.tree, changes);
        }
        self.model.block = None;
        self.close_inline();
        self.clear_pending_rename();

        // Undo can reopen a mirror. Check its exact occurrence *after* projecting
        // the fold, before ancestry would redirect the caret to an external source.
        // An oversized batch omits its change list; require the same exact row.
        let projected_fold = !zoom_gone
            && self.model.query.is_empty()
            && caret.is_some_and(|c| c.node.is_virtual())
            && outcome.structure_changed
            && outcome.changes.as_deref().is_none_or(|changes| {
                !changes.is_empty() && changes.iter().all(|c| matches!(c.edit, flowie_core::tree::Edit::Fold { .. }))
            });
        if projected_fold {
            self.refresh(true, cx);
        }
        if let Some(c) = caret {
            let zoom_target = {
                let s = self.session.read(cx);
                if s.ws.tree.contains(c.node) {
                    let zoom_src = if self.model.zoom == ROOT { ROOT } else { s.ws.tree.source(self.model.zoom) };
                    // Content edits below a mirror request a structural refresh with no moved rows.
                    // Trust the exact visible occurrence: is_ancestor resolves it to the source on another page.
                    let visible_mirror = c.node.is_virtual()
                        && (projected_fold || matches!(outcome.changes.as_deref(), Some([])))
                        && self.model.row_index(c.node).is_some();
                    let needs_zoom = !visible_mirror
                        && c.node != self.model.zoom
                        && s.ws.tree.source(c.node) != zoom_src
                        && !s.ws.tree.is_ancestor(zoom_src, c.node);
                    needs_zoom.then(|| s.ws.tree.parent(c.node))
                } else {
                    None
                }
            };
            if let Some(parent) = zoom_target {
                self.model.zoom = parent;
            }
        }

        let hide_completed = self.session.read(cx).hide_completed;
        let fast_path = !zoom_gone
            && self.model.zoom == old_zoom
            && self.model.query.is_empty()
            && !outcome.structure_changed
            && !(hide_completed && outcome.completed_changed);

        if self.model.zoom != old_zoom || zoom_gone {
            self.clear_reading_match();
            self.model.search_expanded.clear();
            self.model.search_sticky_nodes.clear();
            self.refresh_reset(cx);
        } else if fast_path {
            let (rev, content_rev, query_sources) = {
                let s = self.session.read(cx);
                let tree = &s.ws.tree;
                let q = if tree.has_inline_queries() { tree.inline_query_sources().collect::<Vec<_>>() } else { Vec::new() };
                (tree.revision(), tree.content_rev(), q)
            };
            for &id in &outcome.changed_ids {
                self.heights.invalidate_row(id);
            }
            for qid in query_sources {
                self.heights.invalidate_row(qid);
            }
            self.heights.sync_revision(rev, content_rev);
        } else if !self.model.query.is_empty() {
            let spliced = self.search_task.is_none()
                && applied_changes.is_some_and(|changes| self.try_incremental_search_refresh(changes, &outcome.changed_ids, true, cx));
            if !spliced {
                self.filter_rows_keeping(false, cx);
            }
        } else if !projected_fold {
            let spliced = match applied_changes {
                Some(changes) => self.try_incremental_outline_refresh(changes, true, cx),
                None => self.splice_external(outcome, true, cx),
            };
            if !spliced {
                self.refresh(true, cx);
            }
        }

        match caret {
            Some(c) => {
                let resolved = {
                    let s = self.session.read(cx);
                    let tree = &s.ws.tree;
                    if tree.contains(c.node) {
                        let zoom_src = if self.model.zoom == ROOT { ROOT } else { tree.source(self.model.zoom) };
                        let target_node = if self.model.zoom != ROOT && tree.source(c.node) == zoom_src {
                            Some(self.model.zoom)
                        } else if self.model.row_index(c.node).is_some() {
                            Some(c.node)
                        } else {
                            let real = tree.resolve(c.node);
                            self.model.rows.iter().find(|r| tree.resolve(r.id) == real).map(|r| r.id)
                        };
                        target_node.map(|target_node| {
                            let content = tree.content(target_node);
                            let body = if c.in_note { &content.note } else { &content.text };
                            let raw_off = body.floor_char_boundary(c.offset.min(body.len()));
                            let code = !c.in_note && content.kind == flowie_core::BlockKind::Code;
                            let off = flowie_ui::text::rich::EditMap::folded(body, code).snap_nearest(raw_off);
                            let target = if c.in_note { Target::Note(target_node) } else { Target::Text(target_node) };
                            Edit::new(target, off)
                        })
                    } else {
                        None
                    }
                };
                self.set_edit_only(resolved, cx);
            }
            None => {
                let still_visible = self
                    .editing_node()
                    .is_some_and(|id| (self.model.zoom != ROOT && id == self.model.zoom) || self.model.row_index(id).is_some());
                if !still_visible {
                    self.set_edit_only(None, cx);
                }
            }
        }

        self.seed_pending_rename(self.edit_target(), cx);
        self.follow_edit();
        cx.notify();
    }

    fn can_recolor(&self, cx: &App) -> bool {
        if self.edit.is_some() {
            return self.edit_allows_inline_formatting(cx);
        }
        self.target_summary(cx).has_non_code
    }

    pub fn template_target(&self) -> Option<NodeId> {
        self.model
            .block
            .map(|b| b.head)
            .or_else(|| self.editing_node())
            .or_else(|| (self.model.zoom != ROOT).then_some(self.model.zoom))
            .filter(|&id| id != ROOT)
    }

    pub fn toggle_template_target(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.template_target() {
            self.session.update(cx, |s, cx| {
                s.toggle_template(id, cx);
            });
            cx.notify();
        }
    }

    pub fn set_menu_target(&mut self, target: Option<NodeId>, cx: &mut Context<Self>) {
        if self.menu_target != target {
            self.menu_target = target;
            cx.notify();
        }
    }

    pub fn open_bullet_menu(&mut self, id: NodeId, anchor: Point<Pixels>, cx: &mut Context<Self>) {
        self.popover.close();
        let selected = self.block_ids();
        let in_selection = selected.contains(&id);
        self.set_menu_target((!in_selection).then_some(id), cx);
        let (root, ids) = if in_selection { (id, self.block_roots(cx).unwrap_or_else(|| vec![id])) } else { (id, vec![id]) };
        cx.emit(PageEvent::OpenContextMenu { anchor, root, ids });
    }

    pub fn export_items(&self, opml: bool, cx: &App) -> (String, Vec<io::Item>) {
        let s = self.session.read(cx);
        let title = s.node_label(self.model.zoom);
        let ids = self.targets(cx);
        let ids = if !ids.is_empty() {
            ids
        } else if self.model.zoom != ROOT && !opml {
            vec![self.model.zoom]
        } else {
            s.ws.tree.children(self.model.zoom).to_vec()
        };
        let items = match self.filter_shown(cx) {
            Some(shown) => s.ws.tree.to_items_where(&ids, &|id| shown.contains(&id)),
            None => s.ws.tree.to_items(&ids),
        };
        (title, items)
    }

    // Restore only visible, editable occurrences. Sync may have moved a node or
    // replaced its text since the last window closed.
    pub(crate) fn resume_caret(&mut self, saved: &str, cx: &mut Context<Self>) {
        let mut fields = saved.split(':');
        let Some(zoom) = fields.next().and_then(|s| s.parse::<NodeId>().ok()) else { return };
        let Some(id) = fields.next().and_then(|s| s.parse::<NodeId>().ok()) else { return };
        let Some(offset) = fields.next().and_then(|s| s.parse::<usize>().ok()) else { return };
        let Some(note) = fields.next().and_then(|s| s.parse::<bool>().ok()) else { return };
        if zoom != self.model.zoom || id == flowie_core::ROOT || id.is_virtual() || self.reading_mode || fields.next().is_some() {
            return;
        }
        let tree = &self.session.read(cx).ws.tree;
        if !tree.contains(id) || !self.model.rows.iter().any(|r| r.id == id) {
            return;
        }
        let content = tree.content(id);
        let (target, raw) = if note { (Target::Note(id), &content.note) } else { (Target::Text(id), &content.text) };
        if raw.is_char_boundary(offset) && !(note && raw.is_empty()) {
            self.begin_edit(target, offset, false, cx);
        }
    }

    pub fn save_scroll_meta(&mut self, cx: &mut Context<Self>) {
        let saved = self
            .caret()
            .filter(|_| self.model.query.is_empty())
            .map(|c| format!("{}:{}:{}:{}", self.model.zoom, c.node, c.offset, c.in_note))
            .unwrap_or_default();
        self.session.update(cx, |sess, _| sess.ws.set_meta("caret", &saved));
        self.remember_scroll();
        if let Some(s) = self.page_scrolls.get(&self.model.zoom) {
            self.session.update(cx, |sess, _| sess.ws.set_meta("scroll", &s.encode(self.model.zoom)));
        }
    }

    fn handle_mouse_down(&mut self, ev: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if ev.button == MouseButton::Left {
            if !self.try_dismiss_capsule_panel(window, cx) {
                cx.stop_propagation();
                return;
            }
            self.menu_target = None;
            self.popover.close();
            self.capsule_panel = None;
            self.capsule_menu = None;
            self.close_inline();
            window.focus(&self.focus, cx);
            cx.notify();
        }
    }

    fn handle_key_down(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // A nested field can own the keystroke while the outline keeps its
        // selection. Let the active text input handle it, especially Space.
        if self.reading_mode || !self.focus.is_focused(window) {
            return;
        }
        if self.edit.is_some() {
            if self.is_composing() {
                return;
            }
            if ev.keystroke.key == "f2" && !ev.keystroke.modifiers.modified() && self.edit_capsule_with_f2(window, cx) {
                cx.stop_propagation();
                return;
            }
            if let Some(ch) = ev.keystroke.key_char.as_deref() {
                if !ev.keystroke.modifiers.control && !ev.keystroke.modifiers.platform && !ev.keystroke.modifiers.alt && ch == " " {
                    if let Some(id) = self.editing_node() {
                        if let Some(sel) = self.edit.as_ref().map(|e| e.sel.clone()) {
                            let _ = id;
                            self.replace_edit_text(sel, " ", false, cx);
                            cx.stop_propagation();
                        }
                    }
                }
            }
            return;
        }
        if ev.keystroke.key == "space"
            && !ev.keystroke.modifiers.modified()
            && self.model.block.is_some()
            && self.preview_selected_image(cx)
        {
            cx.stop_propagation();
            let _ = window;
        }
    }
}

impl EventEmitter<PageEvent> for NodePage {}

impl Page for NodePage {
    fn route(&self) -> PageRoute {
        PageRoute::Node(self.model.zoom)
    }

    fn title(&self, session: &DocumentSession) -> String {
        if self.model.zoom == ROOT {
            "Flowie".to_string()
        } else {
            format!("{} — Flowie", session.node_label(self.model.zoom))
        }
    }

    fn key_contexts(&self, cx: &App) -> PageKeyContext {
        let _ = cx;
        let mut names = vec!["Outline"];
        if self.edit.is_some() {
            names.push("editing");
        }
        if self.model.block.is_some() {
            names.push("selecting");
        }
        if self.inline.is_some() {
            names.push("InlinePopup");
        }
        PageKeyContext::new(names).with_var("Page", "Node")
    }

    fn render_header(&mut self, can_back: bool, can_forward: bool, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        self.render_outline_top_bar_with_history(Some((can_back, can_forward)), window, cx)
    }

    fn capture_view_state(&self, cx: &App) -> PageViewState {
        PageViewState {
            scroll_y: self.scroll_px(cx),
            anchor: Some(self.scroll_anchor()),
            edit: self.edit.as_ref().map(Edit::bookmark),
            zoom_origin: self.zoom_origin.clone(),
            ..Default::default()
        }
    }

    fn restore_view_state(&mut self, state: &PageViewState, window: &mut Window, cx: &mut Context<Self>) {
        self.zoom_origin = state.zoom_origin.clone();
        if let Some(anchor) = state.anchor.as_ref() {
            self.restore_top(self.resolve_anchor(anchor));
        } else {
            self.heights.scroll_to_px(&self.list, state.scroll_y);
        }
        let edit = state.edit.as_ref().and_then(|saved| self.edit_from_bookmark(saved, cx));
        self.set_edit_only(edit, cx);
        self.focus_in(window, cx);
    }

    fn focus_in(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
    }

    fn on_deactivate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pending_find = None;
        self.stop_reading_reveal();
        self.cancel_composition(Some(window), cx);
        self.filtered_selection = None;
        self.menu_target = None;
        self.popover.close();
        self.capsule_panel = None;
        self.capsule_card = None;
        self.capsule_menu = None;
        self.close_inline();
        self.drop = None;
        self.drag_state = None;
        self.remember_scroll();
        self.session.update(cx, |s, _| s.ws.history.seal_all());
        self.clear_pending_rename();
    }

    fn command_state(&self, id: &CommandId, args: &CommandArgs, cx: &App) -> CommandState {
        if blocks::page_depth_step(id.as_str()).is_some() {
            return CommandState { enabled: self.can_step_page_depth(cx), ..CommandState::default() };
        }
        if id.as_str() == "outline.reading_mode" {
            return CommandState { enabled: true, checked: self.reading_mode, label_override: None };
        }
        if self.reading_mode && is_mutating_outline_command(id.as_str()) {
            return CommandState { enabled: false, checked: false, label_override: None };
        }
        let s = self.session.read(cx);
        match id.as_str() {
            "format.wrap" | "format.bar" => {
                CommandState { enabled: self.edit_allows_inline_formatting(cx), checked: false, label_override: None }
            }
            "format.color_cycle" => CommandState { enabled: self.can_recolor(cx), checked: false, label_override: None },
            "format.color" => {
                let target_color = args.get("color").and_then(|v| v.as_str());
                let want = target_color.and_then(|name| {
                    if name == "none" {
                        None
                    } else {
                        flowie_core::markup::COLORS.iter().position(|c| *c == name).map(|i| i as u8)
                    }
                });
                let enabled = self.can_recolor(cx);
                let checked = enabled && self.target_summary(cx).color == Some(want);
                CommandState { enabled, checked, label_override: None }
            }
            "format.block_kind" => {
                let kind = args.get("kind").and_then(|v| v.as_str()).and_then(parse_block_kind);
                let summary = self.target_summary(cx);
                let checked = kind.is_some() && summary.kind == kind;
                let enabled = summary.has_targets || self.editing_node().is_some();
                CommandState { enabled, checked, label_override: None }
            }
            "edit.copy" | "edit.cut" => CommandState {
                enabled: self.model.block.is_some() || self.edit.as_ref().is_some_and(|e| !e.sel.is_empty()),
                ..CommandState::default()
            },
            "edit.copy_plain" => CommandState {
                enabled: self.model.block.is_some() || (self.edit.is_some() && !self.edit_text(cx).is_empty()),
                ..CommandState::default()
            },
            "search.save" => CommandState {
                enabled: !self.ephemeral && !self.model.query.trim().is_empty(),
                checked: !self.ephemeral
                    && !self.model.query.trim().is_empty()
                    && s.saved_searches.iter().any(|q| q == self.model.query.trim()),
                label_override: None,
            },
            "nav.mirror_source" => CommandState { enabled: self.active_mirror_source(cx).is_some(), ..CommandState::default() },
            "outline.toggle_template" => {
                let target = self.template_target();
                let checked = target.is_some_and(|id| s.is_template(id));
                CommandState { enabled: !self.ephemeral && target.is_some(), checked, label_override: None }
            }
            _ => CommandState::default(),
        }
    }

    fn handle_command(&mut self, id: &CommandId, args: &CommandArgs, window: &mut Window, cx: &mut Context<Self>) -> Result<bool, String> {
        let depth_step = blocks::page_depth_step(id.as_str());
        // A removed zoom target must not redirect a page-local fold to Home.
        // Ignore steps before the generic command path can cancel a preedit.
        if depth_step.is_some() && (!self.can_step_page_depth(cx) || self.search_field.read(cx).is_focused(window)) {
            return Ok(true);
        }
        // A command can run before the session's event for the last outside change arrives
        // (a key in the same frame, the next step of a macro).
        // Undo (and other editing commands) belong to the composition that received
        // the key, even if reconciliation below invalidates it before dispatch.
        let composing = self.is_composing();
        if self.reconcile_with_tree(cx) {
            self.refresh_reset(cx);
        }
        self.sync_pending_text_input(window);
        if let Some(step) = depth_step {
            self.step_page_depth(step, cx);
            return Ok(true);
        }
        if id.as_str() == "outline.reading_mode" {
            let next = !self.reading_mode;
            self.set_reading_mode(next, cx);
            return Ok(true);
        }
        if self.reading_mode && is_mutating_outline_command(id.as_str()) {
            return Ok(true);
        }
        if composing {
            match id.as_str() {
                "search.escape" | "edit.undo" => {
                    self.cancel_composition(Some(window), cx);
                    return Ok(true);
                }
                "nav.mirror_source" => return Ok(false),
                "edit.copy" | "edit.copy_plain" => {}
                s if s.starts_with("edit.")
                    || s.starts_with("format.")
                    || matches!(
                        s,
                        "outline.complete"
                            | "outline.move_up"
                            | "outline.move_down"
                            | "outline.delete"
                            | "outline.duplicate"
                            | "outline.toggle_template"
                    ) =>
                {
                    return Ok(true);
                }
                _ => self.cancel_composition(Some(window), cx),
            }
        }
        match id.as_str() {
            "edit.newline" if self.format_bar_key("enter", window, cx) => {}
            "edit.backspace" if self.format_bar_key("backspace", window, cx) => {}
            "format.bar" => self.toggle_format_bar(window, cx),
            "edit.newline" => self.newline(window, cx),
            "edit.line_break" => self.line_break(cx),
            "edit.note" => self.toggle_note(window, cx),
            "edit.indent" => self.indent(window, cx),
            "edit.outdent" => self.outdent(cx),
            "edit.backspace" => self.backspace(cx),
            "edit.delete" => self.delete(cx),
            "edit.delete_word" => self.delete_word_left(cx),
            "edit.kill_line" => self.kill_line(cx),
            "edit.yank" => self.yank(cx),
            "edit.left" => self.left(window, cx),
            "edit.right" => self.right(window, cx),
            "edit.up" => self.up(window, cx),
            "edit.down" => self.down(window, cx),
            "edit.word_left" => self.word_left(cx),
            "edit.word_right" => self.word_right(cx),
            "edit.select_left" => self.select_left(cx),
            "edit.select_right" => self.select_right(cx),
            "edit.select_word_left" => self.select_word_left(cx),
            "edit.select_word_right" => self.select_word_right(cx),
            "edit.select_up" => self.select_up(cx),
            "edit.select_down" => self.select_down(cx),
            "edit.select_page_up" => self.page_move(-1, true, cx),
            "edit.select_page_down" => self.page_move(1, true, cx),
            "edit.home" => self.move_to_line_edge(false, false, cx),
            "edit.end" => self.move_to_line_edge(true, false, cx),
            "edit.select_home" => self.move_to_line_edge(false, true, cx),
            "edit.select_end" => self.move_to_line_edge(true, true, cx),
            "edit.select_all" => self.select_all(cx),
            "edit.copy" => self.copy(cx),
            "edit.copy_plain" => self.copy_plain(cx),
            "edit.cut" => self.cut(cx),
            "edit.paste" => self.paste(window, cx),
            "edit.undo" => {
                if let Some((caret, outcome)) = self.session.update(cx, |s, cx| s.undo(cx)) {
                    let applied = {
                        let s = self.session.read(cx);
                        let ch = s.ws.history.redo_changes();
                        (ch.len() <= display::MAX_SPLICED_CHANGES).then(|| ch.to_vec())
                    };
                    self.apply_own_history(caret, &outcome, applied.as_deref(), cx);
                }
            }
            "edit.redo" => {
                if let Some((caret, outcome)) = self.session.update(cx, |s, cx| s.redo(cx)) {
                    let applied = {
                        let s = self.session.read(cx);
                        let ch = s.ws.history.undo_changes();
                        (ch.len() <= display::MAX_SPLICED_CHANGES).then(|| ch.to_vec())
                    };
                    self.apply_own_history(caret, &outcome, applied.as_deref(), cx);
                }
            }
            "format.wrap" => {
                let open = args.get("open").and_then(|v| v.as_str()).unwrap_or("");
                let close = args.get("close").and_then(|v| v.as_str()).unwrap_or("");
                if matches!((open, close), ("$", "$") | ("$$", "$$")) {
                    self.math_at_selection(open == "$$", window, cx);
                } else {
                    self.wrap(open, close, cx);
                }
            }
            "format.color_cycle" => self.cycle_color(cx),
            "format.color" => {
                let color = args.get("color").and_then(|v| v.as_str()).and_then(|name| {
                    if name == "none" {
                        None
                    } else {
                        flowie_core::markup::COLORS.iter().position(|c| *c == name).map(|i| i as u8)
                    }
                });
                self.set_color(color, cx);
            }
            "format.block_kind" => {
                if let Some(kind) = args.get("kind").and_then(|v| v.as_str()).and_then(parse_block_kind) {
                    self.set_kind_of_targets(kind, cx);
                }
            }
            "outline.complete" => self.toggle_complete(window, cx),
            "outline.collapse" => self.set_fold(true, cx),
            "outline.expand" => self.set_fold(false, cx),
            "outline.expand_all" => self.show_levels(usize::MAX, cx),
            "outline.expand_level" => {
                if let Some(level) = args.get("level").and_then(|v| v.as_u64()) {
                    self.show_levels(level as usize, cx);
                }
            }
            "outline.move_up" => self.move_up(cx),
            "outline.move_down" => self.move_down(cx),
            "outline.delete" => self.delete_node(cx),
            "outline.duplicate" => self.duplicate_nodes(cx),
            "outline.toggle_template" => self.toggle_template_target(cx),
            "nav.zoom_in" => self.zoom_in(window, cx),
            "nav.zoom_out" => self.zoom_out(window, cx),
            "nav.mirror_source" => {
                let Some(source) = self.active_mirror_source(cx) else { return Ok(false) };
                self.locate_node(source, window, cx);
            }
            "nav.scroll_top" => self.scroll_to_top(cx),
            "nav.scroll_bottom" => self.scroll_to_bottom(cx),
            "nav.page_up" => self.page_move(-1, false, cx),
            "nav.page_down" => self.page_move(1, false, cx),
            "search.find" => self.find(window, cx),
            "search.next_match" => self.jump_match(1, window, cx),
            "search.prev_match" => self.jump_match(-1, window, cx),
            "search.escape" => self.escape(window, cx),
            _ => return Ok(false),
        }
        Ok(true)
    }
}

impl Render for NodePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        {
            self.render_count += 1;
        }
        if self.focus_subs_window != Some(window.window_handle()) {
            self.focus_subs_window = Some(window.window_handle());
            self._focus_subscriptions = vec![
                cx.on_focus_out(&self.focus, window, |this, _ev, window, cx| {
                    this.pending_find = None;
                    this.cancel_composition(Some(window), cx);
                }),
                cx.observe_window_activation(window, |this, window, cx| {
                    if !window.is_window_active() {
                        this.pending_find = None;
                        this.cancel_composition(Some(window), cx);
                    }
                }),
            ];
        }
        // A descendant (e.g. a popover field) can take keyboard focus while
        // the page is still in the GPUI focus path. In that case on_focus_out
        // never fires. Drop the page's preedit before measuring its next frame.
        if self.is_composing() && !self.focus.is_focused(window) {
            self.cancel_composition(Some(window), cx);
        }
        self.sync_pending_text_input(window);
        let stale_drag = !cx.has_active_drag() && self.drag_state.as_ref().is_none_or(|s| s.saw_active_drag);
        if (stale_drag || !self.model.query.is_empty() || self.search_task.is_some() || self.reading_mode)
            && (self.drop.is_some() || self.drag_state.is_some())
        {
            self.drop = None;
            self.drag_state = None;
        }
        self.sync_scroll_top_row();
        self.tick(cx);
        let theme = cx.theme();
        let visible_edit = self.update_heights(window, cx);
        let mut drag_scrolled = false;
        if self.wheel.running() {
            let mut wheel = std::mem::take(&mut self.wheel);
            let mut moved = false;
            let before = self.list.logical_scroll_top();
            if prefers_reduced_motion(cx) {
                let rem = wheel.take_remaining();
                wheel.stop();
                self.scroll_by_pixels(rem, window, cx);
                moved = self.list.logical_scroll_top() != before;
            } else {
                wheel.step_with(|step| {
                    let can_continue = self.scroll_by_pixels(step, window, cx);
                    if self.list.logical_scroll_top() != before {
                        moved = true;
                    }
                    can_continue
                });
            }
            self.wheel = wheel;
            if moved {
                drag_scrolled = true;
                self.on_user_scroll();
            }
        }
        if cx.has_active_drag() && self.step_drag_auto_scroll(window, cx) {
            drag_scrolled = true;
            self.on_user_scroll();
        }
        if drag_scrolled {
            if let Some((last_pos, dragged)) = self.drag_state.as_mut().map(|s| {
                s.last_key = None;
                (s.last_pos, s.dragged.clone())
            }) {
                self.sync_drop_at_point(last_pos, &dragged, cx);
            }
        }
        self.watch_title_scroll(cx);
        self.sync_scroll_top_row();
        self.warm_block_selection(cx);
        let max_width = self.config.read(cx).config().content_width.max_px_for_theme(&theme);
        let locked_motion_w = self.sidebar_motion_width;
        let layout_pane_w = locked_motion_w.unwrap_or_else(|| self.pane_width(window, cx));
        let gutter = self.column_layout_for(layout_pane_w, cx).gutter;

        let entity = cx.entity();
        let wheel_target = entity.clone();
        let placement_target = entity.clone();
        let placement = canvas(
            move |bounds, window, cx| {
                placement_target.update(cx, |page, cx| {
                    page.sync_heights_for_bounds(f32::from(bounds.size.width), window, cx);
                    page.place_returned_child(bounds.size, window, cx);
                    page.premeasure_above_viewport(f32::from(bounds.size.width), window, cx);
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .size_full();
        // An offscreen editor is virtualized away. Keep the page's text input handler active
        // so the very first keystroke (including IME input) reaches the saved selection.
        let input = self.edit.as_ref().map(|_| {
            let page = entity.clone();
            let focus = self.focus.clone();
            canvas(
                |_, _, _| {},
                move |bounds, _, window, cx| {
                    if let Some(old) = visible_edit {
                        page.update(cx, |this, cx| this.settle_visible_edit(old, window, cx));
                    }
                    let editor_bounds = page.read(cx).edit.as_ref().and_then(|e| e.bounds).unwrap_or(bounds);
                    window.handle_input(&focus, gpui::ElementInputHandler::new(editor_bounds, page.clone()), cx);
                },
            )
            .absolute()
            .size_full()
        });

        let thread = self.reading_thread(window);
        let zoom_frame = self.zoom_tween.map_or(MotionFrame::SETTLED, |t| PRESET.enter_frame(t.t(), prefers_reduced_motion(cx)));
        let zoom_axis = if self.zoom_direction < 0 { MotionAxis::XBack } else { MotionAxis::XForward };
        let list_body = apply_enter_motion(
            div()
                .id("outline-scroll")
                .size_full()
                .on_scroll(cx.listener(|this, ev: &ScrollEvent, _, cx| {
                    let captured_before = this.scroll_capture_top.take();
                    if ev.delta.pixel_delta(px(20.)).y == Pixels::ZERO {
                        return;
                    }
                    if captured_before.is_some_and(|before| this.list.logical_scroll_top() == before) {
                        return;
                    }
                    let changed = this.popover.close() | this.dismiss_selection_toolbar_on_scroll();
                    if changed {
                        cx.notify();
                    }
                }))
                .child(
                    list(self.list.clone(), move |ix, window, cx| {
                        entity.update(cx, |this, cx| {
                            let item = this.render_ink_row(ix, thread, window, cx);
                            match locked_motion_w {
                                Some(pane_w) if max_width.is_none_or(|max| pane_w - gutter * 2.0 < max) => div()
                                    .w_full()
                                    .overflow_hidden()
                                    .child(div().flex_none().w(px(pane_w)).child(in_content_column(max_width, gutter, item)))
                                    .into_any_element(),
                                _ => in_content_column(max_width, gutter, item),
                            }
                        })
                    })
                    .size_full(),
                ),
            zoom_frame,
            zoom_axis,
        );

        let wheel_catcher = canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, hitbox, window, _| {
                window.on_mouse_event(move |e: &ScrollEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture || !hitbox.should_handle_scroll(window) {
                        return;
                    }
                    let dy = e.delta.pixel_delta(px(20.)).y;
                    if e.delta.precise() && e.touch_phase == gpui::TouchPhase::Started {
                        let stopped = wheel_target.update(cx, |this, cx| {
                            if this.wheel.running() {
                                this.wheel.stop();
                                cx.notify();
                                true
                            } else {
                                false
                            }
                        });
                        if dy == Pixels::ZERO {
                            if stopped {
                                cx.stop_propagation();
                            }
                            return;
                        }
                    }
                    let taken = dy != Pixels::ZERO
                        && wheel_target.update(cx, |this, cx| {
                            if let Some(action) = this.wheel_text_size_action(e, window, cx) {
                                this.wheel.stop();
                                this.scroll_capture_top = None;
                                cx.emit(PageEvent::Dispatch(action.target()));
                                // At either size limit this gesture still must not scroll the list.
                                return true;
                            }
                            let delta = -dy;
                            let smooth_wheel =
                                !e.delta.precise() && this.config.read(cx).config().smooth_scroll && !prefers_reduced_motion(cx);
                            if smooth_wheel {
                                if !this.can_scroll_delta(delta, window, cx) {
                                    let was_running = this.wheel.running();
                                    this.wheel.stop();
                                    if was_running {
                                        cx.notify();
                                    }
                                    let handled = this.heights.current_map(this.model.zoom).is_some();
                                    if !handled {
                                        this.scroll_capture_top = Some(this.list.logical_scroll_top());
                                    }
                                    return handled;
                                }
                                this.on_user_scroll();
                                this.mark_scroll_active(cx);
                                this.wheel.push(delta);
                            } else {
                                let was_running = this.wheel.running();
                                this.wheel.stop();
                                let before = this.list.logical_scroll_top();
                                let _ = this.scroll_by_pixels(delta, window, cx);
                                let moved = this.list.logical_scroll_top() != before;
                                if !moved {
                                    if was_running {
                                        cx.notify();
                                    }
                                    let handled = this.heights.current_map(this.model.zoom).is_some();
                                    if !handled {
                                        this.scroll_capture_top = Some(before);
                                    }
                                    return handled;
                                }
                                this.on_user_scroll();
                                this.mark_scroll_active(cx);
                            }
                            this.scroll_capture_top = None;
                            this.popover.close();
                            this.dismiss_selection_toolbar_on_scroll();
                            if cx.has_active_drag() {
                                if let Some((last_pos, dragged)) = this.drag_state.as_mut().map(|s| {
                                    s.last_key = None;
                                    (s.last_pos, s.dragged.clone())
                                }) {
                                    this.sync_drop_at_point(last_pos, &dragged, cx);
                                }
                            }
                            cx.notify();
                            true
                        });
                    if taken {
                        cx.stop_propagation();
                    }
                });
            },
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();

        let inline_el = self.render_inline(window, cx);
        let popover_el = self.render_popover(window, cx);
        let capsule_card_el = self.render_capsule_card(window, cx);
        let math_preview_el = self.render_math_preview(window, cx);
        let capsule_menu_el = self.render_capsule_menu(window, cx);
        let selection_toolbar_el = self.render_selection_toolbar(window, cx);

        let root = div()
            .id("node-page")
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .when(!self.compact_capture, |d| d.bg(theme.colors.bg))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::handle_mouse_down))
            .capture_any_mouse_down(cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                // The scrollbar is a child too; dragging it bypasses the wheel handler.
                this.pending_find = None;
                this.stop_reading_reveal();
                if ev.button == MouseButton::Right && cx.has_active_drag() {
                    cx.stop_active_drag(window);
                    this.clear_active_drag_state(cx);
                    cx.stop_propagation();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &gpui::MouseUpEvent, window, cx| {
                    this.finish_edit_pointer_selection(window, cx);
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _: &gpui::MouseUpEvent, window, cx| {
                    this.finish_edit_pointer_selection(window, cx);
                    this.clear_active_drag_state(cx);
                }),
            )
            .on_key_down(cx.listener(Self::handle_key_down))
            .on_drop(cx.listener(|this, paths: &gpui::ExternalPaths, _, cx| {
                if this.reading_mode {
                    return;
                }
                let images: Vec<std::path::PathBuf> =
                    paths.paths().iter().filter(|p| flowie_ui::image::is_image_path(p)).cloned().collect();
                if !images.is_empty() {
                    this.insert_image_files(&images, None, cx);
                }
            }))
            .on_drag_move(cx.listener(|this, ev: &gpui::DragMoveEvent<structure::DragNode>, _, cx| {
                let drag = ev.drag(cx).clone();
                this.update_drop_for_drag(&drag, ev.event.position, cx);
            }))
            .on_drop(cx.listener(|this, dragged: &structure::DragNode, _, cx| {
                this.perform_drop_drag(dragged, cx);
            }))
            .child(placement)
            .child(wheel_catcher)
            .child(list_body)
            .children(input)
            .child(flowie_ui::ui::scrollbar::scrollbar(
                "outline-bar",
                self.heights.scroll_model(&self.list, self.title_settle_suppressed.clone()),
                theme,
            ))
            .child(self.render_top_fade(cx))
            .children(inline_el)
            .children(popover_el)
            .children(capsule_card_el)
            .children(selection_toolbar_el)
            .children(math_preview_el)
            .children(capsule_menu_el);

        let is_anim = self.is_animating() || self.is_drag_auto_scrolling(cx);
        if is_anim {
            window.request_animation_frame();
            flowie_ui::ui::probe::animating();
        }
        self.follow_edit_frame();
        self.follow_row_frame();
        root
    }
}
