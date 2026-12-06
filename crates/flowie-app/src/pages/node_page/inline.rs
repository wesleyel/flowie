//! Inline autocomplete popup at the caret inside `NodePage`:
//! `/` slash commands, `#tag` / `@mention` completion, and `[[` bullet links.

use std::rc::Rc;

use flowie_core::{search::today, Caret, NodeId, ROOT};
use gpui::{div, point, prelude::*, px, AnyElement, App, Context, Window};

use crate::command_schema::BindingTarget;
use crate::commands::builtin::SLASH;
use crate::commands::{OverlayRequest, PaletteRequest};
use crate::components::list::{detail_color, icon_color};
use crate::components::menu::{dot, place};
use crate::components::{IconSlot, ListRow, Popover, ScrollArea};
use crate::i18n::t;
use crate::pages::PageEvent;
use crate::ui::icons::MD;
use crate::ui::styled::h_flex;
use crate::ui::theme::ActiveTheme;

use super::{NodePage, Target};

pub use flowie_editor::{Inline, InlineKind};

#[derive(Clone, Debug)]
pub enum InlineExec {
    Dispatch(BindingTarget),
    ColorTyping(&'static str),
    InsertText(String),
    LinkNode(NodeId),
    LinkNewPage(String),
}

#[derive(Clone, Debug)]
pub struct InlineEntry {
    pub label: String,
    pub detail: String,
    pub icon: &'static str,
    pub exec: InlineExec,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct InlineKey {
    tree_id: u64,
    content_rev: u64,
    kind: InlineKind,
    node: NodeId,
    start: usize,
    query: String,
}

#[derive(Default)]
pub(super) struct InlineCache {
    memo: Option<(InlineKey, Rc<[InlineEntry]>)>,
    pub(super) computes: u64,
}

impl InlineCache {
    pub(super) fn clear(&mut self) {
        self.memo = None;
    }
}

const SLASH_TRIGGERS: [char; 2] = ['/', '、'];

pub(crate) fn slash_trigger(text: &str, caret: usize) -> Option<(char, usize)> {
    let before = text.get(..caret)?;
    let c = before.chars().next_back().filter(|c| SLASH_TRIGGERS.contains(c))?;
    let start = caret - c.len_utf8();
    (start == 0 || before[..start].ends_with(char::is_whitespace)).then_some((c, start))
}

fn trigger_len(kind: InlineKind) -> usize {
    match kind {
        InlineKind::Slash(c) | InlineKind::Tag(c) => c.len_utf8(),
        InlineKind::Link => 2,
    }
}

impl NodePage {
    fn inline_query(&self, cx: &App) -> Option<String> {
        let i = self.inline.as_ref()?;
        let e = self.edit.as_ref()?;
        let s = self.session.read(cx);
        let text = s.ws.tree.get(i.node)?.text.as_str();
        let from = i.start + trigger_len(i.kind);
        let caret = e.caret();
        (caret >= from && caret <= text.len()).then(|| text[from..caret].to_string())
    }

    fn cached_inline_entries(&self, cx: &App) -> Rc<[InlineEntry]> {
        let Some(i) = self.inline.as_ref() else { return Rc::from([]) };
        let q_raw = self.inline_query(cx).unwrap_or_default();
        let (tree_id, content_rev) = {
            let tree = &self.session.read(cx).ws.tree;
            (tree.instance_id(), tree.content_rev())
        };
        if let Some((key, entries)) = &self.inline_cache.borrow().memo {
            if key.tree_id == tree_id
                && key.content_rev == content_rev
                && key.kind == i.kind
                && key.node == i.node
                && key.start == i.start
                && key.query == q_raw
            {
                return Rc::clone(entries);
            }
        }

        let computed: Vec<InlineEntry> = match i.kind {
            InlineKind::Slash(_) => {
                let q = q_raw.to_lowercase();
                SLASH
                    .iter()
                    .filter(|c| q.is_empty() || c.label().to_lowercase().contains(&q) || c.id.contains(&q) || c.aliases.contains(&q))
                    .map(|c| {
                        let bt = (c.target)();
                        let exec = match &bt {
                            BindingTarget::Command { id, args } if id.as_str() == "format.color" => {
                                let color_name = match args.get("color").and_then(|v| v.as_str()) {
                                    Some("red") => "red",
                                    Some("orange") => "orange",
                                    Some("yellow") => "yellow",
                                    Some("green") => "green",
                                    Some("blue") => "blue",
                                    Some("purple") => "purple",
                                    Some("gray") => "gray",
                                    _ => "none",
                                };
                                InlineExec::ColorTyping(color_name)
                            }
                            _ => InlineExec::Dispatch(bt),
                        };
                        InlineEntry { label: c.label().into(), detail: String::new(), icon: c.icon, exec }
                    })
                    .collect()
            }
            InlineKind::Tag(sigil) => {
                let s = self.session.read(cx);
                s.ws.complete_tags(sigil, &q_raw, 8)
                    .into_iter()
                    .map(|(tag, n)| InlineEntry {
                        label: tag.clone(),
                        detail: format!("{n}"),
                        icon: if sigil == '@' { "at-sign" } else { "hash" },
                        exec: InlineExec::InsertText(format!("{tag} ")),
                    })
                    .collect()
            }
            InlineKind::Link => {
                let s = self.session.read(cx);
                let mut entries: Vec<InlineEntry> = flowie_doc::find::quick_find(&s.ws.tree, &q_raw, 9, &[])
                    .into_iter()
                    .filter(|id| *id != i.node)
                    .take(8)
                    .map(|id| InlineEntry { label: s.node_label(id), detail: String::new(), icon: "link", exec: InlineExec::LinkNode(id) })
                    .collect();
                let name = q_raw.trim();
                if !name.is_empty() && !s.ws.has_page_label(name) {
                    entries.push(InlineEntry {
                        label: t!("palette.new_page", name = name),
                        detail: t!("palette.on_home").into(),
                        icon: "plus",
                        exec: InlineExec::LinkNewPage(name.to_string()),
                    });
                }
                entries
            }
        };

        let entries: Rc<[InlineEntry]> = computed.into();
        let key = InlineKey { tree_id, content_rev, kind: i.kind, node: i.node, start: i.start, query: q_raw };
        let mut cache = self.inline_cache.borrow_mut();
        cache.computes += 1;
        cache.memo = Some((key, Rc::clone(&entries)));
        entries
    }

    pub fn inline_entries(&self, cx: &App) -> Vec<InlineEntry> {
        self.cached_inline_entries(cx).to_vec()
    }

    pub fn check_inline(&mut self, inserted: &str, cx: &mut Context<Self>) {
        let Some((node, caret)) = self.edit.as_ref().and_then(|e| match e.target {
            Target::Text(node) => Some((node, e.caret())),
            _ => None,
        }) else {
            self.inline = None;
            return;
        };
        let text = self.session.read(cx).ws.tree.node(node).text.clone();
        if let Some(i) = &self.inline {
            let from = i.start + trigger_len(i.kind);
            let valid = i.node == node
                && caret >= from
                && caret <= text.len()
                && text.get(i.start..from).is_some_and(|t| match i.kind {
                    InlineKind::Slash(c) => t.starts_with(c),
                    InlineKind::Tag(c) => t.starts_with(c),
                    InlineKind::Link => t == "[[",
                })
                && match i.kind {
                    InlineKind::Link => !text[from..caret].contains(']'),
                    _ => !text[from..caret].contains(char::is_whitespace),
                };
            if valid {
                if let Some(i) = self.inline.as_mut() {
                    i.selected = 0;
                }
                self.popup_scroll.scroll_to_item(0);
                self.inline_entries_len = self.cached_inline_entries(cx).len();
                if self.inline_entries_len == 0 && !matches!(self.inline.as_ref().map(|i| i.kind), Some(InlineKind::Link)) {
                    self.inline = None;
                }
                return;
            }
            self.inline = None;
        }
        if inserted.chars().count() != 1 || caret == 0 || caret > text.len() {
            return;
        }
        let before = &text[..caret];
        let at_word_start = |pos: usize| pos == 0 || text[..pos].ends_with(char::is_whitespace);
        let kind = if before.ends_with("[[") {
            Some((InlineKind::Link, caret - 2))
        } else if let Some((c, start)) = slash_trigger(&text, caret) {
            Some((InlineKind::Slash(c), start))
        } else if before.ends_with('#') && at_word_start(caret - 1) {
            Some((InlineKind::Tag('#'), caret - 1))
        } else if before.ends_with('@') && at_word_start(caret - 1) {
            Some((InlineKind::Tag('@'), caret - 1))
        } else {
            None
        };
        if let Some((kind, start)) = kind {
            self.inline = Some(Inline { kind, node, start, selected: 0 });
            self.popup_scroll.scroll_to_item(0);
            self.inline_entries_len = self.cached_inline_entries(cx).len();
            if self.inline_entries_len == 0 && kind != InlineKind::Link {
                self.inline = None;
            }
        }
    }

    pub fn inline_move(&mut self, delta: isize, cx: &mut Context<Self>) -> bool {
        let Some(i) = self.inline.as_mut() else { return false };
        let len = self.inline_entries_len;
        if len > 0 {
            i.selected = (i.selected as isize + delta).rem_euclid(len as isize) as usize;
            self.popup_scroll.scroll_to_item(i.selected);
        }
        cx.notify();
        true
    }

    pub fn inline_page(&mut self, dir: isize, cx: &mut Context<Self>) -> bool {
        let Some(i) = self.inline.as_mut() else { return false };
        let len = self.inline_entries_len;
        if len > 0 {
            i.selected = (i.selected as isize + dir * 8).clamp(0, (len - 1) as isize) as usize;
            self.popup_scroll.scroll_to_item(i.selected);
        }
        cx.notify();
        true
    }

    pub fn inline_confirm(&mut self, ix: Option<usize>, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(i) = self.inline.clone() else { return false };
        let entries = self.cached_inline_entries(cx);
        let Some(entry) = entries.get(ix.unwrap_or(i.selected)).cloned() else {
            self.inline = None;
            cx.notify();
            return false;
        };
        let caret = self.edit.as_ref().map(|e| e.caret()).unwrap_or(i.start);
        self.inline = None;
        self.replace_edit_text(i.start..caret, "", false, cx);

        match entry.exec {
            InlineExec::LinkNode(target) => self.insert_link_to(i.node, i.start, target, window, cx),
            InlineExec::LinkNewPage(name) => self.link_to_new_page(i.node, i.start, &name, window, cx),
            InlineExec::InsertText(t_str) => {
                if let Some(sel) = self.edit.as_ref().map(|e| e.sel.clone()) {
                    self.replace_edit_text(sel, &t_str, false, cx);
                }
            }
            InlineExec::ColorTyping(name) => {
                if let Some(sel) = self.edit.as_ref().map(|e| e.sel.clone()) {
                    let inner = self.edit_text(cx)[sel.clone()].to_string();
                    let open = format!("{{{name}}}");
                    self.replace_edit_text(sel.clone(), &format!("{open}{inner}{{/}}"), false, cx);
                    if let Some(e) = self.edit.as_mut() {
                        let s = sel.start + open.len();
                        e.sel = s..s + inner.len();
                    }
                }
            }
            InlineExec::Dispatch(target) => {
                if let BindingTarget::Command { ref id, ref args } = target {
                    match id.as_str() {
                        "nav.today" => {
                            if let Some(sel) = self.edit.as_ref().map(|e| e.sel.clone()) {
                                self.replace_edit_text(sel, &format!("{} ", today()), false, cx);
                            }
                        }
                        "format.link" => {
                            cx.emit(PageEvent::OpenPalette(PaletteRequest::Link { editing_node: Some(i.node) }));
                        }
                        "outline.mirror" => cx.emit(PageEvent::OpenPalette(PaletteRequest::Mirror)),
                        "outline.move_to" => cx.emit(PageEvent::OpenPalette(PaletteRequest::Move)),
                        "nav.whats_new" => cx.emit(PageEvent::Navigate(crate::pages::PageRoute::WhatsNew)),
                        "file.insert_image" => self.pick_and_insert_images(None, cx),
                        "file.export_package" => cx.emit(PageEvent::OpenOverlay(OverlayRequest::ExportPackage)),
                        "format.wrap" => {
                            let open = args.get("open").and_then(|v| v.as_str()).unwrap_or("");
                            let close = args.get("close").and_then(|v| v.as_str()).unwrap_or("");
                            if let Some(sel) = self.edit.as_ref().map(|e| e.sel.clone()) {
                                let inner = self.edit_text(cx)[sel.clone()].to_string();
                                self.replace_edit_text(sel.clone(), &format!("{open}{inner}{close}"), false, cx);
                                if let Some(e) = self.edit.as_mut() {
                                    let s = sel.start + open.len();
                                    e.sel = s..s + inner.len();
                                }
                            }
                        }
                        "format.block_kind" => {
                            if let Some(kind) =
                                args.get("kind").and_then(|v| v.as_str()).and_then(crate::commands::builtin::parse_block_kind)
                            {
                                let before = Some(Caret { node: i.node, offset: self.caret().map_or(0, |c| c.offset) });
                                self.session.update(cx, |s, _| s.ws.tree.set_kind(i.node, kind));
                                self.commit_structure(before, false, cx);
                            }
                        }
                        _ => cx.emit(PageEvent::Dispatch(target)),
                    }
                } else {
                    cx.emit(PageEvent::Dispatch(target));
                }
            }
        }
        cx.notify();
        true
    }

    pub fn insert_link_to(&mut self, node: NodeId, at: usize, target: NodeId, window: &mut Window, cx: &mut Context<Self>) {
        let link = {
            let s = self.session.read(cx);
            if !s.ws.tree.contains(node) {
                return;
            }
            let label: String = s.node_label(target).replace(['[', ']'], "").chars().take(48).collect();
            format!("[{label}](flowie:{target})")
        };
        let len = self.session.read(cx).ws.tree.node(node).text.len();
        let at = at.min(len);
        self.start_edit(Target::Text(node), at, window, cx);
        self.replace_edit_text(at..at, &link, false, cx);
    }

    pub fn link_to_new_page(&mut self, node: NodeId, at: usize, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let (page, page_name) = self.session.update(cx, |s, _| {
            let n = s.ws.tree.children(ROOT).len();
            let p = s.ws.tree.create_at(ROOT, n, name);
            (p, s.node_label(p))
        });
        self.commit_structure(None, false, cx);
        self.insert_link_to(node, at, page, window, cx);
        cx.emit(PageEvent::Toast(t!("toast.page_created", name = page_name)));
    }

    pub fn render_inline(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let i = self.inline.clone()?;
        self.edit.as_ref()?.layout.as_ref()?;
        let text_len = self.edit_text(cx).len();
        let disp = self.ensure_edit_map(cx).to_display(i.start.min(text_len));
        let layout = self.edit.as_ref()?.layout.as_ref()?;
        let pos = layout.position_for_index(disp)?;
        let lh = layout.line_height();
        let entries = self.cached_inline_entries(cx);
        if entries.is_empty() {
            return None;
        }
        let theme = cx.theme();
        let at = point(pos.x - px(8.), pos.y + lh + px(2.));
        let items = entries.iter().enumerate().map(|(ix, en)| {
            let on = ix == i.selected;
            let icon_el = match &en.exec {
                InlineExec::ColorTyping(name) => {
                    let c = flowie_core::markup::COLORS
                        .iter()
                        .position(|c| c == name)
                        .map(|idx| theme.colors.palette()[idx])
                        .unwrap_or(theme.colors.muted);
                    h_flex()
                        .flex_none()
                        .size(px(MD + 4.0))
                        .justify_center()
                        .child(dot(c).when(on, |d| d.border_1().border_color(theme.colors.on_accent)))
                        .into_any_element()
                }
                _ => IconSlot::new(en.icon).size(MD).color(icon_color(theme, on)).into_any_element(),
            };
            ListRow::new(("inline", ix), on)
                .child(icon_el)
                .child(div().flex_1().whitespace_nowrap().overflow_hidden().child(en.label.clone()))
                .child(div().text_size(theme.font_size.xs).text_color(detail_color(theme, on)).child(en.detail.clone()))
                .on_left_mouse_down(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    this.inline_confirm(Some(ix), window, cx);
                }))
        });
        Some(place(
            at,
            Popover::new("inline-popup").w(px(250.)).p(px(6.)).child(ScrollArea::new(
                "inline-bar",
                &self.popup_scroll,
                div().id("inline-list").max_h(px(300.)).overflow_y_scroll().track_scroll(&self.popup_scroll).children(items),
            )),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::slash_trigger;

    #[test]
    fn slash_and_ideographic_comma_open_the_menu_at_a_word_start() {
        assert_eq!(slash_trigger("/", 1), Some(('/', 0)));
        assert_eq!(slash_trigger("、", 3), Some(('、', 0)));
        assert_eq!(slash_trigger("买 、", 7), Some(('、', 4)));
        assert_eq!(slash_trigger("苹果、", 9), None);
        assert_eq!(slash_trigger("a/", 2), None);
        assert_eq!(slash_trigger("x", 1), None);
    }
}
