//! Links, tags, mentions, dates and images in the text: finding the one at a point, the one-line
//! card and the calendar that show and edit what the text hides, and the right-click menu.

use chrono::{Datelike, Days, Months, NaiveDate};
use flowie_core::{markup, search::today, BlockKind, NodeId};
use flowie_doc::find::QuickFind;
use gpui::{
    prelude::*, px, AnyElement, App, ClipboardItem, Context, Entity, Pixels, Point, ScrollHandle, SharedString, Subscription, TextRun,
    Window,
};

use crate::page::PageEvent;
use crate::services::session::DocumentSession;
use flowie_ui::command_schema::DispatchTarget;
use flowie_ui::components::menu::reading::{MenuCursor, ReadingItem, ReadingMenu, ReadingMenuDock, ReadingMenuIntent};
use flowie_ui::components::outline::capsule::{
    capsule_calendar, capsule_calendar_size, capsule_row, capsule_row_height, capsule_row_width, shift_month, CapsuleButton,
    CapsuleCalendarProps, CapsuleIntent, CapsuleLead, CapsulePlace, CapsuleRowProps, CapsuleTrail,
};
use flowie_ui::components::outline::inline::InlineCompletionItem;
use flowie_ui::components::outline::math_preview::{LineAnchor, LINE_GAP};
use flowie_ui::components::{TextField, TextFieldEvent, VisualIcon};
use flowie_ui::i18n::t;
use flowie_ui::platform::{self, PickedFile};
use flowie_ui::ui::anim::EnterAnim;
use flowie_ui::ui::theme::ActiveTheme;

pub use flowie_editor::capsule::{capsule_at_raw, CapsuleAction, CapsuleError, CapsuleField, CapsuleKind, CapsuleSpan, CapsuleWrite};

use super::editor_view::is_standalone_iso_date;
use super::{Edit, NodePage, Target};

/// Pages offered for a link.
const MATCHES: usize = 6;

/// The bullet a card or a menu was opened on. The same place in the text can belong to something
/// else after sync, undo or a mirror retarget.
struct Origin {
    source: NodeId,
    /// An image's tree and file: its caption need not identify it.
    image: Option<(u64, String)>,
}

/// Where a card sits. It keeps its side, and its place while its row is out of reach.
#[derive(Default)]
struct Seat {
    anchor: Option<LineAnchor>,
    above: Option<bool>,
}

impl Seat {
    fn place(&mut self, now: Option<LineAnchor>, height: Pixels, scale: f32) -> Option<CapsulePlace> {
        self.anchor = now.or(self.anchor);
        let anchor = self.anchor?;
        let above = *self.above.get_or_insert_with(|| anchor.prefers_above(height, px(LINE_GAP * scale)));
        Some(CapsulePlace { anchor, above })
    }
}

/// The month beside a date.
pub struct CardCalendar {
    pub year: i32,
    pub month: u32,
    /// The marked day, `YYYY-MM-DD`.
    pub day: String,
}

/// What a click on a link or a date shows. The caret stays in the text, and the card goes as soon
/// as the text changes or the caret leaves.
pub struct CapsuleCard {
    pub capsule: CapsuleSpan,
    pub calendar: Option<CardCalendar>,
    seat: Seat,
    entrance: EnterAnim,
    /// Opened from the keyboard, the calendar takes the arrow keys.
    _keys: Option<Subscription>,
}

/// The one-line card while its text is being edited. It has the keyboard.
pub struct CapsulePanel {
    pub capsule: CapsuleSpan,
    pub field: CapsuleField,
    pub input: Entity<TextField>,
    /// Why the last Enter was refused.
    pub error: Option<CapsuleError>,
    /// The text changed under a draft, which can only be copied now.
    pub stale: bool,
    /// How many times a tag or a mention is used, since renaming it renames all.
    pub uses: usize,
    /// Pages a link can go to, and the one Enter takes.
    pub matches: Vec<(NodeId, String)>,
    pub selected: Option<usize>,
    origin: Origin,
    /// The selection to go back to.
    before: Option<(std::ops::Range<usize>, bool)>,
    seat: Seat,
    entrance: EnterAnim,
    _changes: Subscription,
}

/// The right-click menu.
pub struct CapsuleMenu {
    pub at: Point<Pixels>,
    pub capsule: CapsuleSpan,
    origin: Origin,
    pub cursor: MenuCursor,
    pub scroll: ScrollHandle,
    pub(crate) entrance: EnterAnim,
}

fn target_raw_state(s: &DocumentSession, zoom: NodeId, target: Target) -> Option<(NodeId, String, bool, bool)> {
    let id = target.node();
    if !s.ws.tree.contains(id) {
        return None;
    }
    let src = s.ws.tree.source(id);
    let node = s.ws.tree.node(src);
    let kind = node.kind;
    let note = matches!(target, Target::Note(_));
    let raw = if note { node.note.clone() } else { node.text.clone() };
    let code_block = !note && kind == BlockKind::Code;
    let journal_title = !note && id == zoom && is_standalone_iso_date(&raw);
    Some((src, raw, code_block, journal_title))
}

fn field_placeholder(field: CapsuleField) -> SharedString {
    match field {
        CapsuleField::Label => t!("capsule.field.label"),
        CapsuleField::Target => t!("capsule.search_page"),
        CapsuleField::Url => t!("capsule.field.url"),
        CapsuleField::Tag => t!("capsule.field.tag"),
        CapsuleField::Mention => t!("capsule.field.mention"),
    }
    .into()
}

pub(super) fn error_text(error: CapsuleError) -> SharedString {
    match error {
        CapsuleError::InvalidUrl => t!("capsule.error.url"),
        CapsuleError::InvalidTag => t!("capsule.error.tag"),
        CapsuleError::InvalidMention => t!("capsule.error.mention"),
        CapsuleError::TargetNotFound => t!("capsule.error.target_not_found"),
    }
    .into()
}

fn action_label(kind: &CapsuleKind, action: CapsuleAction) -> (&'static str, SharedString) {
    let (icon, label) = match action {
        CapsuleAction::Open => match kind {
            CapsuleKind::Date(_) => ("calendar", t!("capsule.action.open_journal")),
            CapsuleKind::ExternalLink { .. } => ("external-link", t!("capsule.action.open_url")),
            _ => ("file-text", t!("capsule.action.open_page")),
        },
        CapsuleAction::FindRelated if matches!(kind, CapsuleKind::Date(_)) => ("search", t!("capsule.action.find_day")),
        CapsuleAction::FindRelated => ("search", t!("capsule.action.find_related")),
        CapsuleAction::Edit(CapsuleField::Url) => ("link", t!("capsule.action.edit_url")),
        CapsuleAction::Edit(CapsuleField::Target) => ("file-symlink", t!("capsule.action.edit_target")),
        CapsuleAction::Edit(CapsuleField::Label) if matches!(kind, CapsuleKind::ExternalLink { bare: true, .. }) => {
            ("text-cursor-input", t!("capsule.action.add_label"))
        }
        CapsuleAction::Edit(CapsuleField::Label) => ("text-cursor-input", t!("capsule.action.edit_label")),
        CapsuleAction::Edit(CapsuleField::Tag | CapsuleField::Mention) => ("text-cursor-input", t!("capsule.action.rename")),
        CapsuleAction::PickDate => ("calendar-days", t!("capsule.action.pick_date")),
        CapsuleAction::CopyUrl => ("copy", t!("capsule.action.copy_url")),
        CapsuleAction::CopyRaw if matches!(kind, CapsuleKind::Code(_)) => ("code", t!("capsule.action.copy_code")),
        CapsuleAction::CopyRaw if matches!(kind, CapsuleKind::Math { .. }) => ("sigma", t!("capsule.action.copy_formula")),
        CapsuleAction::CopyRaw => ("copy", t!("capsule.action.copy_link")),
        CapsuleAction::CopyPlain if matches!(kind, CapsuleKind::Math { .. }) => ("copy", t!("capsule.action.copy_latex")),
        CapsuleAction::CopyPlain => ("copy", t!("capsule.action.copy_text")),
        CapsuleAction::Unlink => ("unlink", t!("capsule.action.unlink")),
        CapsuleAction::RemoveHighlight => ("eraser", t!("capsule.action.remove_highlight")),
        CapsuleAction::Unwrap => ("eraser", t!("capsule.action.unwrap")),
        CapsuleAction::EditCaption => ("text-cursor-input", t!("capsule.action.edit_caption")),
        CapsuleAction::ReplaceImage => ("image", t!("capsule.action.replace_image")),
        CapsuleAction::CopyImage => ("copy", t!("capsule.action.copy_image")),
        CapsuleAction::SaveImage => ("download", t!("capsule.action.save_image")),
        CapsuleAction::More => ("ellipsis", t!("capsule.action.more")),
    };
    (icon, label.into())
}

fn parse_day(date: &str) -> Option<NaiveDate> {
    NaiveDate::parse_from_str(date.trim(), "%Y-%m-%d").ok().filter(|_| flowie_core::journal::is_date(date.trim()))
}

impl NodePage {
    pub fn capsule_for_raw(&self, target: Target, raw_ix: usize, cx: &App) -> Option<CapsuleSpan> {
        let s = self.session.read(cx);
        let (_, raw, code_block, journal_title) = target_raw_state(s, self.model.zoom, target)?;
        capsule_at_raw(&raw, target, raw_ix, code_block, journal_title)
    }

    pub fn capsule_at_edit_point(&self, p: Point<Pixels>, cx: &App) -> Option<CapsuleSpan> {
        let e = self.edit.as_ref()?;
        let layout = e.layout.as_ref()?;
        if let Some(math_range) = layout.math_at_point(p) {
            return self.capsule_for_raw(e.target, math_range.start, cx);
        }
        let disp = layout.display_index_at_point(p)?;
        let raw_ix = self.edit_map(cx).raw_inside_at_display(disp)?;
        self.capsule_for_raw(e.target, raw_ix, cx)
    }

    pub fn selected_capsule(&self, cx: &App) -> Option<CapsuleSpan> {
        let e = self.edit.as_ref()?;
        if e.sel.is_empty() {
            return None;
        }
        let s = self.session.read(cx);
        let (_, raw, code_block, journal_title) = target_raw_state(s, self.model.zoom, e.target)?;
        let cap = capsule_at_raw(&raw, e.target, e.sel.start, code_block, journal_title)?;
        (cap.raw_range == e.sel).then_some(cap)
    }

    /// The capsule the selection is exactly, or else the one the caret touches (inside it, or
    /// at either edge, the one after the caret first).
    pub fn capsule_at_caret(&self, cx: &App) -> Option<CapsuleSpan> {
        self.touched_capsule(cx, |_| true)
    }

    fn touched_capsule(&self, cx: &App, wanted: impl Fn(&CapsuleSpan) -> bool) -> Option<CapsuleSpan> {
        if let Some(cap) = self.selected_capsule(cx) {
            return Some(cap).filter(|c| wanted(c));
        }
        let e = self.edit.as_ref().filter(|e| e.sel.is_empty())?;
        let caret = e.sel.start;
        let at = |ix| self.capsule_for_raw(e.target, ix, cx).filter(|c| wanted(c));
        at(caret).or_else(|| caret.checked_sub(1).and_then(at))
    }

    /// An image bullet as a capsule over its caption.
    pub fn image_capsule(&self, id: NodeId, cx: &App) -> Option<CapsuleSpan> {
        let s = self.session.read(cx);
        let n = s.ws.tree.content(id);
        (n.kind == BlockKind::Image && !n.image.is_empty()).then(|| CapsuleSpan {
            target: Target::Text(id),
            raw_range: 0..n.text.len(),
            kind: CapsuleKind::Image { caption: n.text.clone() },
        })
    }

    fn capsule_origin(&self, cap: &CapsuleSpan, cx: &App) -> Option<Origin> {
        let tree = &self.session.read(cx).ws.tree;
        let source = tree.source(cap.target.node());
        let node = tree.get(source)?;
        let image = matches!(cap.kind, CapsuleKind::Image { .. }).then(|| (tree.instance_id(), node.image.clone()));
        Some(Origin { source, image })
    }

    /// Whether `cap` is still where it was, in the bullet it was in.
    fn capsule_holds(&self, cap: &CapsuleSpan, origin: &Origin, cx: &App) -> bool {
        let tree = &self.session.read(cx).ws.tree;
        if tree.source(cap.target.node()) != origin.source {
            return false;
        }
        match &origin.image {
            Some((instance, key)) => {
                tree.instance_id() == *instance && tree.get(origin.source).is_some_and(|n| n.kind == BlockKind::Image && n.image == *key)
            }
            None => self.capsule_for_raw(cap.target, cap.raw_range.start, cx).as_ref() == Some(cap),
        }
    }

    pub(super) fn reconcile_capsule_overlays(&mut self, cx: &App) {
        let tree = &self.session.read(cx).ws.tree;
        let gone = |cap: &CapsuleSpan| !tree.contains(cap.target.node());
        let (panel, menu) =
            (self.capsule_panel.as_ref().is_some_and(|p| gone(&p.capsule)), self.capsule_menu.as_ref().is_some_and(|m| gone(&m.capsule)));
        if panel {
            self.capsule_panel = None;
        }
        if menu {
            self.capsule_menu = None;
        }
    }

    pub(super) fn place_caret_after_capsule(&mut self, cap: &CapsuleSpan, new_end: usize, cx: &mut Context<Self>) {
        if matches!(cap.kind, CapsuleKind::Image { .. }) {
            return;
        }
        let len = self.edit_text(cx).len();
        if let Some(e) = self.edit.as_mut().filter(|e| e.target == cap.target) {
            let pos = new_end.min(len);
            e.sel = pos..pos;
            e.reversed = false;
            e.marked = None;
            self.reveal_input_caret = true;
        }
    }

    /// Escape: close the menu, the card or the calendar, and leave the text as it was.
    pub fn close_capsule_overlays(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let closed = self.capsule_menu.take().is_some() | self.capsule_card.take().is_some();
        if closed {
            cx.notify();
        }
        self.close_capsule_panel(window, cx) || closed
    }

    /// Close the card being edited and put the caret back.
    fn close_capsule_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(panel) = self.capsule_panel.take() else { return false };
        if self.edit_target() == Some(panel.capsule.target) {
            // The text can have changed before the page heard of it.
            let text = self.edit_text(cx);
            let bound = |i: usize| text.floor_char_boundary(i.min(text.len()));
            let end = panel.capsule.raw_range.end;
            let (sel, reversed) = panel.before.unwrap_or((end..end, false));
            if let Some(edit) = self.edit.as_mut() {
                edit.sel = bound(sel.start)..bound(sel.end);
                edit.reversed = reversed;
            }
        }
        window.focus(&self.focus, cx);
        cx.notify();
        true
    }

    /// Never write over text that changed since the card opened. Without a draft the card just
    /// closes; with one it stays, so the draft can be copied.
    fn check_capsule_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(panel) = self.capsule_panel.as_ref() else { return false };
        if self.edit_target() == Some(panel.capsule.target) && self.capsule_holds(&panel.capsule, &panel.origin, cx) {
            return true;
        }
        if panel.has_draft(cx) {
            let input = panel.input.clone();
            if let Some(panel) = self.capsule_panel.as_mut() {
                panel.stale = true;
                panel.error = None;
            }
            input.update(cx, |f, cx| {
                if !f.is_focused(window) {
                    f.focus(window, cx);
                }
            });
            cx.notify();
        } else {
            self.close_capsule_panel(window, cx);
        }
        false
    }

    /// A press elsewhere: an address or a link's words are kept, a rename and a page search are
    /// not. False when a draft that can't be written holds the card open.
    pub(super) fn try_dismiss_capsule_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(panel) = self.capsule_panel.as_ref() else { return true };
        let kept = matches!(panel.field, CapsuleField::Url | CapsuleField::Label) || panel.stale || panel.input.read(cx).is_composing();
        if kept && panel.has_draft(cx) {
            self.commit_capsule_panel(false, window, cx);
        } else {
            self.close_capsule_panel(window, cx);
        }
        self.capsule_panel.is_none()
    }

    pub(super) fn can_activate_capsule(&self, cap: &CapsuleSpan) -> bool {
        match &cap.kind {
            CapsuleKind::ExternalLink { .. } => true,
            CapsuleKind::InternalLink { .. } | CapsuleKind::Tag(_) | CapsuleKind::Mention(_) | CapsuleKind::Date(_) => {
                !self.compact_capture
            }
            CapsuleKind::Highlight(_) | CapsuleKind::Code(_) | CapsuleKind::Math { .. } | CapsuleKind::Image { .. } => false,
        }
    }

    pub fn activate_capsule(&mut self, cap: &CapsuleSpan, window: &mut Window, cx: &mut Context<Self>) {
        self.capsule_panel = None;
        self.capsule_card = None;
        self.popover.close();
        match &cap.kind {
            CapsuleKind::InternalLink { target, .. } if !self.compact_capture => self.open_internal_link(*target, window, cx),
            CapsuleKind::ExternalLink { url, .. } => platform::host(cx).open_url(url, cx),
            CapsuleKind::Tag(tag) | CapsuleKind::Mention(tag) if !self.compact_capture => self.search_for(tag, window, cx),
            CapsuleKind::Date(date) if !self.compact_capture => self.search_for(&format!("date:{date}"), window, cx),
            _ => {}
        }
    }

    pub fn copy_capsule(&mut self, cap: &CapsuleSpan, cx: &mut Context<Self>) {
        let s = self.session.read(cx);
        let Some((_, raw, _, _)) = target_raw_state(s, self.model.zoom, cap.target) else { return };
        let Some(slice) = raw.get(cap.raw_range.clone()) else { return };
        self.write_clipboard_text(slice.to_string(), cx);
    }

    pub fn copy_capsule_plain(&mut self, cap: &CapsuleSpan, cx: &mut Context<Self>) {
        self.write_clipboard_text(cap.plain_text().to_string(), cx);
    }

    pub(super) fn write_clipboard_text(&mut self, text: String, cx: &mut Context<Self>) {
        platform::host(cx).write_clipboard(ClipboardItem::new_string(text), cx);
        cx.emit(PageEvent::Toast(t!("capsule.copied").into()));
    }

    pub(super) fn rewrite_capsule_range(
        &mut self,
        cap: &CapsuleSpan,
        replacement: &str,
        select_replacement: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.reading_mode {
            return;
        }
        let target = cap.target;
        let start = cap.raw_range.start;
        self.begin_edit(target, start, false, cx);
        window.focus(&self.focus, cx);
        let max_len = self.edit_text(cx).len();
        let old_end = cap.raw_range.end.min(max_len);
        let new_end = start + replacement.len();
        let final_sel = (select_replacement && !replacement.is_empty()).then_some(start..new_end);
        let allow_newline = matches!(cap.kind, CapsuleKind::Math { display: true, .. });
        self.replace_edit_text_sealed(start..old_end, replacement, final_sel, allow_newline, cx);
        self.reveal_input_caret = true;
        cx.notify();
    }

    fn page_matches(&self, query: &str, exclude: NodeId, cx: &App) -> Vec<(NodeId, String)> {
        let s = self.lookup_session().read(cx);
        let mut scan = QuickFind::new(&s.ws.tree, query, MATCHES, &[exclude], false);
        scan.advance(&s.ws.tree, usize::MAX);
        let exclude_src = s.ws.tree.contains(exclude).then(|| s.ws.tree.source(exclude));
        let hits = scan.finish().0;
        hits.into_iter().filter(|id| *id != exclude && Some(*id) != exclude_src).map(|id| (id, s.node_label(id))).collect()
    }

    fn page_title(&self, id: NodeId, cx: &App) -> Option<String> {
        let s = self.lookup_session().read(cx);
        s.ws.tree.contains(id).then(|| s.node_label(id))
    }

    pub(super) fn edit_capsule_with_f2(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(cap) = self.touched_capsule(cx, |c| !c.kind.is_styled_text()) else { return false };
        self.edit_capsule(cap, window, cx);
        true
    }

    /// Edit what `cap` hides, or a name everywhere: in the card, in the calendar, or, for a
    /// formula, in its source.
    pub fn edit_capsule(&mut self, cap: CapsuleSpan, window: &mut Window, cx: &mut Context<Self>) {
        match (&cap.kind, cap.kind.field()) {
            (CapsuleKind::Math { .. }, _) => self.enter_math(&cap, window, cx),
            (CapsuleKind::Date(_), _) => self.open_calendar(cap, true, window, cx),
            (_, Some(field)) => self.edit_capsule_field(cap, field, window, cx),
            _ => {}
        }
    }

    /// Show what a pressed link or date hides, with the caret staying in the text.
    pub fn show_capsule_card(&mut self, cap: CapsuleSpan, window: &mut Window, cx: &mut Context<Self>) {
        if self.reading_mode || self.capsule_card.as_ref().is_some_and(|c| c.capsule == cap) {
            return;
        }
        if matches!(cap.kind, CapsuleKind::Date(_)) {
            self.open_calendar(cap, false, window, cx);
        } else if cap.is_link() {
            self.popover.close();
            self.capsule_card =
                Some(CapsuleCard { capsule: cap, calendar: None, seat: Seat::default(), entrance: EnterAnim::start(cx), _keys: None });
            cx.notify();
        }
    }

    fn open_calendar(&mut self, cap: CapsuleSpan, keys: bool, window: &mut Window, cx: &mut Context<Self>) {
        let CapsuleKind::Date(date) = &cap.kind else { return };
        let Some(day) = parse_day(date).filter(|_| !self.reading_mode) else { return };
        if !self.caret_touches(&cap) {
            self.begin_edit(cap.target, cap.raw_range.end, false, cx);
        }
        window.focus(&self.focus, cx);
        self.capsule_menu = None;
        self.popover.close();
        self.close_inline();
        if let Some(edit) = self.edit.as_mut().filter(|e| !e.sel.is_empty()) {
            edit.sel = cap.raw_range.end..cap.raw_range.end;
        }
        let entity = cx.weak_entity();
        let keys = keys.then(|| {
            cx.intercept_keystrokes(move |event, window, cx| {
                let key = &event.keystroke;
                if key.modifiers.modified() || window.has_pending_keystrokes() {
                    return;
                }
                let Some(page) = entity.upgrade() else { return };
                if !page.read(cx).focus.is_focused(window) || page.read(cx).capsule_card.is_none() {
                    return;
                }
                if page.update(cx, |this, cx| this.calendar_key(&key.key, window, cx)) {
                    window.prevent_default();
                    cx.stop_propagation();
                }
            })
        });
        self.capsule_card = Some(CapsuleCard {
            calendar: Some(CardCalendar { year: day.year(), month: day.month(), day: date.clone() }),
            capsule: cap,
            seat: Seat::default(),
            entrance: EnterAnim::start(cx),
            _keys: keys,
        });
        cx.notify();
    }

    fn calendar_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(calendar) = self.capsule_card.as_mut().and_then(|c| c.calendar.as_mut()) else { return false };
        let Some(day) = parse_day(&calendar.day) else { return false };
        let next = match key {
            "left" => day.checked_sub_days(Days::new(1)),
            "right" => day.checked_add_days(Days::new(1)),
            "up" => day.checked_sub_days(Days::new(7)),
            "down" => day.checked_add_days(Days::new(7)),
            "pageup" => day.checked_sub_months(Months::new(1)),
            "pagedown" => day.checked_add_months(Months::new(1)),
            "enter" => {
                let date = calendar.day.clone();
                self.write_date(&date, window, cx);
                return true;
            }
            _ => return false,
        };
        if let Some(day) = next {
            *calendar = CardCalendar { year: day.year(), month: day.month(), day: day.format("%Y-%m-%d").to_string() };
            cx.notify();
        }
        true
    }

    /// Put `date` where the calendar's date is.
    fn write_date(&mut self, date: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(card) = self.capsule_card.take() else { return };
        cx.notify();
        if parse_day(date).is_none()
            || self.capsule_for_raw(card.capsule.target, card.capsule.raw_range.start, cx).as_ref() != Some(&card.capsule)
        {
            return;
        }
        if card.capsule.plain_text() == date {
            self.place_caret_after_capsule(&card.capsule, card.capsule.raw_range.end, cx);
        } else {
            self.rewrite_capsule_range(&card.capsule, date, false, window, cx);
        }
    }

    fn caret_touches(&self, cap: &CapsuleSpan) -> bool {
        self.edit.as_ref().is_some_and(|e| {
            e.target == cap.target && e.sel.is_empty() && cap.raw_range.start <= e.sel.start && e.sel.end <= cap.raw_range.end
        })
    }

    /// Edit `field` of `cap` in the one-line card.
    pub fn edit_capsule_field(&mut self, cap: CapsuleSpan, field: CapsuleField, window: &mut Window, cx: &mut Context<Self>) {
        if self.reading_mode {
            return;
        }
        let Some(origin) = self.capsule_origin(&cap, cx) else { return };
        // The card a click showed turns into a field where it is.
        let shown = self.capsule_card.take().filter(|c| c.capsule == cap && c.calendar.is_none());
        let touches = |e: &&Edit| e.target == cap.target && e.sel.start <= cap.raw_range.end && cap.raw_range.start <= e.sel.end;
        let before = self.edit.as_ref().filter(touches).map(|e| (e.sel.clone(), e.reversed));
        self.begin_edit(cap.target, cap.raw_range.start, false, cx);
        if let Some(e) = self.edit.as_mut() {
            e.sel = cap.raw_range.clone();
            e.reversed = false;
        }
        let uses = match &cap.kind {
            CapsuleKind::Tag(tag) | CapsuleKind::Mention(tag) => self.session.read(cx).ws.tree.tag_usage(tag).0,
            _ => 0,
        };
        let matches = if field == CapsuleField::Target { self.page_matches("", cap.target.node(), cx) } else { Vec::new() };

        let entity = cx.weak_entity();
        let (submit, escape, keys) = (entity.clone(), entity.clone(), entity);
        let input = cx.new(|cx| {
            TextField::new(cx)
                .with_id("capsule-field")
                .with_text(cap.kind.value(field))
                .with_embedded(true)
                .with_placeholder(field_placeholder(field))
                .with_placeholder_when_focused(true)
                .with_single_line_viewport(true)
                .on_submit(move |_, window, cx| {
                    // Deferred: committing reads the field this runs in.
                    let weak = submit.clone();
                    window.defer(cx, move |window, cx| {
                        let _ = weak.update(cx, |this, cx| this.commit_capsule_panel(false, window, cx));
                    });
                })
                .on_escape(move |window, cx| {
                    let _ = escape.update(cx, |this, cx| {
                        this.close_capsule_overlays(window, cx);
                    });
                })
                .on_key_intercept(move |ev, window, cx| {
                    let k = &ev.keystroke;
                    if k.modifiers.secondary(cx) && k.key == "enter" {
                        let weak = keys.clone();
                        window.defer(cx, move |window, cx| {
                            let _ = weak.update(cx, |this, cx| this.commit_capsule_panel(true, window, cx));
                        });
                        return true;
                    }
                    let step = match k.key.as_str() {
                        "up" => -1,
                        "down" => 1,
                        _ => return false,
                    };
                    if k.modifiers.modified() || field != CapsuleField::Target {
                        return false;
                    }
                    let _ = keys.update(cx, |this, cx| this.step_capsule_match(step, cx));
                    true
                })
        });
        let changes = cx.subscribe(&input, |this, _, ev: &TextFieldEvent, cx| {
            if let TextFieldEvent::Changed(text) = ev {
                this.capsule_text_changed(text, cx);
            }
        });
        input.update(cx, |f, cx| {
            f.select_all_text(cx);
            f.focus(window, cx);
        });
        let (seat, entrance) = match shown {
            Some(card) => (card.seat, card.entrance),
            None => (Seat::default(), EnterAnim::start(cx)),
        };
        self.capsule_panel = Some(CapsulePanel {
            capsule: cap,
            field,
            input,
            error: None,
            stale: false,
            uses,
            matches,
            selected: None,
            origin,
            before,
            // A page search is taller than the card it grew from.
            seat: if field == CapsuleField::Target { Seat { above: None, ..seat } } else { seat },
            entrance,
            _changes: changes,
        });
        cx.notify();
    }

    fn capsule_text_changed(&mut self, text: &str, cx: &mut Context<Self>) {
        let Some(panel) = self.capsule_panel.as_mut() else { return };
        panel.error = None;
        if panel.field == CapsuleField::Target {
            let exclude = panel.capsule.target.node();
            let matches = self.page_matches(text, exclude, cx);
            if let Some(panel) = self.capsule_panel.as_mut() {
                panel.selected = (!text.trim().is_empty() && !matches.is_empty()).then_some(0);
                panel.matches = matches;
            }
        }
        cx.notify();
    }

    fn step_capsule_match(&mut self, step: isize, cx: &mut Context<Self>) {
        let Some(panel) = self.capsule_panel.as_mut().filter(|p| !p.matches.is_empty()) else { return };
        let count = panel.matches.len() as isize;
        let from = panel.selected.map_or(if step > 0 { -1 } else { 0 }, |ix| ix as isize);
        panel.selected = Some((from + step).rem_euclid(count) as usize);
        cx.notify();
    }

    /// Type `text` into the open card or calendar.
    pub fn set_capsule_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        if let Some(calendar) = self.capsule_card.as_mut().and_then(|c| c.calendar.as_mut()) {
            let day = parse_day(text).ok_or("expected a date like 2026-12-28")?;
            *calendar = CardCalendar { year: day.year(), month: day.month(), day: text.trim().to_string() };
            cx.notify();
            return Ok(());
        }
        let input = self.capsule_panel.as_ref().ok_or("no active capsule panel")?.input.clone();
        input.update(cx, |input, cx| {
            input.set_text(text, false, cx);
            input.focus(window, cx);
        });
        self.capsule_text_changed(text, cx);
        Ok(())
    }

    /// Commit for callers that need to know why the card kept its value.
    pub fn try_commit_capsule_panel(&mut self, open_after: bool, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        if let Some(day) = self.capsule_card.as_ref().and_then(|c| c.calendar.as_ref()).map(|c| c.day.clone()) {
            self.write_date(&day, window, cx);
            return Ok(());
        }
        if self.capsule_panel.is_none() {
            return Err("no active capsule panel".into());
        }
        self.commit_capsule_panel(open_after, window, cx);
        match self.capsule_panel.as_ref() {
            Some(CapsulePanel { error: Some(error), field, .. }) => Err(format!("invalid capsule field {field:?}: {error:?}")),
            Some(CapsulePanel { stale: true, .. }) => Err("the text changed under the capsule panel".into()),
            _ => Ok(()),
        }
    }

    /// Write the card's value as one undo step and close it; with `open_after`, then follow the
    /// link. A value that can't be written keeps the card open.
    pub fn commit_capsule_panel(&mut self, open_after: bool, window: &mut Window, cx: &mut Context<Self>) {
        if !self.check_capsule_panel(window, cx) {
            return;
        }
        let Some(panel) = self.capsule_panel.as_ref() else { return };
        if panel.input.read(cx).is_composing() {
            let input = panel.input.clone();
            input.update(cx, |f, cx| {
                if !f.is_focused(window) {
                    f.focus(window, cx);
                }
            });
            return;
        }
        let entered = panel.input.read(cx).text().to_string();
        let cap = panel.capsule.clone();
        let title = match &cap.kind {
            CapsuleKind::InternalLink { target, .. } => self.page_title(*target, cx),
            _ => None,
        };
        let result = match panel.field {
            CapsuleField::Target => match panel.selected.and_then(|ix| panel.matches.get(ix)) {
                Some((page, name)) => {
                    cap.kind.retarget(*page, name, title.as_deref()).map(CapsuleWrite::Replace).ok_or(CapsuleError::TargetNotFound)
                }
                // Enter without a search changes nothing.
                None if entered.trim().is_empty() => {
                    self.close_capsule_panel(window, cx);
                    return;
                }
                None => Err(CapsuleError::TargetNotFound),
            },
            _ if !panel.has_draft(cx) && !open_after => {
                self.close_capsule_panel(window, cx);
                return;
            }
            field => cap.kind.apply(field, &entered, title.as_deref()),
        };
        let write = match result {
            Ok(write) => write,
            Err(error) => {
                if let Some(panel) = self.capsule_panel.as_mut() {
                    panel.error = Some(error);
                    panel.input.clone().update(cx, |f, cx| f.focus(window, cx));
                }
                cx.notify();
                return;
            }
        };
        self.capsule_panel = None;
        match write {
            CapsuleWrite::Rename { old, new } => {
                if old == new {
                    self.place_caret_after_capsule(&cap, cap.raw_range.end, cx);
                } else {
                    self.rename_tag_everywhere(&cap, &old, &new, cx);
                }
                window.focus(&self.focus, cx);
                if open_after && !self.compact_capture {
                    self.search_for(&new, window, cx);
                }
            }
            CapsuleWrite::Replace(replacement) => {
                if self.edit_text(cx).get(cap.raw_range.clone()) == Some(replacement.as_str()) {
                    self.place_caret_after_capsule(&cap, cap.raw_range.end, cx);
                } else {
                    self.rewrite_capsule_range(&cap, &replacement, false, window, cx);
                }
                window.focus(&self.focus, cx);
                let next = open_after.then(|| self.capsule_for_raw(cap.target, cap.raw_range.start, cx)).flatten();
                if let Some(next) = next.filter(|c| self.can_activate_capsule(c)) {
                    self.activate_capsule(&next, window, cx);
                }
            }
        }
        cx.notify();
    }

    /// Rename `old` to `new` in every bullet as one undo step, keeping the caret after the
    /// renamed capsule when that line is being edited.
    fn rename_tag_everywhere(&mut self, cap: &CapsuleSpan, old: &str, new: &str, cx: &mut Context<Self>) {
        self.seal_history(cx);
        let before = self.caret();
        let shift_before: isize = {
            let s = self.session.read(cx);
            let raw = target_raw_state(s, self.model.zoom, cap.target).map(|(_, raw, _, _)| raw).unwrap_or_default();
            markup::tag_hierarchy_prefix_ranges(&raw, old)
                .into_iter()
                .filter(|r| r.end <= cap.raw_range.start)
                .map(|r| new.len() as isize - (r.end - r.start) as isize)
                .sum()
        };
        let changed = self.session.update(cx, |s, _| s.ws.tree.rename_tag(old, new));
        if changed.is_empty() {
            return;
        }
        for id in &changed {
            self.heights.invalidate_row(*id);
        }
        if self.edit.as_ref().is_some_and(|e| e.target == cap.target) {
            let caret = (cap.raw_range.start as isize + shift_before) as usize + new.len();
            self.set_edit_only(Some(Edit::new(cap.target, caret)), cx);
        }
        self.commit_structure(before, true, cx);
        cx.emit(PageEvent::Toast(t!("capsule.tag_renamed", count = changed.len())));
    }

    /// Run an action of a card or a menu on `cap`. `at` is where a further menu opens.
    pub fn run_capsule_action(
        &mut self,
        cap: &CapsuleSpan,
        action: CapsuleAction,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = cap.target.node();
        match action {
            CapsuleAction::Open => match &cap.kind {
                CapsuleKind::Date(date) if !self.compact_capture => {
                    self.capsule_card = None;
                    let id = self.session.update(cx, |s, cx| s.open_day(date, cx));
                    self.zoom_to(id, window, cx);
                }
                CapsuleKind::Date(_) => {}
                _ => self.activate_capsule(cap, window, cx),
            },
            CapsuleAction::FindRelated => {
                self.capsule_card = None;
                let query = match &cap.kind {
                    CapsuleKind::Date(day) => format!("date:{day}"),
                    _ => cap.plain_text().trim().to_string(),
                };
                if !self.compact_capture && !query.is_empty() {
                    self.search_for(&query, window, cx);
                }
            }
            CapsuleAction::Edit(field) => self.edit_capsule_field(cap.clone(), field, window, cx),
            CapsuleAction::PickDate => self.open_calendar(cap.clone(), true, window, cx),
            CapsuleAction::CopyUrl => {
                if let CapsuleKind::ExternalLink { url, .. } = &cap.kind {
                    self.write_clipboard_text(url.clone(), cx);
                }
            }
            CapsuleAction::CopyRaw => self.copy_capsule(cap, cx),
            CapsuleAction::CopyPlain => self.copy_capsule_plain(cap, cx),
            CapsuleAction::Unlink | CapsuleAction::RemoveHighlight | CapsuleAction::Unwrap => {
                if let Some(replacement) = cap.kind.action_replacement(action) {
                    self.rewrite_capsule_range(cap, &replacement, false, window, cx);
                }
            }
            CapsuleAction::EditCaption => {
                let end = self.session.read(cx).ws.tree.content(id).text.len();
                self.start_edit(Target::Text(id), end, window, cx);
            }
            CapsuleAction::ReplaceImage => self.pick_replacement_image(id, cx),
            CapsuleAction::CopyImage => {
                if self.copy_image(id, cx) {
                    cx.emit(PageEvent::Toast(t!("capsule.copied").into()));
                }
            }
            CapsuleAction::SaveImage => self.save_image(id, cx),
            CapsuleAction::More => self.open_bullet_menu(id, at, cx),
        }
        cx.notify();
    }

    /// Open the right-click menu.
    pub fn open_capsule_menu(&mut self, cap: CapsuleSpan, at: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(origin) = self.capsule_origin(&cap, cx) else { return };
        self.popover.close();
        self.capsule_panel = None;
        self.capsule_card = None;
        self.capsule_menu = Some(CapsuleMenu {
            at,
            capsule: cap,
            origin,
            cursor: MenuCursor::default(),
            scroll: ScrollHandle::new(),
            entrance: EnterAnim::start(cx),
        });
        cx.notify();
    }

    /// The right-click menu of whatever shows at `raw_ix`.
    pub(super) fn open_capsule_menu_at_raw(&mut self, target: Target, raw_ix: usize, at: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        let Some(cap) = self.capsule_for_raw(target, raw_ix, cx) else { return false };
        self.open_capsule_menu(cap, at, cx);
        true
    }

    pub fn pick_capsule_menu(&mut self, action: CapsuleAction, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.capsule_menu.take() else { return };
        cx.notify();
        if self.capsule_holds(&menu.capsule, &menu.origin, cx) {
            window.focus(&self.focus, cx);
            self.run_capsule_action(&menu.capsule, action, menu.at, window, cx);
        }
    }

    /// Whether `action` can run here.
    fn offers(&self, cap: &CapsuleSpan, action: CapsuleAction) -> bool {
        let leaves = match action {
            CapsuleAction::FindRelated => true,
            CapsuleAction::Open => !matches!(cap.kind, CapsuleKind::ExternalLink { .. }),
            _ => false,
        };
        (!self.reading_mode || action.reads_only()) && !(self.compact_capture && leaves)
    }

    pub(super) fn render_capsule_menu(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let cap = self.capsule_menu.as_ref()?.capsule.clone();
        let groups: Vec<Vec<CapsuleAction>> = cap
            .kind
            .menu()
            .into_iter()
            .map(|group| group.into_iter().filter(|a| self.offers(&cap, *a)).collect::<Vec<_>>())
            .filter(|group| !group.is_empty())
            .collect();
        let (focus, entity) = (self.focus.clone(), cx.entity());
        let state = self.capsule_menu.as_mut()?;
        let mut menu = ReadingMenu::new("capsule-menu", ReadingMenuDock::Point(state.at), state.cursor);
        let mut row = 0;
        for (i, group) in groups.into_iter().enumerate() {
            if i > 0 {
                menu.separator();
            }
            for action in group {
                let (icon, label) = action_label(&cap.kind, action);
                let f2 = match action {
                    CapsuleAction::PickDate => true,
                    CapsuleAction::Edit(field) => cap.kind.field() == Some(field),
                    _ => false,
                };
                menu.item(ReadingItem::new(("capsule-menu-item", row), VisualIcon::Svg(icon), label, f2.then(|| "F2".to_string()), action));
                row += 1;
            }
        }
        let motion = state.entrance.sample(window, cx);
        let scroll = state.scroll.clone();
        Some(menu.with_motion(motion).paint(&focus, &scroll, window, cx, move |intent, window, app| {
            entity.update(app, |this, cx| match intent {
                ReadingMenuIntent::Pick(action) => this.pick_capsule_menu(*action, window, cx),
                ReadingMenuIntent::CursorChanged(cursor) => {
                    if let Some(m) = this.capsule_menu.as_mut() {
                        m.cursor = *cursor;
                        cx.notify();
                    }
                }
                ReadingMenuIntent::Close => {
                    this.capsule_menu = None;
                    cx.notify();
                }
            });
        }))
    }

    // A replacement belongs to a specific picture, not its editable caption.
    fn replacement_image<'a>(&self, id: NodeId, cx: &'a App) -> Option<(u64, NodeId, &'a str)> {
        let tree = &self.session.read(cx).ws.tree;
        if self.reading_mode {
            return None;
        }
        let node = tree.get(self.live_row_source(id, tree)?)?;
        (node.kind == BlockKind::Image && !node.image.is_empty()).then_some((tree.instance_id(), node.id, node.image.as_str()))
    }

    fn pick_replacement_image(&mut self, id: NodeId, cx: &mut Context<Self>) {
        let Some((tree_id, source, original)) = self.replacement_image(id, cx) else { return };
        let original = original.to_owned();
        let task = super::images::pick_image_files(false, cx);
        cx.spawn(async move |page, cx| match task.await {
            Ok(Some(files)) => {
                let Some(file) = files.into_iter().next() else { return };
                let _ = page.update(cx, |this, cx| {
                    if this.replacement_image(id, cx) != Some((tree_id, source, original.as_str())) {
                        return;
                    }
                    let bytes = match file {
                        PickedFile::Path(p) => match std::fs::read(&p) {
                            Ok(b) => b,
                            Err(e) => {
                                cx.emit(PageEvent::Toast(t!("package.import.unreadable", path = p.display(), error = e)));
                                return;
                            }
                        },
                        PickedFile::Bytes { bytes, .. } => bytes,
                    };
                    this.replace_image(id, &bytes, cx);
                });
            }
            Ok(None) => {}
            Err(err) => {
                let _ = page.update(cx, |_, cx| cx.emit(PageEvent::Toast(err.display_message())));
            }
        })
        .detach();
    }

    /// Store `bytes` and show them in image bullet `id` instead, as one undo step.
    pub fn replace_image(&mut self, id: NodeId, bytes: &[u8], cx: &mut Context<Self>) {
        let tree = &self.session.read(cx).ws.tree;
        let Some(mut node) = tree.get(tree.source(id)).filter(|n| n.kind == BlockKind::Image).cloned() else { return };
        let name = match self.store_bullet_image(bytes, cx) {
            Ok(name) => name,
            Err(e) => {
                cx.emit(PageEvent::Toast(e));
                return;
            }
        };
        let before = self.caret();
        node.image = name;
        self.session.update(cx, |s, _| s.ws.tree.put(node));
        self.heights.invalidate_row(id);
        self.commit_structure(before, false, cx);
        cx.notify();
    }

    fn save_image(&mut self, id: NodeId, cx: &mut Context<Self>) {
        let (name, caption, bytes) = {
            let s = self.session.read(cx);
            let n = s.ws.tree.content(id);
            (n.image.clone(), n.text.clone(), s.read_image_bytes(&n.image))
        };
        let Some(bytes) = bytes else { return };
        let ext = name.rsplit_once('.').map_or("png", |(_, e)| e);
        let stem: String = caption.chars().filter(|c| !"/\\:*?\"<>|".contains(*c)).collect::<String>().trim().chars().take(60).collect();
        let stem = if stem.is_empty() { t!("capsule.image_file").to_string() } else { stem };
        let mime = flowie_core::images::mime_of(&name);
        cx.emit(PageEvent::SaveFile { file_name: format!("{stem}.{ext}"), mime, bytes });
    }

    /// Show the end state of the cards and the menu at once.
    pub(super) fn settle_capsule_motion(&mut self) {
        let entrances = [
            self.capsule_panel.as_mut().map(|p| &mut p.entrance),
            self.capsule_card.as_mut().map(|c| &mut c.entrance),
            self.capsule_menu.as_mut().map(|m| &mut m.entrance),
        ];
        entrances.into_iter().flatten().for_each(EnterAnim::finish);
    }

    /// Drop the card once the caret has left its link or date, or the text under it changed.
    fn sync_capsule_card(&mut self, window: &Window, cx: &App) {
        let Some(card) = self.capsule_card.as_ref() else { return };
        let cap = &card.capsule;
        let busy = self.capsule_panel.is_some() || self.capsule_menu.is_some() || self.inline.is_some() || self.is_composing();
        let holds = !busy
            && !self.reading_mode
            && self.focus.is_focused(window)
            && self.caret_touches(cap)
            && self.capsule_for_raw(cap.target, cap.raw_range.start, cx).as_ref() == Some(cap);
        if !holds {
            self.capsule_card = None;
        }
    }

    /// After a paint moved the edited text, its card has to follow. True when it does.
    pub(super) fn capsule_card_moved(&mut self, cx: &App) -> bool {
        let start = match (&self.capsule_panel, &self.capsule_card) {
            (Some(p), _) => p.capsule.raw_range.start,
            (_, Some(c)) => c.capsule.raw_range.start,
            _ => return false,
        };
        let Some(anchor) = self.line_anchor(start, cx) else { return false };
        let seat = match (&mut self.capsule_panel, &mut self.capsule_card) {
            (Some(p), _) => &mut p.seat,
            (_, Some(c)) => &mut c.seat,
            _ => return false,
        };
        seat.anchor.replace(anchor) != Some(anchor)
    }

    /// What `cap` hides, which sets the width of its card whether it rests or is edited.
    fn capsule_text(&self, cap: &CapsuleSpan, cx: &App) -> Option<String> {
        match &cap.kind {
            CapsuleKind::ExternalLink { bare: true, .. } => None,
            CapsuleKind::ExternalLink { url, .. } => Some(url.clone()),
            CapsuleKind::InternalLink { target, .. } => self.page_title(*target, cx),
            _ => Some(cap.plain_text().to_string()),
        }
    }

    fn capsule_card_width(&self, cap: &CapsuleSpan, window: &Window, cx: &App) -> Pixels {
        let theme = cx.theme();
        let text: SharedString = self.capsule_text(cap, cx).unwrap_or_default().replace('\n', " ").into();
        let run = TextRun {
            len: text.len(),
            font: window.text_style().font(),
            color: theme.colors.text,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let width = if text.is_empty() { px(0.) } else { window.text_system().shape_line(text, theme.font_size.sub, &[run], None).width };
        capsule_row_width(width, self.list.viewport_bounds().size.width, cap.is_link(), theme.ui_scale)
    }

    pub fn render_capsule_card(&mut self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.sync_capsule_card(window, cx);
        let cap = match (&self.capsule_panel, &self.capsule_card) {
            (Some(p), _) => p.capsule.clone(),
            (_, Some(c)) => c.capsule.clone(),
            _ => return None,
        };
        let scale = cx.theme().ui_scale;
        let anchor = self.line_anchor(cap.raw_range.start, cx);
        let width = self.capsule_card_width(&cap, window, cx);
        let page = cx.entity();
        let on_intent = move |intent: CapsuleIntent, window: &mut Window, app: &mut App| {
            page.update(app, |this, cx| this.capsule_intent(intent, window, cx));
        };

        if let Some(panel) = self.capsule_panel.as_mut() {
            let place = panel.seat.place(anchor, capsule_row_height(panel.matches.len(), scale), scale)?;
            let motion = panel.entrance.sample(window, cx);
            let matches = panel.matches.iter().map(|(_, title)| InlineCompletionItem {
                icon: VisualIcon::Svg("file-text"),
                prefix: SharedString::default(),
                label: title.clone().into(),
                detail: SharedString::default(),
                indent: 0,
            });
            let enter = match panel.field {
                CapsuleField::Tag | CapsuleField::Mention => t!("capsule.rename_uses", count = panel.uses),
                _ => t!("capsule.action.save").into(),
            };
            let props = CapsuleRowProps {
                place,
                width,
                lead: CapsuleLead::Input(panel.input.clone()),
                trail: CapsuleTrail::Enter(enter.into()),
                fault: if panel.stale { Some(t!("capsule.error.stale").into()) } else { panel.error.map(error_text) },
                matches: matches.collect(),
                selected: panel.selected,
                guard: Some(std::rc::Rc::new(|focus: &gpui::FocusHandle, action: &DispatchTarget, window: &mut Window, cx: &mut App| {
                    super::guard_outline_field_action(focus.clone())(action, window, cx);
                })),
            };
            return Some(capsule_row(props, motion, cx, on_intent));
        }

        let shown = match self.capsule_text(&cap, cx) {
            Some(text) => (flowie_editor::capsule::short_url(&text).replace('\n', " "), false),
            None if matches!(cap.kind, CapsuleKind::InternalLink { .. }) => (t!("capsule.target_deleted").to_string(), true),
            None => (t!("capsule.action.add_label").to_string(), true),
        };
        let buttons = cap
            .kind
            .buttons()
            .into_iter()
            .filter(|a| self.offers(&cap, *a))
            .map(|a| {
                let (icon, label) = action_label(&cap.kind, a);
                CapsuleButton { icon, label }
            })
            .collect();
        let card = self.capsule_card.as_mut()?;
        let height = if card.calendar.is_some() {
            capsule_calendar_size(self.list.viewport_bounds().size.width, scale).height
        } else {
            capsule_row_height(0, scale)
        };
        let place = card.seat.place(anchor, height, scale)?;
        if anchor.is_none_or(|a| a.is_out_of_sight()) {
            return None;
        }
        let motion = card.entrance.sample(window, cx);
        Some(match &card.calendar {
            Some(calendar) => {
                let props = CapsuleCalendarProps {
                    place,
                    year: calendar.year,
                    month: calendar.month,
                    day: calendar.day.clone().into(),
                    today: today().into(),
                    buttons,
                };
                capsule_calendar(props, motion, cx, on_intent)
            }
            None => {
                let props = CapsuleRowProps {
                    place,
                    width,
                    lead: CapsuleLead::Shown { text: shown.0.into(), faint: shown.1 },
                    trail: CapsuleTrail::Buttons(buttons),
                    fault: None,
                    matches: Vec::new(),
                    selected: None,
                    guard: None,
                };
                capsule_row(props, motion, cx, on_intent)
            }
        })
    }

    fn capsule_intent(&mut self, intent: CapsuleIntent, window: &mut Window, cx: &mut Context<Self>) {
        match intent {
            CapsuleIntent::Edit => {
                if let Some(cap) = self.capsule_card.as_ref().map(|c| c.capsule.clone()) {
                    self.edit_capsule(cap, window, cx);
                }
            }
            CapsuleIntent::Commit => self.commit_capsule_panel(false, window, cx),
            CapsuleIntent::Button(ix) => {
                let Some(cap) = self.capsule_card.as_ref().map(|c| c.capsule.clone()) else { return };
                if let Some(action) = cap.kind.buttons().into_iter().filter(|a| self.offers(&cap, *a)).nth(ix) {
                    self.run_capsule_action(&cap, action, Point::default(), window, cx);
                }
            }
            CapsuleIntent::PickMatch(ix) => {
                if let Some(panel) = self.capsule_panel.as_mut() {
                    panel.selected = Some(ix);
                    self.commit_capsule_panel(false, window, cx);
                }
            }
            CapsuleIntent::PickDate(date) => self.write_date(&date, window, cx),
            CapsuleIntent::ShiftMonth(delta) => {
                if let Some(calendar) = self.capsule_card.as_mut().and_then(|c| c.calendar.as_mut()) {
                    (calendar.year, calendar.month) = shift_month((calendar.year, calendar.month), delta);
                    cx.notify();
                }
            }
            CapsuleIntent::DismissOutside => {
                self.try_dismiss_capsule_panel(window, cx);
            }
        }
    }
}

impl CapsulePanel {
    /// Whether anything was typed that closing would lose.
    fn has_draft(&self, cx: &App) -> bool {
        let input = self.input.read(cx);
        input.is_composing() || input.text() != self.capsule.kind.value(self.field)
    }
}

#[cfg(test)]
mod replacement_tests {
    use super::super::images::MemoryImages;
    use super::*;
    use crate::config::AppConfig;
    use crate::services::config_store::ConfigStore;
    use flowie_core::{Tree, ROOT};
    use flowie_doc::Workspace;
    use flowie_editor::BlockSel;
    use gpui::{point, TestAppContext};

    // Run the real context-menu action. Only the chooser and blob store are in memory.
    // Change the document before the picker task can deliver its result.
    fn replace_while(cx: &mut TestAppContext, action: &str) -> (Entity<DocumentSession>, NodeId, NodeId, NodeId) {
        cx.update(|cx| cx.set_global(MemoryImages));
        let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
        let (a, b, row) = session.update(cx, |s, cx| {
            let tree = &mut s.ws.tree;
            let a = tree.create_at(ROOT, 0, "图");
            let b = tree.create_at(ROOT, 1, "图");
            for id in [a, b] {
                let mut image = tree.node(id).clone();
                image.kind = BlockKind::Image;
                image.image = "old.svg".into();
                tree.put(image);
            }
            let row = if matches!(action, "mirror" | "caption") { tree.create_mirror(a, ROOT, 2).unwrap() } else { a };
            s.commit_structure(None, None, None, false, false, cx);
            (a, b, row)
        });
        let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
        let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
        page.update_in(cx, |p, window, cx| {
            let cap = p.image_capsule(row, cx).expect("image bullet");
            p.set_block_only(Some(BlockSel { anchor: row, head: row }), cx);
            p.open_capsule_menu(cap, point(px(10.), px(10.)), cx);
            p.pick_capsule_menu(CapsuleAction::ReplaceImage, window, cx);
            assert!(p.capsule_menu.is_none());
            session.update(cx, |s, cx| {
                let tree = &mut s.ws.tree;
                match action {
                    "delete" => tree.delete(row),
                    "trash" => tree.trash(row),
                    "mirror" => {
                        let mut mirror = tree.node(row).clone();
                        mirror.mirror = b;
                        tree.put(mirror);
                        assert_eq!(tree.source(row), b);
                    }
                    "workspace" => {
                        let replacement = Tree::from_nodes(tree.nodes().cloned());
                        assert_ne!(replacement.instance_id(), tree.instance_id());
                        s.ws = Workspace::new(replacement);
                    }
                    "kind" => tree.set_kind(a, BlockKind::Bullet),
                    "newer" => {
                        let mut image = tree.node(a).clone();
                        image.image = "newer.svg".into();
                        tree.put(image);
                    }
                    "caption" => tree.set_text(a, "新标题"),
                    _ => unreachable!(),
                }
                s.commit_structure(None, None, None, false, false, cx);
            });
        });
        cx.run_until_parked();
        (session, a, b, row)
    }

    #[gpui::test]
    fn image_replacement_click_checks_the_picture_that_opened_the_menu(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_global(MemoryImages));
        for replaced in [false, true] {
            let mut tree = Tree::new();
            let row = tree.create_at(ROOT, 0, "同名图片");
            let mut image = tree.node(row).clone();
            image.kind = BlockKind::Image;
            image.image = "old.svg".into();
            image.note = "说明".into();
            tree.put(image);
            let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
            let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
            let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
            cx.simulate_resize(gpui::size(px(960.), px(720.)));
            page.update_in(cx, |p, _, cx| {
                let cap = p.image_capsule(row, cx).unwrap();
                p.set_block_only(Some(BlockSel { anchor: row, head: row }), cx);
                p.open_capsule_menu(cap, point(px(120.), px(120.)), cx);
                p.settle_motion(cx);
            });
            cx.run_until_parked();

            // Let the normal session event reach the mounted page before clicking Replace.
            session.update(cx, |s, cx| {
                let mut next = s.ws.tree.node(row).clone();
                if replaced {
                    next.image = "newer.svg".into();
                } else {
                    next.note = "新说明".into();
                }
                s.ws.tree.put(next);
                s.commit_structure(None, None, None, false, false, cx);
            });
            cx.run_until_parked();
            page.update_in(cx, |p, window, cx| p.pick_capsule_menu(CapsuleAction::ReplaceImage, window, cx));
            cx.run_until_parked();
            assert!(page.read_with(cx, |p, _| p.capsule_menu.is_none()));
            session.read_with(cx, |s, _| {
                let node = s.ws.tree.node(row);
                assert_eq!(node.text, "同名图片");
                if replaced {
                    assert_eq!((node.image.as_str(), node.note.as_str(), s.ws.blobs.len()), ("newer.svg", "说明", 0));
                } else {
                    assert_eq!(node.note, "新说明");
                    assert_eq!(s.ws.blobs.len(), 1);
                    assert!(s.ws.blobs.contains_key(&node.image));
                }
            });
        }
    }

    #[gpui::test]
    fn image_replacement_skips_a_deleted_row(cx: &mut TestAppContext) {
        let (session, _, _, row) = replace_while(cx, "delete");
        session.read_with(cx, |s, _| {
            assert!(s.ws.tree.record(row).is_none());
            assert!(s.ws.blobs.is_empty());
        });
    }

    #[gpui::test]
    fn image_replacement_rejects_a_changed_target_before_storage(cx: &mut TestAppContext) {
        let mut unexpected = Vec::new();
        for action in ["trash", "mirror", "workspace", "kind", "newer"] {
            let (session, a, b, _) = replace_while(cx, action);
            session.read_with(cx, |s, _| {
                let tree = &s.ws.tree;
                let first = &tree.node(a).image;
                let second = &tree.node(b).image;
                let expected = if action == "newer" { "newer.svg" } else { "old.svg" };
                if first != expected || second != "old.svg" || !s.ws.blobs.is_empty() {
                    unexpected.push((action, first.clone(), second.clone(), s.ws.blobs.len()));
                }
            });
        }
        assert!(unexpected.is_empty(), "{unexpected:?}");
    }

    #[gpui::test]
    fn image_replacement_preserves_a_new_caption_through_one_undo(cx: &mut TestAppContext) {
        let (session, a, b, row) = replace_while(cx, "caption");
        session.update(cx, |s, cx| {
            let tree = &s.ws.tree;
            assert_eq!(tree.source(row), a);
            assert_eq!(tree.node(a).text, "新标题");
            assert_eq!(s.ws.blobs.len(), 1);
            assert!(s.ws.blobs.contains_key(&tree.node(a).image));
            assert_eq!(tree.node(b).image, "old.svg");
            assert!(s.undo(cx).is_some());
            assert_eq!(s.ws.tree.content(row).image, "old.svg");
            assert_eq!(s.ws.tree.content(row).text, "新标题");
        });
    }

    #[gpui::test]
    fn image_replacement_checks_the_exact_projection_before_refresh(cx: &mut TestAppContext) {
        use flowie_core::tree::virtual_id;

        cx.update(|cx| cx.set_global(MemoryImages));
        for keep in [true, false] {
            let mut tree = Tree::new();
            let folder = tree.create_at(ROOT, 0, "文件夹");
            let child = tree.create_at(folder, 0, "图");
            let mut image = tree.node(child).clone();
            image.kind = BlockKind::Image;
            image.image = "old.svg".into();
            tree.put(image);
            let first = tree.create_mirror(folder, ROOT, 1).unwrap();
            let second = tree.create_mirror(folder, ROOT, 2).unwrap();
            let row = virtual_id(first, child);
            let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
            let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
            let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
            page.update_in(cx, |p, window, cx| {
                let cap = p.image_capsule(row, cx).unwrap();
                p.set_block_only(Some(BlockSel { anchor: row, head: row }), cx);
                p.open_capsule_menu(cap, point(px(10.), px(10.)), cx);
                p.pick_capsule_menu(CapsuleAction::ReplaceImage, window, cx);
                session.update(cx, |s, _| {
                    // The page has not received the change yet. Even a stale projection
                    // still resolves to a real, reachable image in the source folder.
                    s.ws.tree.trash(if keep { second } else { first });
                    assert!(s.ws.tree.contains(row));
                    assert_eq!(s.ws.tree.source(row), child);
                });
                assert!(p.model.row_index(row).is_some());
            });
            cx.run_until_parked();
            session.read_with(cx, |s, _| {
                assert_eq!(s.ws.blobs.len(), usize::from(keep));
                assert_eq!(s.ws.tree.node(child).image != "old.svg", keep);
            });
        }
    }
}
