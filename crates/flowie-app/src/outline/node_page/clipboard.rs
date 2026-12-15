//! Clipboard copy/cut/paste operations for bullets, subtrees, rich items, and images.

use std::collections::HashSet;
use std::ops::Range;

use flowie_core::{io, BlockKind, Item, NodeId, ROOT};
use gpui::{App, ClipboardItem, Context, Window};

use crate::page::PageEvent;
use flowie_ui::i18n::t;
use flowie_ui::platform;

use flowie_editor::clipboard::{inside_math_span, is_structured_outline_text, items_to_plain_text};

use super::{BlockSel, Edit, NodePage, Target};

#[derive(PartialEq)]
struct PasteTarget {
    tree_id: u64,
    zoom: NodeId,
    block: Option<BlockSel>,
    edit: Option<(Target, Range<usize>)>,
    source: NodeId,
    kind: BlockKind,
}

/// Fallback cache of the last copied [`Item`] subtree keyed by its markdown text.
///
/// Used when the system clipboard (such as in the browser) strips GPUI's JSON metadata
/// on write, so pasting back inside Flowie still recovers structured items.
#[derive(Default)]
pub struct ClipboardItemCache {
    last: Option<(String, Vec<Item>)>,
}

impl gpui::Global for ClipboardItemCache {}

impl ClipboardItemCache {
    pub fn remember(&mut self, text: String, items: Vec<Item>) {
        self.last = Some((text, items));
    }

    pub fn get(&self, text: &str) -> Option<Vec<Item>> {
        self.last.as_ref().filter(|(saved, _)| saved == text).map(|(_, items)| items.clone())
    }
}

fn items_to_clipboard(items: Vec<Item>, cx: &mut App) -> ClipboardItem {
    let text = io::to_markdown(&items);
    let mut cache = ClipboardItemCache::default();
    cache.remember(text.clone(), items.clone());
    cx.set_global(cache);
    ClipboardItem::new_string_with_json_metadata(text, items)
}

impl NodePage {
    pub fn filter_shown(&self, cx: &App) -> Option<HashSet<NodeId>> {
        let s = self.session.read(cx);
        self.view_options(cx).query.is_some().then(|| self.model.rows.iter().map(|r| s.ws.tree.resolve(r.id)).collect())
    }

    fn selected_items(&self, ids: &[NodeId], cx: &App) -> Vec<Item> {
        let s = self.session.read(cx);
        match self.filter_shown(cx) {
            Some(shown) => s.ws.tree.to_items_where(ids, &|id| shown.contains(&id)),
            None => s.ws.tree.to_items(ids),
        }
    }

    pub fn copy_items(&self, ids: &[NodeId], cx: &mut Context<Self>) {
        let items = self.selected_items(ids, cx);
        let clip = items_to_clipboard(items, cx);
        platform::host(cx).write_clipboard(clip, cx);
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
                let full = self.edit_text(cx);
                let text = flowie_editor::rich_edit::copy_rich_range(&full, e.sel.clone(), self.edit_is_code(cx));
                if !text.is_empty() {
                    platform::host(cx).write_clipboard(ClipboardItem::new_string(text), cx);
                }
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
            let items = self.session.read(cx).ws.tree.to_items(&roots);
            let clip = items_to_clipboard(items, cx);
            platform::host(cx).write_clipboard(clip, cx);
            self.delete_node(cx);
            cx.emit(PageEvent::Toast(t!("toast.cut_kept_in_trash").to_string()));
        } else if let Some(e) = &self.edit {
            if !e.sel.is_empty() {
                let r = e.sel.clone();
                self.copy(cx);
                self.replace_edit_text_sealed(r, "", None, false, cx);
            }
        }
    }

    // Capture the destination, not the revision of the entire outline. An edit
    // to a different field should not cancel the paste. Borrow on recheck.
    fn paste_target<'a>(&self, cx: &'a App) -> Option<(PasteTarget, &'a str)> {
        if self.reading_mode || self.is_composing() || self.math_bar.is_some() || self.capsule_panel.is_some() {
            return None;
        }
        let tree = &self.session.read(cx).ws.tree;
        let zoom = self.model.zoom;
        let block = self.model.block;
        let field = self.edit_target();
        let id = field.map(Target::node).or_else(|| block.map(|b| b.head)).unwrap_or(zoom);
        // A removed mirror can still resolve to its source at either end of a selection.
        if !tree.contains(zoom) || block.is_some_and(|b| b.anchor != id && self.live_row_source(b.anchor, tree).is_none()) {
            return None;
        }
        let node = tree.get(self.live_row_source(id, tree)?)?;
        let text = match field {
            Some(Target::Text(_)) => node.text.as_str(),
            Some(Target::Note(_)) => node.note.as_str(),
            None => "",
        };
        let edit = self.edit.as_ref().map(|e| (e.target, e.sel.clone()));
        let target = PasteTarget { tree_id: tree.instance_id(), zoom, block, edit, source: node.id, kind: node.kind };
        Some((target, text))
    }

    pub fn paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((target, text)) = self.paste_target(cx) else { return };
        let text = text.to_owned();
        let was_active = window.is_window_active();
        let focus = window.focused(cx).map(|h| h.downgrade());
        let task = platform::host(cx).read_clipboard(cx);
        #[cfg(test)]
        let task = super::tests::hold_paste(task, cx);
        // The page may be nested under a shell rather than the window's root.
        let origin = window.window_handle();
        cx.spawn(async move |page, cx| {
            let Some(item) = task.await else { return };
            let _ = origin.update(cx, |_, window, cx| {
                if was_active && !window.is_window_active() {
                    return;
                }
                // A menu may hand focus back to the page after dispatch.
                let same_focus = match focus {
                    Some(handle) => handle.upgrade().is_some_and(|h| h.is_focused(window)),
                    None => window.focused(cx).is_none(),
                };
                let _ = page.update(cx, |this, cx| {
                    if (same_focus || this.focus.is_focused(window)) && this.paste_target(cx) == Some((target, text.as_str())) {
                        this.paste_clipboard_item(&item, cx);
                    }
                });
            });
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
            .or_else(|| cx.try_global::<ClipboardItemCache>().and_then(|cache| cache.get(&text)));

        let edit = self.edit.as_ref().map(|e| (e.target, e.sel.clone()));
        if let (None, Some((target, sel))) = (&copied, &edit) {
            if text.contains(['\n', '\r']) && *target != Target::Text(self.model.zoom) {
                let body_kind = self.edit_body_kind(cx);
                let cur_text = self.edit_text(cx);
                let is_code = body_kind == Some(BlockKind::Code);
                let is_note = matches!(target, Target::Note(_));
                let in_math = inside_math_span(&cur_text, sel, is_code);
                let single_math_block = io::is_fenced_display_math_block(&text);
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
                    self.replace_edit_text_sealed(sel.clone(), snippet, None, true, cx);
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
            Some((Target::Text(id), _)) if multiline && id != self.model.zoom => {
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
            Some((_, sel)) => self.replace_edit_text_sealed(sel, &text, None, false, cx),
            None => {
                if let Some(b) = self.model.block {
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
    fn clipboard_item_cache_matches_exact_text_and_replaces_previous_entry() {
        let mut tree = Tree::new();
        let a = tree.create_at(ROOT, 0, "first");
        let b = tree.create_at(ROOT, 1, "second");
        let first_items = tree.to_items(&[a]);
        let second_items = tree.to_items(&[b]);

        let mut cache = super::ClipboardItemCache::default();
        assert!(cache.get("- first\n").is_none());

        cache.remember("- first\n".into(), first_items.clone());
        assert_eq!(cache.get("- first\n").as_ref().map(|v| v.len()), Some(1));
        assert!(cache.get("- other\n").is_none());

        cache.remember("- second\n".into(), second_items);
        assert!(cache.get("- first\n").is_none());
        assert_eq!(cache.get("- second\n").map(|v| v[0].text.clone()), Some("second".into()));
    }
}
