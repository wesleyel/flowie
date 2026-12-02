//! Palette-choice and context-menu actions for `AppShell`.

use flowie_core::{markup, Caret, Item, NodeId, ROOT};
use gpui::{prelude::*, ClipboardItem, Context, Window};

use super::{AppShell, PendingWindowOp};
use crate::commands::keymap;
use crate::commands::{CommandHost, ExportKind, ShellRoute};
use crate::i18n::t;
use crate::overlays::context_menu::ContextMenuEvent;
use crate::overlays::palette::{PaletteChoice, PaletteModal, PaletteMode};
use crate::pages::node_page::structure::MoveTarget;
use crate::pages::node_page::Target;
use crate::platform;
use crate::services::session::SessionEvent;

impl AppShell {
    pub(super) fn apply_palette_choice(&mut self, mode: PaletteMode, choice: PaletteChoice, window: &mut Window, cx: &mut Context<Self>) {
        match mode {
            PaletteMode::Jump => match choice {
                PaletteChoice::Node(id) => self.navigate(ShellRoute::Node(id), window, cx),
                PaletteChoice::Search(q) => {
                    let zoom = self.page_host.read(cx).current_zoom(cx);
                    self.navigate(ShellRoute::Node(zoom), window, cx);
                    self.page_host.update(cx, |ph, cx| {
                        ph.node_page.update(cx, |np, cx| np.search_for(&q, window, cx));
                    });
                }
                PaletteChoice::NewPage(title) => {
                    let id = self.session.update(cx, |s, cx| {
                        let idx = s.ws.tree.children(ROOT).len();
                        let id = s.ws.tree.create_at(ROOT, idx, &title);
                        s.commit_structure(None, Some(Caret { node: id, offset: 0 }), None, true, true, cx);
                        id
                    });
                    self.navigate(ShellRoute::Node(id), window, cx);
                }
            },
            PaletteMode::MoveTo(ids) => {
                let target = match choice {
                    PaletteChoice::Node(id) => MoveTarget::Node(id),
                    PaletteChoice::NewPage(title) => MoveTarget::NewPage(title),
                    PaletteChoice::Search(_) => return,
                };
                if let Some(np) = self.page_host.read(cx).active_node_page(cx) {
                    np.update(cx, |np, cx| np.move_nodes_to(&ids, target, cx));
                }
            }
            PaletteMode::MirrorTo(ids) => {
                let sess = self.page_host.read(cx).active_session(cx);
                let target = match choice {
                    PaletteChoice::Node(id) => MoveTarget::Node(id),
                    PaletteChoice::NewPage(title) => MoveTarget::NewPage(title),
                    PaletteChoice::Search(_) => return,
                };
                let before = self.page_host.read(cx).active_node_page(cx).and_then(|np| np.read(cx).caret());
                let done = sess.update(cx, |s, cx| {
                    let mark = s.ws.tree.journal_mark();
                    let target = target.resolve(&mut s.ws.tree);
                    let mut idx = s.ws.tree.children(target).len();
                    let mut count = 0;
                    for &src in &ids {
                        let source = s.ws.tree.source(src);
                        if s.ws.tree.contains(source) && s.ws.tree.create_mirror(source, target, idx).is_some() {
                            idx += 1;
                            count += 1;
                        }
                    }
                    if count == 0 {
                        // Nothing to mirror: no new page either.
                        s.ws.tree.rollback_to(mark);
                        return None;
                    }
                    s.commit_structure(before, ids.first().copied().map(|node| Caret { node, offset: 0 }), None, false, true, cx);
                    Some((count, s.node_label(target)))
                });
                if let Some((count, target_label)) = done {
                    self.show_toast(t!("toast.mirrored", count = count, target = target_label), cx);
                }
            }
            PaletteMode::Mirror { after } => {
                if let PaletteChoice::Node(src) = choice {
                    if let Some(np) = self.page_host.read(cx).active_node_page(cx) {
                        np.update(cx, |np, cx| np.insert_mirror(after, src, cx));
                    }
                }
            }
            PaletteMode::LinkTo { node, at } => match choice {
                PaletteChoice::Node(target) => {
                    if let Some(np) = self.page_host.read(cx).active_node_page(cx) {
                        np.update(cx, |np, cx| np.insert_link_to(node, at, target, window, cx));
                    }
                }
                PaletteChoice::NewPage(name) => {
                    if let Some(np) = self.page_host.read(cx).active_node_page(cx) {
                        np.update(cx, |np, cx| np.link_to_new_page(node, at, &name, window, cx));
                    }
                }
                PaletteChoice::Search(_) => {}
            },
            PaletteMode::ImportTo => {
                let target = match choice {
                    PaletteChoice::Node(id) => id,
                    PaletteChoice::NewPage(title) => self.session.update(cx, |s, cx| {
                        let idx = s.ws.tree.children(ROOT).len();
                        let id = s.ws.tree.create_at(ROOT, idx, &title);
                        s.commit_structure(None, Some(Caret { node: id, offset: 0 }), None, true, true, cx);
                        id
                    }),
                    PaletteChoice::Search(_) => return,
                };
                self.overlays.update(cx, |ov, cx| ov.set_import_parent(target, cx));
            }
        }
    }

    pub(super) fn apply_context_menu_event(&mut self, ev: ContextMenuEvent, window: &mut Window, cx: &mut Context<Self>) {
        let active_np = self.page_host.read(cx).active_node_page(cx);
        let sess = self.page_host.read(cx).active_session(cx);
        match ev {
            ContextMenuEvent::ZoomIn(id) => {
                if let Some(np) = active_np {
                    if np.read(cx).ephemeral {
                        np.update(cx, |np, cx| np.open_zoom(id, true, window, cx));
                        return;
                    }
                }
                self.navigate(ShellRoute::Node(id), window, cx);
            }
            ContextMenuEvent::ExpandSubtree { ids, level } => {
                let first = ids.first().copied();
                if let Some(np) = active_np {
                    np.update(cx, |np, cx| {
                        if let Some(id) = first {
                            np.set_edit_only(Some(crate::pages::node_page::Edit::new(Target::Text(id), 0)), cx);
                        }
                        np.show_levels(level, cx);
                    });
                }
            }
            ContextMenuEvent::ToggleComplete(ids) => {
                if let Some(np) = active_np {
                    for id in ids {
                        np.update(cx, |np, cx| np.toggle_checkbox(id, cx));
                    }
                }
            }
            ContextMenuEvent::ToggleStar(id) => {
                let starred = !sess.read(cx).ws.tree.is_starred(id);
                let shortcut = keymap::hint("jump", self.config.read(cx).config());
                sess.update(cx, |s, cx| s.set_starred(id, starred, &shortcut, cx));
            }
            ContextMenuEvent::MarkSeen(ids) => {
                sess.update(cx, |s, cx| {
                    for id in ids {
                        s.mark_seen(id);
                    }
                    cx.emit(SessionEvent::DisplayPrefChanged);
                });
            }
            ContextMenuEvent::SetKind { ids, kind } => {
                if let Some(np) = active_np {
                    np.update(cx, |np, cx| {
                        if let Some(first) = ids.first().copied() {
                            np.set_edit_only(Some(crate::pages::node_page::Edit::new(Target::Text(first), 0)), cx);
                        }
                        np.set_kind_of_targets(kind, cx);
                    });
                }
            }
            ContextMenuEvent::Copy(ids) => {
                if let Some(np) = active_np {
                    np.update(cx, |np, cx| np.copy_items(&ids, cx));
                }
            }
            ContextMenuEvent::CopyLink(ids) => {
                if let Some(id) = ids.first().copied() {
                    let s = sess.read(cx);
                    let src = s.ws.tree.source(id);
                    let Some(node) = s.ws.tree.get(src) else { return };
                    let title = markup::plain_text(&node.text);
                    let link = if title.is_empty() { format!("[[{src}]]") } else { format!("[{}](#{src})", title.trim()) };
                    platform::host(cx).write_clipboard(ClipboardItem::new_string(link), cx);
                    self.show_toast(t!("toast.link_copied").to_string(), cx);
                }
            }
            ContextMenuEvent::Duplicate(ids) => {
                let count = ids.len();
                sess.update(cx, |s, cx| {
                    let mut last = None;
                    for id in ids {
                        let parent = s.ws.tree.parent(id);
                        let index = s.ws.tree.index_in_parent(id) + 1;
                        let items = s.ws.tree.to_items(&[id]);
                        let new_ids = s.ws.tree.insert_items(parent, index, &items);
                        last = new_ids.first().copied().or(last);
                    }
                    s.commit_structure(None, last.map(|node| Caret { node, offset: 0 }), None, false, true, cx);
                });
                if count > 0 {
                    self.show_toast(t!("toast.duplicated", count = count), cx);
                }
            }
            ContextMenuEvent::MoveTo(ids) => {
                let mode = if ids.is_empty() && self.overlays.read(cx).active_import().is_some() {
                    PaletteMode::ImportTo
                } else {
                    PaletteMode::MoveTo(ids)
                };
                let modal = cx.new(|cx| PaletteModal::new(mode, sess, window, cx));
                let keep_stack = self.overlays.read(cx).active_import().is_some();
                self.overlays.update(cx, |ov, cx| ov.push_palette(modal, !keep_stack, cx));
            }
            ContextMenuEvent::MirrorTo(ids) => {
                let modal = cx.new(|cx| PaletteModal::new(PaletteMode::MirrorTo(ids), sess, window, cx));
                self.overlays.update(cx, |ov, cx| ov.push_palette(modal, true, cx));
            }
            ContextMenuEvent::ExportMarkdown(ids) => {
                let s = sess.read(cx);
                let ids: Vec<NodeId> = ids.into_iter().filter(|id| s.ws.tree.contains(*id)).collect();
                let Some(node) = ids.first().and_then(|&first| s.ws.tree.get(s.ws.tree.source(first))) else { return };
                let title = markup::plain_text(&node.text);
                let items: Vec<Item> = s.ws.tree.to_items(&ids);
                let name = if title.trim().is_empty() { t!("common.untitled").to_string() } else { title.trim().to_string() };
                self.export_document_items(name, items, ExportKind::Markdown, cx);
            }
            ContextMenuEvent::ExportPackage(ids) => {
                self.pending_ops.push(PendingWindowOp::OpenExportPackage(ids));
                cx.notify();
            }
            ContextMenuEvent::Delete(ids) => {
                sess.update(cx, |s, cx| {
                    for id in ids {
                        if id != ROOT && s.ws.tree.contains(id) {
                            s.ws.tree.trash(id);
                        }
                    }
                    s.commit_structure(None, None, None, false, true, cx);
                });
            }
            ContextMenuEvent::Close => {}
        }
    }
}
