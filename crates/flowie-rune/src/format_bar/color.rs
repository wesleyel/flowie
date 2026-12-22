//! Colour the current text selection, a field at the caret, or selected subtree
//! roots. Colours are authored markup, separate from highlighting and the UI theme.
use std::{collections::HashSet, ops::Range};

use flowie_core::{
    BlockKind, ROOT,
    markup::{self, SpanKind},
};
use flowie_editor::rich_edit::normalize_color_range;
use rune::{Cursor, El, TextEdit, Tx, col, el, row};

use crate::{
    State,
    overlays::Action,
    styles::{Palette, icon},
};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ColorCommand {
    Cycle,
    Set(Option<u8>),
}

impl ColorCommand {
    pub const ALL: [Self; 9] = [
        Self::Cycle,
        Self::Set(Some(0)),
        Self::Set(Some(1)),
        Self::Set(Some(2)),
        Self::Set(Some(3)),
        Self::Set(Some(4)),
        Self::Set(Some(5)),
        Self::Set(Some(6)),
        Self::Set(None),
    ];

    pub const fn info(self) -> (&'static str, &'static str, &'static str, &'static str) {
        match self {
            Self::Cycle => ("color-cycle", "palette", "Next text color", "下一种文字颜色"),
            Self::Set(None) => ("color-none", "eraser", "Remove text color", "清除文字颜色"),
            Self::Set(Some(0)) => ("color-red", "circle", "Red text", "红色文字"),
            Self::Set(Some(1)) => ("color-orange", "circle", "Orange text", "橙色文字"),
            Self::Set(Some(2)) => ("color-yellow", "circle", "Yellow text", "黄色文字"),
            Self::Set(Some(3)) => ("color-green", "circle", "Green text", "绿色文字"),
            Self::Set(Some(4)) => ("color-blue", "circle", "Blue text", "蓝色文字"),
            Self::Set(Some(5)) => ("color-purple", "circle", "Purple text", "紫色文字"),
            Self::Set(Some(_)) => ("color-gray", "circle", "Gray text", "灰色文字"),
        }
    }

    fn pick(self, colors: &Colors) -> Option<u8> {
        match self {
            Self::Cycle => markup::next_color(colors.first.flatten()),
            Self::Set(c) if colors.uniform() == Some(c) => None,
            Self::Set(c) => c,
        }
    }
}

#[derive(Default)]
pub(super) struct Colors {
    first: Option<Option<u8>>,
    mixed: bool,
}

impl Colors {
    fn add(&mut self, raw: &str, range: Range<usize>) {
        for color in markup::colors_in(raw, range) {
            self.mixed |= *self.first.get_or_insert(color) != color;
        }
    }

    pub fn uniform(&self) -> Option<Option<u8>> {
        self.first.filter(|_| !self.mixed)
    }

    pub fn for_field(edit: &TextEdit) -> Self {
        let mut colors = Self::default();
        colors.add(&edit.text, target_range(edit));
        colors
    }
}

fn target_range(edit: &TextEdit) -> Range<usize> {
    let (a, b) = edit.range();
    let raw = &edit.text;
    if a == b {
        return 0..raw.len();
    }
    let mut range = normalize_color_range(raw, a..b);
    // Code and external link labels are indivisible runs in recolor(). If a
    // user selects a few letters, put colour outside the whole capsule so
    // neither the URL nor the visible code acquires literal colour syntax.
    if raw.contains(['[', '`', '\\']) {
        for span in markup::parse_markup(raw).spans {
            let inner = match &span.kind {
                SpanKind::Link { label, .. } => label.clone(),
                SpanKind::Code | SpanKind::Escape => span.open.end..span.close.as_ref().map_or(span.range.end, |c| c.start),
                _ => continue,
            };
            if range.start < inner.end && inner.start < range.end {
                range.start = range.start.min(span.range.start);
                range.end = range.end.max(span.range.end);
            }
        }
    }
    range
}

pub(super) fn button(s: &State, command: ColorCommand, current: Option<Option<u8>>, p: Palette, prefix: &str) -> El {
    let (id, glyph, en, zh) = command.info();
    let title = s.tr(en, zh);
    let active = matches!(command, ColorCommand::Set(Some(c)) if current == Some(Some(c)));
    let face = match command {
        ColorCommand::Set(Some(c)) => {
            let dot = el().size(14., 14.).radius(7.).center().fill(crate::markup::ink(p, c));
            if active { dot.child(icon("check", 11., p.paper)) } else { dot }
        }
        ColorCommand::Cycle => icon(glyph, 16., current.flatten().map_or(p.text, |c| crate::markup::ink(p, c))),
        ColorCommand::Set(None) => icon(glyph, 16., p.muted),
    };
    let shortcut = Action::TextColor(command).shortcut(s);
    let mut button = el()
        .key(format!("{prefix}-{id}"))
        .role("button")
        .label(title)
        .help(if shortcut.is_empty() { title.to_owned() } else { format!("{title}   {shortcut}") })
        .center()
        .radius(crate::styles::CONTROL_RADIUS)
        .checked(active)
        .cursor(Cursor::Pointer)
        .hover_fill(p.hover)
        .press_fill(p.selected)
        .child(face);
    if !shortcut.is_empty() {
        button = button.shortcut_hint(shortcut);
    }
    button
}

pub(crate) fn row_colors(s: &State, p: Palette, narrow: bool, roots: &[String]) -> El {
    let current = match roots {
        [id] if s.editing.as_ref() == Some(id) => {
            s.field_key.as_ref().and_then(|key| s.fields.get(key)).and_then(|edit| Colors::for_field(edit).uniform())
        }
        [id] => s.raw(id, false).and_then(|raw| {
            let mut colors = Colors::default();
            colors.add(raw, 0..raw.len());
            colors.uniform()
        }),
        _ => None,
    };
    let mut panel = col().key("row-colors").w_full().role("group").label(s.tr("Text color", "文字颜色"));
    for group in ColorCommand::ALL.chunks(if narrow { 5 } else { 9 }) {
        let mut line = row().w_full().center_y();
        for &command in group {
            let control = button(s, command, current, p, "row")
                .h(if narrow { 46. } else { 34. })
                .w(0.)
                .grow(1.)
                .min_w(0.)
                .on_press(move |s: &mut State, tx: &mut Tx| Action::TextColor(command).run(s, tx));
            line = line.child(control);
        }
        panel = panel.child(line);
    }
    panel
}

impl State {
    fn color_field(&self, roots: Option<&[String]>) -> bool {
        self.editing.as_ref().is_some_and(|id| roots.is_none_or(|ids| ids.len() == 1 && &ids[0] == id))
    }

    pub(crate) fn can_color_text(&self, roots: Option<&[String]>) -> bool {
        if self.blocked || self.trash || self.math.is_some() || self.fields.values().any(|e| e.is_composing() || e.has_extra_carets()) {
            return false;
        }
        if self.color_field(roots) {
            return self.field_key.as_ref().and_then(|key| self.fields.get(key)).is_some_and(|edit| {
                !crate::markup::link_source(edit)
                    && self
                        .editing
                        .as_ref()
                        .and_then(|id| id.parse().ok())
                        .is_some_and(|id| self.doc.ws.tree.contains(id) && (self.note_mode || self.doc.ws.tree.kind(id) != BlockKind::Code))
            });
        }
        let eligible = |id: &String| self.row_by_id.get(id).is_some_and(|&i| self.rows[i].kind != "code");
        match roots {
            Some(ids) => ids.iter().any(eligible),
            None => self.selected.iter().any(eligible),
        }
    }

    pub(crate) fn color_text(&mut self, command: ColorCommand, roots: Option<&[String]>, tx: &mut Tx) {
        if matches!(command, ColorCommand::Set(Some(c)) if c as usize >= markup::COLORS.len()) || !self.can_color_text(roots) {
            return;
        }
        if !self.color_field(roots) {
            self.color_rows(command, roots, tx);
            return;
        }
        let Some(id) = self.editing.clone() else { return };
        let Some(edit) = self.field_key.as_ref().and_then(|key| self.fields.get_mut(key)) else { return };
        let range = target_range(edit);
        let mut colors = Colors::default();
        colors.add(&edit.text, range.clone());
        if colors.first.is_none() {
            return;
        }
        let changed = markup::recolor(&edit.text, range, command.pick(&colors));
        if changed.text == edit.text {
            return;
        }
        let caret = edit.anchor == edit.focus;
        let reversed = edit.focus < edit.anchor;
        let range = if caret {
            let at = changed.map(edit.focus);
            at..at
        } else {
            changed.range
        };
        edit.replace_text(changed.text);
        if reversed {
            edit.set_selection(range.end, range.start);
        } else {
            edit.set_selection(range.start, range.end);
        }
        self.isolated_field_change(&id, self.note_mode);
        self.slash = None;
        if caret && !self.note_mode && self.root.as_ref() != Some(&id) {
            self.select(&id, false, tx);
        } else {
            self.restore_focus(tx);
        }
    }

    fn color_rows(&mut self, command: ColorCommand, roots: Option<&[String]>, tx: &mut Tx) {
        // Use the current projection's subtree ends. A two-row selection in
        // a large document must not require flattening the whole tree again.
        let index = |id: &String| self.row_by_id.get(id).copied();
        let mut rows: Vec<_> = match roots {
            Some(ids) => ids.iter().filter_map(index).collect(),
            None => self.selected.iter().filter_map(index).collect(),
        };
        rows.sort_unstable();
        let mut seen = HashSet::new();
        let mut ids = Vec::new();
        let mut colors = Colors::default();
        let mut next = 0;
        let tree = &self.doc.ws.tree;
        for i in rows {
            if i < next {
                continue;
            }
            next = self.branches[i].end;
            let id = self.rows[i].node;
            if !tree.contains(id) {
                continue;
            }
            let source = tree.source(id);
            if source == ROOT || !seen.insert(source) || tree.kind(source) == BlockKind::Code {
                continue;
            }
            let raw = &tree.node(source).text;
            colors.add(raw, 0..raw.len());
            ids.push(source);
        }
        if colors.first.is_none() {
            return;
        }
        let color = command.pick(&colors);
        let ws = &mut self.doc.ws;
        let mut changed = false;
        for id in ids {
            let raw = &ws.tree.node(id).text;
            let updated = markup::recolor(raw, 0..raw.len(), color);
            if updated.text != *raw {
                ws.tree.set_text(id, &updated.text);
                changed = true;
            }
        }
        if changed {
            ws.commit_with_imports(None, None, None);
            self.finish_edit(Ok(Default::default()), tx);
        }
    }
}
