//! Inline markup for Rune text fields. The editor and undo journal
//! always retain the original UTF-8. Only the presentation hides delimiters.
use std::{cell::OnceCell, ops::Range, rc::Rc};

use flowie_core::{
    NodeId,
    markup::{self, Kind},
};
use flowie_doc::links::NodeLink;
use rune::{Color, El, Link, LinkPaint, Mods, Span, TextDecoration, TextEdit, Tx};

use crate::{State, styles::Palette};

mod folds;
pub(crate) use folds::{Folds, link_edit, link_source};

#[derive(Debug, PartialEq)]
enum Destination {
    Page(NodeId),
    Node(NodeLink),
    Filter(String),
    Web(String),
}

fn destination(url: &str) -> Option<Destination> {
    if let Some(id) = markup::internal_link_id(url) {
        return Some(Destination::Page(id.parse().ok()?));
    }
    if let Some(link) = NodeLink::parse(url) {
        return Some(Destination::Node(link));
    }
    // Only show the web affordance for absolute browser addresses. Rune's URL
    // opener additionally validates the authority, port and percent escapes.
    let (scheme, rest) = url.split_once("://")?;
    if !(scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http")) {
        return None;
    }
    let host = rest.split(['/', '?', '#']).next()?;
    if host.is_empty()
        || host.contains('@')
        || url.len() > 8192
        || url.chars().any(|c| c.is_whitespace() || c.is_control() || matches!(c, '\\' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'))
    {
        return None;
    }
    Some(Destination::Web(url.to_owned()))
}

impl Destination {
    fn activate(&self, s: &mut State, tx: &mut Tx) {
        if s.blocked || s.overlay.visible() || s.trash {
            return;
        }
        match self {
            Self::Page(id) => s.follow_internal(*id, tx),
            Self::Node(link) => s.follow_link(*link, tx),
            Self::Filter(query) => s.apply_filter(query.clone(), tx),
            Self::Web(url) => {
                let failed = s.tr("Couldn’t open the link", "无法打开链接");
                let result = tx.open_url_redacted_then(url, move |s: &mut State, result, _| {
                    if result.is_err() {
                        s.hint(failed);
                    }
                });
                if result.is_err() {
                    s.hint(failed);
                }
            }
        }
    }
}

#[derive(Default)]
struct Inline {
    hidden: Vec<Range<usize>>,
    aliases: Vec<(Range<usize>, String)>,
    dates: Vec<Range<usize>>,
    spans: Vec<Span>,
    lines: Vec<TextDecoration>,
    // Input styling uses authored offsets. Explicit Link boxes are attached
    // to the shaped display string after Rune has concealed the markers.
    links: Vec<(Range<usize>, Destination)>,
    // Rune link index and the original tag, even when two names are equal.
    tags: Vec<(usize, Range<usize>)>,
}

// Keep the reading palette stable when the user changes the control accent.
// A warm swatch, for instance, should never make a link look overdue.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Token {
    Tag,
    Reference,
    Date,
    Overdue,
    Done,
}

impl Token {
    fn date(day: &str, today: &str, completed: bool) -> Self {
        // Flowie's parser has already validated a zero-padded Gregorian date.
        if completed {
            Self::Done
        } else if day < today {
            Self::Overdue
        } else {
            Self::Date
        }
    }

    fn colors(self, p: Palette) -> (Color, Color) {
        let pair = |day, night| Color::srgb(if p.dark { night } else { day });
        match self {
            Self::Tag => (pair(0x4b5661, 0xc2cbd6), pair(0xeff1f3, 0x303943)),
            Self::Reference => (pair(0x086a5e, 0x78d9c0), pair(0xe7f4f0, 0x1c3938)),
            Self::Date => (pair(0x984b18, 0xf2b87e), pair(0xfff1e0, 0x402f24)),
            Self::Overdue => (p.danger, pair(0xfdebee, 0x452932)),
            Self::Done => (p.muted, pair(0xf3f5f7, 0x262f3a)),
        }
    }

    fn chip(self, span: Span, p: Palette) -> Span {
        let (fg, bg) = self.colors(p);
        span.weight(if self == Self::Done { 430. } else { 500. }).color(fg).bg(bg, 2.5)
    }
}

pub(crate) fn ink(p: Palette, index: u8) -> Color {
    let light = [0xb83140, 0xa74e18, 0x89610f, 0x08765a, 0x2964ce, 0x7852b8, 0x63666c];
    let dark = [0xff9195, 0xfeb983, 0xf0d177, 0x6fdcc7, 0x8db9ff, 0xc7adff, 0xb5b7c0];
    let colours = if p.dark { dark } else { light };
    colours.get(index as usize).copied().map(Color::srgb).unwrap_or(p.text)
}

fn parse(raw: &str, p: Palette, completed: bool) -> Inline {
    parse_runs(raw, p, completed, None, None)
}

// An editor receives link boxes in display bytes. Static text (with zero
// or more vector equations) remaps authored link bytes through concealment.
fn parse_runs(raw: &str, p: Palette, completed: bool, static_boxes: Option<&[Range<usize>]>, selection: Option<(usize, usize)>) -> Inline {
    let equations = static_boxes.unwrap_or_default();
    let mut styled = Inline::default();
    if raw.is_empty() {
        return styled;
    }
    if completed {
        styled.lines.push(TextDecoration::strikethrough(0..raw.len()).color(p.faint).thickness(1.));
    }
    // Avoid allocating the parser's one-run Vec for ordinary outline text.
    // Every outlinemd token contains a syntax byte, including ISO dates (-)
    // and bare web URLs (/). The completion stroke still covers plain rows.
    if !raw.bytes().any(|b| matches!(b, b'\\' | b'`' | b'[' | b'*' | b'_' | b'~' | b'=' | b'{' | b'$' | b'#' | b'@' | b'-' | b'/')) {
        return styled;
    }
    let mut hidden_bytes = 0;
    // Most lines contain no dates. Read the local day at most once per line.
    let today = OnceCell::new();
    let parsed = markup::parse_markup(raw);
    let folds = Folds::from_spans(&parsed.spans, selection);
    let mut markers = folds.hidden.into_iter().peekable();
    styled.aliases = folds.aliases.into_iter().map(|(range, label)| (range, raw[label].to_owned())).collect();
    for run in parsed.runs {
        let mut range = run.range;
        if run.kind == Kind::Marker {
            if let Some(marker) = markers.next_if(|m| m == &range) {
                hidden_bytes += range.len();
                styled.hidden.push(marker);
            }
            continue;
        }
        // A preview replaces the entire authored range with a vector child.
        // If layout rejected a formula, keep its readable source in the row.
        if let Kind::Math { source, .. } = &run.kind {
            // An inline pill only survives when its entire source range maps
            // to uninterrupted bytes. Unsupported formulas stay editable.
            if selection.is_some() {
                continue;
            }
            if equations.contains(&range) {
                styled.hidden.push(range);
                continue;
            }
            if equations.is_empty() {
                hidden_bytes += range.len() - source.len();
                styled.hidden.push(range.start..source.start);
                styled.hidden.push(source.end..range.end);
                range = source.clone();
            }
        }
        if range.is_empty() {
            continue;
        }
        let token = &raw[range.clone()];
        let mut span = Span::new(range.start, range.end);
        let mut action = None;
        match &run.kind {
            Kind::Code => span = span.mono().bg(p.hover, 2.),
            Kind::Math { .. } => span = span.italic(),
            Kind::Tag | Kind::Mention | Kind::Date => {
                if run.kind == Kind::Tag {
                    let index = if selection.is_some() { styled.tags.len() } else { styled.links.len() };
                    styled.tags.push((index, range.clone()));
                }
                let (query, tone) = match run.kind {
                    Kind::Date => {
                        let local = today.get_or_init(|| chrono::Local::now().date_naive().to_string());
                        // Rune's inline icons only work on static text. Keep
                        // the editor hit map and clipboard free of extra glyphs.
                        styled.dates.push(range.clone());
                        (format!("date:{token}"), Token::date(token, local, completed))
                    }
                    _ if completed => (token.to_owned(), Token::Done),
                    Kind::Mention => (token.to_owned(), Token::Reference),
                    _ => (token.to_owned(), Token::Tag),
                };
                action = Some(Destination::Filter(query));
                span = tone.chip(span, p);
            }
            Kind::Link { url } => {
                action = destination(url);
                let reference = if completed { Token::Done } else { Token::Reference };
                match &action {
                    Some(Destination::Page(_) | Destination::Node(_)) => span = reference.chip(span, p),
                    Some(Destination::Web(_)) => {
                        let (ink, _) = reference.colors(p);
                        span = span.color(ink).underline(ink.alpha(if completed { 0.32 } else { 0.58 }));
                    }
                    _ => {}
                }
            }
            Kind::Text | Kind::Marker => {}
        }
        if selection.is_none()
            && let Some(target) = action
        {
            let shift = if static_boxes.is_some() { 0 } else { hidden_bytes };
            styled.links.push(((range.start - shift)..(range.end - shift), target));
        }
        if run.bold {
            span = span.weight(650.);
        }
        if run.italic {
            span = span.italic();
        }
        if run.highlight {
            let mark = if p.dark { Color::srgb(0xf5be49).alpha(0.23) } else { Color::srgb(0xffecad) };
            span = span.bg(mark, 1.);
        }
        if let Some(color) = run.color {
            span = span.color(ink(p, color));
        }
        if run.strike && !completed {
            styled.lines.push(TextDecoration::strikethrough(range).color(p.muted).thickness(1.));
        }
        if completed {
            span.color = None;
        }
        if span.weight.is_some() || span.mono || span.italic || span.bg.is_some() || span.color.is_some() || span.underline.is_some() {
            styled.spans.push(span);
        }
    }
    styled
}

/// Apply last, after setting the field's font, colour, wrapping and edit lens.
/// Native text input keeps caret hit testing in model bytes, including CJK and IME.
pub(crate) fn decorate(s: &State, base: El, raw: &str, p: Palette, completed: bool) -> El {
    if s.reading_mode {
        return apply(s, base, parse_runs(raw, p, completed, Some(&[]), None), p, completed, false);
    }
    apply(s, base, parse(raw, p, completed), p, completed, true)
}

pub(crate) fn live(s: &State, base: El, edit: &TextEdit, p: Palette, completed: bool) -> El {
    let mut styles = parse_runs(&edit.text, p, completed, None, Some(edit.range()));
    let tags = std::mem::take(&mut styles.tags);
    if tags.is_empty() || edit.is_composing() || edit.has_extra_carets() {
        return apply(s, base, styles, p, completed, false);
    }
    // Explicit link boxes on a live input use displayed bytes. Rune keeps
    // formula pills in model space and projects concealed markers and aliases.
    let transforms: Vec<_> =
        styles.hidden.iter().map(|r| (r.clone(), 0)).chain(styles.aliases.iter().map(|(r, label)| (r.clone(), label.len()))).collect();
    let map = rune::DisplayMap::from_replacements(edit.text.len(), &transforms);
    let mut input = apply(s, base, styles, p, completed, false);
    let Some(key) = input.key_ref().map(str::to_owned) else { return input };
    // No on_link handler here. Primary clicks and drags still edit text.
    for (index, range) in &tags {
        let display = map.model_to_display(range.start)..map.model_to_display(range.end);
        input = input.link(Link::new(display, format!("{key}-tag-{index}")));
    }
    secondary(input, &key, tags)
}

/// Keep normal presses, selection drags and IME confirmation in Rune. An
/// explicit edit gesture addresses the glyph, including its trailing half.
pub(crate) fn inline_gesture(base: El, id: Rc<str>, note: bool, live: bool) -> El {
    base.on_input_press(move |s: &mut State, press, tx| {
        if !(press.mods() == Mods::ALT || live && press.touch() && press.mods().is_empty()) {
            return false;
        }
        let Some(at) = press.glyph_offset() else { return false };
        crate::overlays::tag::open(s, &id, note, Some((at, press.point())), tx) || s.edit_link(&id, note, Some(at), tx)
    })
}

/// Static rich text preserves the authored source for accessibility and copy.
/// The returned ranges map a click between equations back to the editor.
pub(crate) fn with_equations(
    s: &State,
    base: El,
    raw: &str,
    p: Palette,
    completed: bool,
    equations: &[Range<usize>],
) -> (El, Vec<Range<usize>>) {
    debug_assert!(!equations.is_empty());
    let styled = parse_runs(raw, p, completed, Some(equations), None);
    let hidden = styled.hidden.clone();
    (apply(s, base, styled, p, completed, false), hidden)
}

fn apply(s: &State, mut base: El, styles: Inline, p: Palette, completed: bool, field: bool) -> El {
    let Inline { hidden, aliases, dates, spans, lines, links, tags } = styles;
    let concealed = field && !hidden.is_empty();
    if completed {
        base = base.color(p.muted);
    }
    if !hidden.is_empty() {
        base = base.conceal(hidden);
    }
    if !aliases.is_empty() {
        base = base.replace_ranges(aliases);
    }
    if !spans.is_empty() {
        base = base.spans(spans).span_radius(5.);
    }
    if !dates.is_empty() && !s.narrow.get() {
        base = base.no_wrap_ranges(dates);
    }
    if !lines.is_empty() {
        base = base.text_decorations(lines);
    }
    if links.is_empty() && !concealed {
        return base;
    }

    let key = base.key_ref().unwrap_or("inline").to_owned();
    if !links.is_empty() {
        base = attach_links(s, base, links, &key, p);
        if !tags.is_empty() {
            base = secondary(base, &key, tags);
        }
    }
    if !field {
        return base;
    }
    // Focus activates on pointer-down. Preserve the displayed glyph positions
    // until release for both link activation and drag selection across markup.
    base.on_pressing_change(move |s: &mut State, held, _| {
        if held {
            s.pressed_markup = Some(key.clone());
        } else if s.pressed_markup.as_deref() == Some(&key) {
            s.pressed_markup = None;
        }
    })
}

fn secondary(base: El, key: &str, tags: Vec<(usize, Range<usize>)>) -> El {
    let Some(("edit" | "note", id)) = key.split_once('-') else { return base };
    let note = key.starts_with("note-");
    let id = id.to_owned();
    base.on_link_secondary(move |s: &mut State, link, point, tx| {
        if s.overlay.visible() || !s.navigation_ready() {
            return;
        }
        if s.selected.is_empty()
            && let Some(index) = link.rsplit_once('-').and_then(|(_, i)| i.parse::<usize>().ok())
            && let Some((_, range)) = tags.iter().find(|(n, _)| *n == index)
            && crate::overlays::tag::open(s, &id, note, Some((range.start, point)), tx)
        {
            return;
        }
        // A mixed line also has ordinary links. Preserve its row menu and
        // any active multi-row selection away from a tag.
        if s.row_by_id.contains_key(&id) {
            s.open(crate::overlays::Panel::Row(id.clone()), tx);
        }
    })
}

fn attach_links(s: &State, mut base: El, links: Vec<(Range<usize>, Destination)>, key: &str, p: Palette) -> El {
    let hover = LinkPaint::new().bg(p.tint).underline(p.accent);
    let mut destinations = Vec::with_capacity(links.len());
    for (range, target) in links {
        // Opaque activation IDs keep potentially private URLs out of event logs.
        let id = format!("{key}-link-{}", destinations.len());
        let link = Link::new(range, id).hover(hover).pressed(LinkPaint::new().bg(p.selected).color(p.text));
        let link = match &target {
            Destination::Page(_) | Destination::Node(_) => link.help(s.tr("Open page", "打开页面")),
            Destination::Filter(query) if query.starts_with("date:") => {
                link.role("button").help(format!("{} · {}", s.tr("Filter by date", "按日期筛选"), &query[5..]))
            }
            Destination::Filter(query) => link.role("button").help(format!("{} · {query}", s.tr("Filter this page", "在当前页筛选"))),
            Destination::Web(url) => {
                let host = url.split_once("://").map_or("", |(_, rest)| rest.split(['/', '?', '#']).next().unwrap_or(""));
                link.href(url).help(host)
            }
        };
        base = base.link(link);
        destinations.push(target);
    }
    base.on_link(move |s: &mut State, id, tx| {
        if let Some(index) = id.rsplit_once('-').and_then(|(_, i)| i.parse::<usize>().ok())
            && let Some(target) = destinations.get(index)
        {
            target.activate(s, tx);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rune::{Cx, Env, Runtime, TextEdit, TextStyle, col, text_input};

    // Read a real Rune caret in the concealed, unfocused field. Discard the
    // probe before clicking so native focus must recover the byte from x/y.
    fn visible_point(rt: &mut Runtime<State>, id: &str, note: bool, at: usize) -> (f32, f32) {
        let key = crate::edit::field(id, note);
        rt.update(|s, _| s.bind_field(id, note).unwrap().set_caret(at));
        crate::tests::frame(rt);
        let [x, y, w, h] = rt.input_caret(&key).unwrap();
        let point = (x + w * 0.5, y + h * 0.5);
        rt.update(|s, _| s.fields.clear());
        crate::tests::frame(rt);
        assert_eq!(rt.text_offset_at(&key, point.0, point.1), Some(at), "caret and hit test disagree");
        point
    }

    fn field_window(raw: &str, note: bool, width: f32) -> (Runtime<State>, String) {
        let mut s = crate::tests::empty();
        s.prefs.sidebar = false;
        s.doc.import_text("- Paragraph", None).unwrap();
        s.refresh(true);
        let id = s.rows[0].id.clone();
        if note {
            s.doc.set_note(&id, raw).unwrap();
        } else {
            s.doc.set_text(&id, raw).unwrap();
        }
        s.refresh(true);
        (crate::tests::window(s, (width, 700.)), id)
    }

    #[test]
    fn pressing_after_hidden_links_and_emoji_edits_the_authored_byte_on_wrapped_lines() {
        let raw = "前缀 **粗体** e\u{301} 👩‍💻 [参考文档](https://example.org/a/long/path) *斜体* 普通文字继续换行测试😀 最后几字";
        let face = raw.find('😀').unwrap();
        let tail = raw.find("后几字").unwrap();
        for (note, width, at) in [(false, 1120., face), (false, 1120., face + '😀'.len_utf8()), (false, 320., tail), (true, 320., tail)] {
            let (mut rt, id) = field_window(raw, note, width);
            let key = crate::edit::field(&id, note);
            let (x, y) = visible_point(&mut rt, &id, note, at);
            if width < 400. {
                assert!(rt.text_line(&key, at).unwrap().prev.is_some(), "expected a soft wrap");
            }
            rt.pointer_move(x, y);
            rt.pointer_down(x, y);
            crate::tests::frame(&mut rt);
            rt.pointer_up(x, y);
            crate::tests::frame(&mut rt);
            assert_eq!(rt.state.fields[&key].range(), (at, at));
            let [cx, cy, w, h] = rt.input_caret(&key).unwrap();
            assert!((cx + w * 0.5 - x).abs() <= 1. && (cy + h * 0.5 - y).abs() <= 1., "focus moved the text");
            assert_eq!(rt.text_offset_at(&key, x, y), Some(at), "release exposed hidden markup");
            let focus = rt.state.current_focus().unwrap();
            let column = raw[..at].encode_utf16().count() as u32;
            assert_eq!((focus.start, focus.end), (column, column));
            assert!(rt.state.pressed_markup.is_none());
            crate::tests::commit(&mut rt, "字");
            let mut expected = raw.to_owned();
            expected.insert(at, '字');
            assert_eq!(rt.state.raw(&id, note), Some(expected.as_str()));
        }
    }

    #[test]
    fn dragging_over_hidden_bold_without_a_link_keeps_both_visual_endpoints() {
        let raw = "起点 **加粗部分** 和 *斜体* 😀 后面终点";
        let (mut rt, id) = field_window(raw, false, 1080.);
        let key = crate::edit::field(&id, false);
        let (a, b) = (raw.find('点').unwrap(), raw.find("面终").unwrap());
        let start = visible_point(&mut rt, &id, false, a);
        let end = visible_point(&mut rt, &id, false, b);
        rt.pointer_move(start.0, start.1);
        rt.pointer_down(start.0, start.1);
        crate::tests::frame(&mut rt);
        assert_eq!(rt.text_offset_at(&key, end.0, end.1), Some(b), "markup moved under the drag");
        rt.pointer_move(end.0, end.1);
        crate::tests::frame(&mut rt);
        rt.pointer_up(end.0, end.1);
        crate::tests::frame(&mut rt);
        assert_eq!(rt.state.fields[&key].range(), (a, b));
        assert!(rt.state.pressed_markup.is_none());
        assert_eq!(rt.text_offset_at(&key, start.0, start.1), Some(a));
        assert_eq!(rt.text_offset_at(&key, end.0, end.1), Some(b));
    }

    #[test]
    fn a_visible_internal_link_after_emoji_goes_to_the_correct_page() {
        let mut s = crate::tests::empty();
        s.prefs.sidebar = false;
        s.doc.import_text("- Main\n- Other\n- Target", None).unwrap();
        s.refresh(true);
        let id = s.rows[0].id.clone();
        let target = s.rows[2].id.clone();
        let raw = format!("**前文** 👩‍💻 [打开目标页面](flowie:{target}) #主题");
        s.doc.set_text(&id, &raw).unwrap();
        s.refresh(true);
        let mut rt = crate::tests::window(s, (1060., 650.));
        let key = crate::edit::field(&id, false);
        let link = format!("{key}-link-0");
        let (x, y) = rt.find(&link).unwrap();
        let hit = rt.text_offset_at(&key, x, y).unwrap();
        assert!((raw.find("打开").unwrap()..raw.find(']').unwrap()).contains(&hit));
        crate::tests::click(&mut rt, &link);
        assert_eq!(rt.state.root.as_deref(), Some(target.as_str()));
        assert!(rt.state.pressed_markup.is_none());
    }

    #[test]
    fn explicit_link_press_edits_the_right_target_without_navigating() {
        use crate::tests::{commit, frame, key};
        use rune::{Key, PhysicalInput};
        let raw = "**前** 👩‍💻 [甲地](https://example.org) [乙地](flowie:0000000000000000000000000000002a) 末尾";
        for (note, index, expected) in [(false, 0, "https://example.org"), (true, 1, "乙地")] {
            let (mut rt, id) = field_window(raw, note, 830.);
            let field = crate::edit::field(&id, note);
            let (x, y) = rt.find(&format!("{field}-link-{index}")).unwrap();
            if note {
                rt.update(|s, tx| s.focus(&id, note, Some((0, 0)), tx));
                frame(&mut rt);
            }
            rt.physical_input(PhysicalInput::Modifiers(Mods::ALT));
            rt.pointer_move(x, y);
            rt.pointer_down(x, y);
            frame(&mut rt);
            rt.pointer_up(x, y);
            rt.physical_input(PhysicalInput::Modifiers(Mods::default()));
            frame(&mut rt);
            assert_eq!(rt.state.fields[&field].selected(), expected);
            assert!(rt.state.root.is_none() && rt.state.pressed_markup.is_none());
            let replacement = if note { "新别名" } else { "https://example.net" };
            commit(&mut rt, replacement);
            key(&mut rt, Key::Enter);
            assert_eq!(rt.state.raw(&id, note).unwrap(), raw.replace(expected, replacement));
            assert_eq!(rt.state.note_mode, note);
            assert_eq!(rt.state.rows.len(), 1);
        }
    }

    #[test]
    fn styles_and_link_before_a_formula_keep_the_pill_hit_and_ime_caret() {
        use crate::tests::{commit, frame, key};
        use rune::{Ime, Key};
        let raw = "**前** 👩‍💻 [标注](https://example.org) $x^2$ 和 *后文*";
        let (mut rt, id) = field_window(raw, false, 1000.);
        let field = crate::edit::field(&id, false);
        let start = raw.find('$').unwrap();
        let end = start + "$x^2$".len();
        let at = raw[..start].encode_utf16().count() as u32;
        rt.update(|s, tx| s.focus(&id, false, Some((at, at)), tx));
        frame(&mut rt);
        let [left, y, _, h] = rt.input_caret(&field).unwrap();
        key(&mut rt, Key::Right);
        assert_eq!(rt.state.fields[&field].focus, end);
        let [right, ..] = rt.input_caret(&field).unwrap();
        assert!(right > left + 6.);
        let (x, y) = ((left + right) / 2., y + h / 2.);
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        frame(&mut rt);
        assert!(rt.state.math.is_some());
        key(&mut rt, Key::Escape);
        key(&mut rt, Key::Function(2));
        assert!(rt.state.math.is_some());
        key(&mut rt, Key::Escape);
        rt.ime(Ime::Preedit("xin".into(), None, vec![]));
        frame(&mut rt);
        assert_eq!(rt.state.rows[0].text, raw);
        commit(&mut rt, "新");
        assert_eq!(rt.state.rows[0].text, raw.replace(" 和", "新 和"));
        assert_eq!(rt.state.fields[&field].focus, end + "新".len());
    }

    #[test]
    fn token_inks_remain_readable_across_themes_and_accents() {
        let luminance = |c: Color| c.r * 0.2126 + c.g * 0.7152 + c.b * 0.0722;
        for dark in [false, true] {
            for accent in 0..crate::styles::ACCENTS.len() {
                let p = Palette::new(&crate::Prefs { dark, accent, ..Default::default() });
                for tone in [Token::Tag, Token::Reference, Token::Date, Token::Overdue, Token::Done] {
                    let (fg, bg) = tone.colors(p);
                    let (a, b) = (luminance(fg), luminance(bg));
                    assert!((a.max(b) + 0.05) / (a.min(b) + 0.05) >= 4.5, "{tone:?}, dark={dark}");
                }
                let raw = "#书单 @林 [文档](https://example.org) [阅读](flowie:0000000000000000000000000000002a)";
                let styled = parse(raw, p, false);
                let token = |word: &str| styled.spans.iter().find(|s| &raw[s.start as usize..s.end as usize] == word).unwrap();
                assert_eq!(token("#书单").bg, Some(Token::Tag.colors(p).1));
                for word in ["@林", "文档", "阅读"] {
                    assert_eq!(token(word).color, Some(Token::Reference.colors(p).0));
                }
                assert!(token("文档").underline.is_some());
                assert_eq!(token("阅读").bg, Some(Token::Reference.colors(p).1));
            }
        }
    }

    #[test]
    fn dates_keep_their_byte_ranges_and_completed_dates_are_neutral() {
        let p = Palette::new(&Default::default());
        let day = "2026-12-21";
        assert_eq!(Token::date("2026-12-20", day, false), Token::Overdue);
        assert_eq!(Token::date(day, day, false), Token::Date);
        assert_eq!(Token::date("2027-01-01", day, false), Token::Date);
        assert_eq!(Token::date("2026-12-20", day, true), Token::Done);
        let raw = "**约定** 1901-01-01 9999-12-31";
        let styled = parse(raw, p, false);
        assert_eq!(styled.dates.iter().map(|r| &raw[r.clone()]).collect::<Vec<_>>(), ["1901-01-01", "9999-12-31"]);
        assert_eq!(styled.spans[1].color, Some(p.danger));
        assert_eq!(styled.spans[2].color, Some(Token::Date.colors(p).0));
        let done = parse(raw, p, true);
        assert_eq!(done.links, styled.links);
        assert!(done.spans[1..].iter().all(|s| s.bg == Some(Token::Done.colors(p).1) && s.color.is_none()));
    }

    #[test]
    fn original_byte_ranges_survive_hidden_unicode_markers() {
        let raw =
            "**树😀** *italic* ==高亮== ~~old~~ {red}red{/} \u{60}code\u{60} $x$ [正文](https://example.org) #工作/文档 @Me 2026-12-21";
        let p = Palette::new(&Default::default());
        let styled = parse(raw, p, false);
        let mut display = raw.to_owned();
        for r in styled.hidden.iter().rev() {
            display.replace_range(r.clone(), "");
        }
        assert_eq!(display, "树😀 italic 高亮 old red code x 正文 #工作/文档 @Me 2026-12-21");
        let texts: Vec<_> = styled.links.iter().map(|(r, _)| &display[r.clone()]).collect();
        assert_eq!(texts, ["正文", "#工作/文档", "@Me", "2026-12-21"]);
        assert_eq!(styled.links[3].1, Destination::Filter("date:2026-12-21".into()));
        let attr = |word: &str| styled.spans.iter().find(|a| &raw[a.start as usize..a.end as usize] == word).unwrap();
        assert_eq!(attr("树😀").weight, Some(650.));
        assert!(attr("italic").italic && attr("code").mono);
        assert!(attr("高亮").bg.is_some());
        assert_eq!(attr("red").color, Some(ink(p, 0)));
        assert_eq!(styled.lines.len(), 1);
        let done = parse(raw, p, true);
        assert_eq!(done.lines.len(), 1);
        assert_eq!(done.lines[0].end as usize, raw.len());
    }

    #[test]
    fn unsupported_links_are_inert_and_local_ids_are_normalized() {
        for url in [
            "file:///home/doc",
            "javascript:alert(1)",
            "flowie:12",
            "https:///empty",
            "https://user@host/path",
            "https://bad\nhost",
            "https://example.org\\test",
            "https://\u{202e}example.org",
        ] {
            assert!(destination(url).is_none());
        }
        assert!(matches!(destination("https://example.org/中文"), Some(Destination::Web(_))));
        let id = NodeId(42);
        assert_eq!(destination("flowie:00000000-0000-0000-0000-00000000002A"), Some(Destination::Page(id)));
    }

    #[test]
    fn link_hits_after_markup_use_visible_glyphs_and_preserve_source() {
        fn view(s: &State, _: &mut Cx<State>) -> El {
            let Some(row) = s.rows.first() else { return col() };
            let id = row.id.clone();
            let focus = id.clone();
            let key = crate::edit::field(&id, false);
            let fallback = TextEdit::new(&row.text);
            let edit = s.fields.get(&key).unwrap_or(&fallback);
            let input = text_input(edit, TextStyle::new(16., 420.).lh(24.))
                .key(key.clone())
                .label("Outline item")
                .w_full()
                .on_edit_opt(move |s: &mut State| s.bind_field(&id, false))
                .on_focus_change(move |s: &mut State, on, _| {
                    if on {
                        s.activate(&focus, false)
                    }
                });
            let input = if s.field_key.as_ref() != Some(&key) || s.pressed_markup.as_ref() == Some(&key) {
                decorate(s, input, &row.text, Palette::new(&s.prefs), false)
            } else {
                input
            };
            col().w_full().h_full().child(input)
        }
        let raw = "**Title** [Docs](https://example.org) #work";
        let mut doc = flowie_doc::api::Outline::in_memory();
        doc.import_text(&format!("- {raw}"), None).unwrap();
        let s = State::new(Default::default(), doc, false);
        let id = s.rows[0].id.clone();
        let mut rt = Runtime::new(s, view, (440., 120.), Env::new(true, 1.));
        rt.frame(0.);
        let (x, y) = rt.find(&format!("{}-link-1", crate::edit::field(&id, false))).unwrap();
        rt.pointer_move(x, y);
        rt.pointer_down(x, y);
        rt.frame(1. / 60.);
        rt.pointer_up(x, y);
        rt.frame(1. / 60.);
        assert_eq!(rt.state.filter, "#work");
        assert_eq!(rt.state.raw(&id, false), Some(raw));
        assert_eq!(rt.state.doc.bullet(&id).unwrap().text, "Title Docs #work");
        assert!(rt.state.pressed_markup.is_none());
    }
}
