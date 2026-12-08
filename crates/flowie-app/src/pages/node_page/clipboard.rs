//! Clipboard copy/cut/paste operations for bullets, subtrees, rich items, and images.

use std::collections::HashSet;

use flowie_core::{io, BlockKind, Item, NodeId, ROOT};
use gpui::{App, ClipboardItem, Context};

use crate::i18n::t;
use crate::pages::PageEvent;
use crate::platform;

use super::{BlockSel, Edit, NodePage, Target};

fn items_to_clipboard(items: Vec<Item>, host: &dyn platform::PlatformHost) -> ClipboardItem {
    let text = io::to_markdown(&items);
    host.remember_copied_items(text.clone(), items.clone());
    ClipboardItem::new_string_with_json_metadata(text, items)
}

pub(crate) fn items_to_plain_text(items: &[Item]) -> String {
    fn strip_item(it: &Item) -> Item {
        let mut text = if it.kind == BlockKind::Code { it.text.clone() } else { flowie_core::markup::plain_text(&it.text) };
        if !it.note.is_empty() {
            text.push('\n');
            text.push_str(&flowie_core::markup::plain_text(&it.note));
        }
        Item { text, kind: BlockKind::Code, children: it.children.iter().map(strip_item).collect(), ..Default::default() }
    }
    fn has_notes(items: &[Item]) -> bool {
        items.iter().any(|it| !it.note.is_empty() || has_notes(&it.children))
    }
    let mut out = if has_notes(items) {
        let stripped: Vec<Item> = items.iter().map(strip_item).collect();
        io::to_plain_text(&stripped)
    } else {
        io::to_plain_text(items)
    };
    if items.len() == 1 && items[0].note.is_empty() && items[0].children.is_empty() && !items[0].text.contains('\n') && out.ends_with('\n')
    {
        out.pop();
    }
    out
}

impl NodePage {
    pub fn filter_shown(&self, cx: &App) -> Option<HashSet<NodeId>> {
        let s = self.session.read(cx);
        self.view_options(cx).query.is_some().then(|| self.rows.iter().map(|r| s.ws.tree.resolve(r.id)).collect())
    }

    fn selected_items(&self, ids: &[NodeId], cx: &App) -> Vec<Item> {
        let s = self.session.read(cx);
        match self.filter_shown(cx) {
            Some(shown) => s.ws.tree.to_items_where(ids, &|id| shown.contains(&id)),
            None => s.ws.tree.to_items(ids),
        }
    }

    pub fn copy_items(&self, ids: &[NodeId], cx: &mut Context<Self>) {
        let host = platform::host(cx);
        let items = self.selected_items(ids, cx);
        let clip = items_to_clipboard(items, host.as_ref());
        host.write_clipboard(clip, cx);
        if !ids.is_empty() {
            cx.emit(PageEvent::Toast(t!("toast.copied", count = ids.len())));
        }
    }

    pub fn copy_items_plain(&self, ids: &[NodeId], cx: &mut Context<Self>) {
        let items = self.selected_items(ids, cx);
        if items.is_empty() {
            return;
        }
        let text = items_to_plain_text(&items);
        platform::host(cx).write_clipboard(ClipboardItem::new_string(text), cx);
        cx.emit(PageEvent::Toast(t!("toast.copied", count = items.len())));
    }

    pub fn copy(&mut self, cx: &mut Context<Self>) {
        if self.copy_selected_image(cx) {
            return;
        }
        if let Some(roots) = self.block_roots(cx) {
            self.copy_items(&roots, cx);
        } else if let Some(e) = &self.edit {
            if !e.sel.is_empty() {
                let text = self.edit_text(cx)[e.sel.clone()].to_string();
                platform::host(cx).write_clipboard(ClipboardItem::new_string(text), cx);
            }
        }
    }

    pub fn copy_plain(&mut self, cx: &mut Context<Self>) {
        if let Some(roots) = self.block_roots(cx) {
            self.copy_items_plain(&roots, cx);
        } else if let Some(e) = &self.edit {
            let full = self.edit_text(cx);
            let code = match e.target {
                Target::Text(id) => {
                    let s = self.session.read(cx);
                    s.ws.tree.contains(id) && s.ws.tree.kind(id) == BlockKind::Code
                }
                Target::Note(_) => false,
            };
            let range = if e.sel.is_empty() { 0..full.len() } else { e.sel.clone() };
            if !range.is_empty() {
                let text = flowie_core::markup::plain_text_range(&full, range, code);
                platform::host(cx).write_clipboard(ClipboardItem::new_string(text), cx);
            }
        }
    }

    pub fn cut(&mut self, cx: &mut Context<Self>) {
        if let Some(roots) = self.block_roots(cx) {
            if roots.is_empty() {
                return;
            }
            let host = platform::host(cx);
            let items = self.session.read(cx).ws.tree.to_items(&roots);
            let clip = items_to_clipboard(items, host.as_ref());
            host.write_clipboard(clip, cx);
            self.delete_node(cx);
            cx.emit(PageEvent::Toast(t!("toast.cut_kept_in_trash").to_string()));
        } else if let Some(e) = &self.edit {
            if !e.sel.is_empty() {
                let r = e.sel.clone();
                self.copy(cx);
                self.replace_edit_text(r, "", false, cx);
            }
        }
    }

    pub fn paste(&mut self, cx: &mut Context<Self>) {
        let task = platform::host(cx).read_clipboard(cx);
        cx.spawn(async move |page, cx| {
            if let Some(item) = task.await {
                let _ = page.update(cx, |this, cx| this.paste_clipboard_item(&item, cx));
            }
        })
        .detach();
    }

    pub fn paste_clipboard_item(&mut self, item: &ClipboardItem, cx: &mut Context<Self>) {
        if self.paste_images(item, cx) {
            return;
        }
        let Some(text) = item.text() else { return };
        let copied: Option<Vec<Item>> = item
            .entries()
            .iter()
            .find_map(|e| match e {
                gpui::ClipboardEntry::String(s) => s.metadata_json::<Vec<Item>>(),
                _ => None,
            })
            .or_else(|| platform::host(cx).cached_copied_items(&text));

        let edit = self.edit.as_ref().map(|e| (e.target, e.sel.clone()));
        if let (None, Some((target, sel))) = (&copied, &edit) {
            if text.contains(['\n', '\r']) && *target != Target::Text(self.zoom) {
                let body_kind = self.edit_body_kind(cx);
                let cur_text = self.edit_text(cx);
                let is_code = body_kind == Some(BlockKind::Code);
                let is_note = matches!(target, Target::Note(_));
                let in_math = inside_math_span(&cur_text, sel, is_code);
                let single_math_block = is_single_display_math_block(&text);
                let prose_in_quote_or_para =
                    matches!(body_kind, Some(BlockKind::Quote | BlockKind::Paragraph)) && !is_structured_outline_text(&text);
                if is_code || is_note || in_math || single_math_block || prose_in_quote_or_para {
                    let snippet = if single_math_block && !in_math && !is_code {
                        text.trim()
                    } else if text.trim_matches(['\n', '\r']).is_empty() {
                        text.as_str()
                    } else {
                        text.strip_suffix("\r\n").or_else(|| text.strip_suffix(['\n', '\r'])).unwrap_or(&text)
                    };
                    // Undo should isolate the paste from typing on either side.
                    self.session.update(cx, |s, _| s.ws.history.seal());
                    self.replace_edit_text_with(sel.clone(), snippet, false, true, cx);
                    self.session.update(cx, |s, _| s.ws.history.seal());
                    return;
                }
            }
        }

        let mut items: Vec<Item> = copied.unwrap_or_else(|| {
            if text.trim_end_matches(['\n', '\r']).contains(['\n', '\r']) {
                io::parse_any(&text)
            } else {
                Vec::new()
            }
        });
        self.resolve_item_images(&mut items, None, cx);
        let multiline = !items.is_empty();
        match edit {
            Some((Target::Text(id), _)) if multiline && id != self.zoom => {
                let before = self.caret();
                let last = self.session.update(cx, |s, _| {
                    let parent = s.ws.tree.parent(id);
                    let orig_node = s.ws.tree.node(id);
                    let orig_content = s.ws.tree.content(id);
                    let orig_kind = orig_content.kind;
                    let empty = orig_node.mirror == ROOT
                        && orig_content.text.is_empty()
                        && orig_content.note.is_empty()
                        && !s.ws.tree.has_children(s.ws.tree.source(id));
                    if empty
                        && matches!(orig_kind, BlockKind::Quote | BlockKind::Paragraph)
                        && items.len() == 1
                        && matches!(items[0].kind, BlockKind::Bullet | BlockKind::Paragraph)
                        && items[0].image.is_empty()
                    {
                        items[0].kind = orig_kind;
                    }
                    let index = s.ws.tree.index_in_parent(id) + if empty { 0 } else { 1 };
                    let top = s.ws.tree.insert_items(parent, index, &items);
                    if empty {
                        s.ws.tree.delete(id);
                    }
                    top.last().map(|&last| (last, s.ws.tree.content(last).text.len()))
                });
                if let Some((last, len)) = last {
                    self.set_edit_only(Some(Edit::new(Target::Text(last), len)), cx);
                }
                self.commit_structure(before, false, cx);
            }
            Some((_, sel)) => self.replace_edit_text(sel, &text, false, cx),
            None => {
                if let Some(b) = self.block {
                    let before = self.caret();
                    let new_block = self.session.update(cx, |s, _| {
                        let parent = s.ws.tree.parent(b.head);
                        let index = s.ws.tree.index_in_parent(b.head) + 1;
                        let top = if items.is_empty() {
                            s.ws.tree.insert_indented_text(parent, index, &text)
                        } else {
                            s.ws.tree.insert_items(parent, index, &items)
                        };
                        top.first().zip(top.last()).map(|(a, h)| BlockSel { anchor: *a, head: *h })
                    });
                    self.set_block_only(new_block, cx);
                    self.commit_structure(before, false, cx);
                }
            }
        }
    }
}

pub(super) fn inside_math_span(raw: &str, sel: &std::ops::Range<usize>, is_code: bool) -> bool {
    if is_code || !raw.contains('$') {
        return false;
    }
    let parsed = flowie_core::markup::parse_markup(raw);
    for span in &parsed.spans {
        if let flowie_core::markup::SpanKind::Math { .. } = span.kind {
            if let Some(close) = &span.close {
                if span.open.end <= sel.start && sel.end <= close.start {
                    return true;
                }
            }
        }
    }
    // Check unclosed `$` or `$$` before `sel.start`.
    let limit = raw.floor_char_boundary(sel.start.min(raw.len()));
    let mut i = 0;
    let mut open_display = false;
    let mut open_inline = false;
    while i < limit {
        if let Some(sp) = parsed.spans.iter().find(|sp| {
            sp.range.start == i
                && matches!(
                    sp.kind,
                    flowie_core::markup::SpanKind::Math { .. }
                        | flowie_core::markup::SpanKind::Code
                        | flowie_core::markup::SpanKind::Escape
                )
        }) {
            if !matches!(sp.kind, flowie_core::markup::SpanKind::Escape) {
                open_inline = false;
            }
            i = sp.range.end;
            continue;
        }
        let rest = &raw[i..limit];
        if rest.starts_with("$$") {
            open_display = !open_display;
            open_inline = false;
            i += 2;
            continue;
        }
        let c = rest.chars().next().unwrap();
        if !open_display {
            if c == '`' {
                return false;
            }
            if c == '$' {
                let after = rest[1..].chars().next();
                if open_inline {
                    open_inline = false;
                } else if after.is_none_or(|ch| !ch.is_whitespace() && ch != '$') {
                    open_inline = true;
                }
                i += 1;
                continue;
            }
            if c == '\n' {
                open_inline = false;
            }
        }
        i += c.len_utf8();
    }
    open_display || open_inline
}

fn is_single_display_math_block(text: &str) -> bool {
    let t = text.trim();
    t.len() >= 4 && t.starts_with("$$") && t.ends_with("$$") && !t[2..t.len() - 2].contains("$$")
}

fn is_structured_outline_text(text: &str) -> bool {
    let head = text.trim_start();
    if head.starts_with("<?xml") || head.starts_with("<opml") {
        return true;
    }
    for raw in text.lines() {
        let t = raw.trim_start();
        if t.starts_with("```") || t.starts_with("~~~") {
            return true;
        }
        for m in ["- ", "* ", "+ ", "• "] {
            if t.starts_with(m) {
                return true;
            }
        }
        let hashes = t.bytes().take_while(|&b| b == b'#').count();
        if (1..=6).contains(&hashes) && t[hashes..].starts_with([' ', '\t']) {
            return true;
        }
        let digits = t.bytes().take_while(|b| b.is_ascii_digit()).count();
        if (1..4).contains(&digits) && (t[digits..].starts_with(". ") || t[digits..].starts_with(") ")) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use flowie_core::{BlockKind, Tree, ROOT};

    #[test]
    fn cut_image_clipboard_keeps_the_caption_and_subtree() {
        let mut tree = Tree::new();
        let image = tree.create_at(ROOT, 0, "caption");
        let child = tree.create_at(image, 0, "child");
        let mut node = tree.node(image).clone();
        node.kind = BlockKind::Image;
        node.image = "deadbeef.png".into();
        tree.put(node);

        let items = tree.to_items(&[image]);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].kind, BlockKind::Image);
        assert_eq!(items[0].image, "deadbeef.png");
        assert_eq!(items[0].text, "caption");
        assert_eq!(items[0].children.len(), 1);
        assert_eq!(items[0].children[0].text, "child");

        tree.trash(image);
        assert!(!tree.contains(image));
        assert!(!tree.contains(child));
        assert!(tree.trashed().contains(&image));
    }

    #[test]
    fn items_to_plain_text_strips_prefixes_and_markup_and_includes_notes() {
        use super::items_to_plain_text;
        use flowie_core::Item;

        // Single leaf line with no note or children trims trailing newline.
        let single = Item { text: "**Buy** [milk](https://x.y)".into(), kind: BlockKind::Todo, ..Default::default() };
        assert_eq!(items_to_plain_text(&[single]), "Buy milk");

        // Multi-line leaf or note/children keeps indentation and newlines.
        let tree = Item {
            text: "**Heading**".into(),
            note: "Note with {red}color{/}".into(),
            kind: BlockKind::H1,
            children: vec![
                Item { text: "child `one`".into(), kind: BlockKind::Numbered, ..Default::default() },
                Item { text: "let x = *y*;".into(), note: "**why**".into(), kind: BlockKind::Code, ..Default::default() },
            ],
            ..Default::default()
        };
        assert_eq!(items_to_plain_text(&[tree]), "Heading\nNote with color\n\tchild one\n\tlet x = *y*;\n\twhy\n");
    }
}
