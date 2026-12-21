//! In-page filtering lives in the header. It uses the same query language as the
//! outline, but never navigates away or records a history item per keystroke.
use crate::{
    State,
    chrome::{Metrics, action, control},
    overlays::Panel,
    styles::{Palette, font, icon},
};
use flowie_doc::api::FocusView;
use rune::{Align, El, EnterKeyHint, InputMode, Key, KeyEvent, TextEdit, TextHighlight, Tx, row, text, text_input};

const FIELD: &str = "find-query";

pub(crate) struct Find {
    pub(crate) input: TextEdit,
    old: String,
    scroll: f32,
    caret: Option<FocusView>,
    note: bool,
}

impl State {
    pub(crate) fn find_here(&mut self, tx: &mut Tx) {
        tx.instant();
        if self.trash {
            self.open(Panel::Search, tx);
            return;
        }
        if self.find.is_none() {
            let mut input = TextEdit::new(&self.filter);
            input.set_selection(0, input.text.len());
            let start =
                Find { input, old: self.filter.clone(), scroll: self.page_scroll, caret: self.current_focus(), note: self.note_mode };
            self.settle();
            self.drawer = false;
            self.selected.clear();
            self.toast = None;
            self.find = Some(start);
        }
        tx.focus(FIELD, false);
    }

    fn update_find(&mut self, tx: &mut Tx) {
        tx.instant();
        let Some(search) = self.find.as_ref() else { return };
        let input = &search.input;
        if input.is_composing() || input.text.trim() == self.filter {
            return;
        }
        self.filter = input.text.trim().to_owned();
        self.refresh(false);
        self.page_scroll = 0.;
        tx.scroll_to_instant("page-scroll", 0., 0.);
    }

    pub(crate) fn cancel_find(&mut self, tx: &mut Tx) {
        tx.instant();
        let Some(f) = self.find.take() else { return };
        self.filter = f.old;
        self.refresh(false);
        self.page_scroll = f.scroll;
        tx.blur();
        tx.scroll_to_instant("page-scroll", 0., f.scroll);
        if let Some(at) = f.caret {
            self.focus(&at.id, f.note, Some((at.start, at.end)), tx);
        }
    }

    fn keep_filter(&mut self, tx: &mut Tx) {
        if self.find.as_ref().is_none_or(|f| f.input.is_composing()) {
            return;
        }
        self.update_find(tx);
        let Some(f) = self.find.take() else { return };
        let query = std::mem::replace(&mut self.filter, f.old);
        self.page_scroll = f.scroll;
        self.apply_filter(query, tx);
    }

    pub(crate) fn find_key(&mut self, e: &KeyEvent, tx: &mut Tx) -> bool {
        if self.find.as_ref().is_none_or(|f| f.input.is_composing()) {
            return false;
        }
        match e.key {
            Key::Escape => self.cancel_find(tx),
            Key::Command('f') => {
                if let Some(f) = &mut self.find {
                    f.input.set_selection(0, f.input.text.len())
                }
                tx.focus(FIELD, false);
            }
            Key::Command('k') => {
                self.cancel_find(tx);
                self.open(if e.mods.shift { Panel::Commands } else { Panel::Search }, tx)
            }
            Key::Enter => self.keep_filter(tx),
            _ => return false,
        }
        true
    }
}

pub(crate) fn bar(s: &State, f: &Find, p: Palette, m: Metrics) -> El {
    let name = s.tr("Find on this page", "在当前页查找");
    let query = text_input(&f.input, font(15., 450.))
        .key(FIELD)
        .role("searchbox")
        .label(name)
        .autofocus()
        .single_line()
        .input_mode(InputMode::Search)
        .enter_key_hint(EnterKeyHint::Done)
        .placeholder(name, p.muted)
        .color(p.text)
        .caret(p.accent, p.tint)
        .grow(1.)
        .shrink()
        .min_w(0.)
        .h(39.)
        .align_y(Align::Center)
        .on_edit_opt(|s: &mut State| s.find.as_mut().map(|f| &mut f.input))
        .on_input_change(State::update_find)
        .on_submit(State::keep_filter);
    let mut group = row()
        .w_full()
        .max_w(m.reading)
        .center_y()
        .gap(8.)
        .radius(11.)
        .border(1., p.accent.alpha(0.40))
        .fill(p.paper)
        .pl(13.)
        .pr(2.)
        .child(icon("list-filter", 17., p.accent))
        .child(query);
    if m.width >= 450. && !s.filter.is_empty() {
        let n = s.rows.len();
        let count = if s.prefs.zh { format!("显示 {n} 行") } else { format!("{n} visible") };
        group = group.child(text(count).role("status").font(font(13., 450.)).color(p.muted));
    }
    let apply = s.tr("Apply", "筛选");
    let height = if m.touch { 44. } else { 34. };
    group = group
        .child(
            action(row().key("find-apply").min_w(44.).h(height).center().px(5.).radius(8.), apply, p)
                .child(text(apply).font(font(14., 560.)).color(p.accent))
                .on_press(State::keep_filter),
        )
        .child(control("find-cancel", s.tr("Cancel", "取消"), "x", p, m.touch).on_press(State::cancel_find));
    row().key("find-header").w_full().h(if m.touch { 52. } else { 56. }).px(m.gutter).center().child(group)
}

/// Match presentation uses the raw UTF-8 offsets of the input. Predicate-only
/// queries still filter the outline, without painting pieces of their syntax.
pub(crate) fn emphasize(mut field: El, raw: &str, query: &str, p: Palette) -> El {
    let folded = raw.to_ascii_lowercase();
    let mut left = 30;
    for word in query.split_whitespace().take(8) {
        let word = word.trim_matches('"');
        if word.is_empty() || word.starts_with('-') || word.contains(':') {
            continue;
        }
        for (at, part) in folded.match_indices(&word.to_ascii_lowercase()) {
            field = field.text_highlight(TextHighlight::new(at..at + part.len(), p.accent.alpha(0.18)).radius(3.));
            left -= 1;
            if left == 0 {
                return field;
            }
        }
    }
    field
}
