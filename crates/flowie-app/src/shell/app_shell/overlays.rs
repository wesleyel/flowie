//! Palette-choice and context-menu actions for `AppShell`.

use flowie_core::{markup, Caret, Item, NodeId, ROOT};
use gpui::{prelude::*, ClipboardItem, Context, Window};

use super::{AppShell, PendingWindowOp};
use crate::actions::keymap;
use crate::commands::{CommandHost, ExportKind, ShellRoute};
use crate::outline::node_page::structure::MoveTarget;
use crate::overlays::context_menu::ContextMenuEvent;
use crate::overlays::palette::{PaletteChoice, PaletteModal, PaletteMode};
use crate::page::OverlayRequest;
use crate::services::session::SessionEvent;
use flowie_ui::i18n::t;
use flowie_ui::platform;

impl AppShell {
    pub(super) fn apply_palette_choice(&mut self, mode: PaletteMode, choice: PaletteChoice, window: &mut Window, cx: &mut Context<Self>) {
        if let PaletteChoice::Command(target) = choice {
            if let Err(err) = crate::commands::CommandDispatcher::dispatch(&target, self, window, cx) {
                self.show_toast(err, cx);
            }
            self.sync_window_title_and_menus(window, cx);
            return;
        }
        match mode {
            PaletteMode::Commands => {}
            PaletteMode::NewPage | PaletteMode::Jump => match choice {
                PaletteChoice::Node(id) => self.navigate(ShellRoute::Node(id), window, cx),
                PaletteChoice::Search(q) => {
                    self.navigate(ShellRoute::Node(ROOT), window, cx);
                    self.page_host.update(cx, |ph, cx| {
                        ph.node_page.update(cx, |np, cx| np.search_for(&q, window, cx));
                    });
                }
                PaletteChoice::NewPage(title) => {
                    let id = self.session.update(cx, |s, cx| {
                        let idx = s.ws.tree.children(ROOT).len();
                        let id = s.ws.tree.create_at(ROOT, idx, &title);
                        s.commit_structure(None, Some(Caret::text(id, 0)), None, true, true, cx);
                        id
                    });
                    self.navigate(ShellRoute::Node(id), window, cx);
                }
                PaletteChoice::Command(_) => {}
            },
            PaletteMode::MoveTo(ids) => {
                let target = match choice {
                    PaletteChoice::Node(id) => MoveTarget::Node(id),
                    PaletteChoice::NewPage(title) => MoveTarget::NewPage(title),
                    PaletteChoice::Search(_) | PaletteChoice::Command(_) => return,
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
                    PaletteChoice::Search(_) | PaletteChoice::Command(_) => return,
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
                    s.commit_structure(before, ids.first().copied().map(|node| Caret::text(node, 0)), None, false, true, cx);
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
                PaletteChoice::Search(_) | PaletteChoice::Command(_) => {}
            },
            PaletteMode::ImportTo => {
                let target = match choice {
                    PaletteChoice::Node(id) => id,
                    PaletteChoice::NewPage(title) => self.session.update(cx, |s, cx| {
                        let idx = s.ws.tree.children(ROOT).len();
                        let id = s.ws.tree.create_at(ROOT, idx, &title);
                        s.commit_structure(None, Some(Caret::text(id, 0)), None, true, true, cx);
                        id
                    }),
                    PaletteChoice::Search(_) | PaletteChoice::Command(_) => return,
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
                if let Some(np) = active_np {
                    np.update(cx, |np, cx| np.show_subtree_levels(&ids, level, cx));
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
                let shortcut = keymap::shortcut_text("jump", self.config.read(cx).config()).unwrap_or_default();
                sess.update(cx, |s, cx| s.set_starred(id, starred, &shortcut, cx));
            }
            ContextMenuEvent::ToggleTemplate(id) => {
                sess.update(cx, |s, cx| {
                    s.toggle_template(id, cx);
                });
            }
            ContextMenuEvent::EditTemplate(id) => {
                self.open_overlay(OverlayRequest::Templates(Some(id)), window, cx);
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
                        np.set_kind_of_ids(&ids, kind, cx);
                    });
                }
            }
            ContextMenuEvent::Copy(ids) => {
                if let Some(np) = active_np {
                    np.update(cx, |np, cx| np.copy_items(&ids, cx));
                }
            }
            ContextMenuEvent::CopyPlain(ids) => {
                if let Some(np) = active_np {
                    np.update(cx, |np, cx| np.copy_items_plain(&ids, cx));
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
                    self.show_toast(t!("toast.link_copied", count = 1), cx);
                }
            }
            ContextMenuEvent::Duplicate(ids) => {
                let count = sess.update(cx, |s, cx| {
                    let copies = crate::outline::node_page::structure::duplicate_in(&mut s.ws.tree, &ids);
                    let last = copies.last().copied();
                    s.commit_structure(None, last.map(|node| Caret::text(node, 0)), None, false, true, cx);
                    copies.len()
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

#[cfg(test)]
mod tests {
    use flowie_core::{Tree, ROOT};
    use flowie_doc::Workspace;
    use gpui::TestAppContext;

    use super::*;
    use crate::command_schema::BindingTarget;
    use crate::commands::builtin::register_builtins;
    use crate::commands::{install_commands, CommandDispatcher, CommandRegistry};
    use crate::config::AppConfig;

    #[gpui::test]
    fn command_palette_executes_command_through_dispatcher_and_closes_modal(cx: &mut TestAppContext) {
        cx.update(|cx| {
            platform::install_platform(platform::create_host(), cx);
            let mut reg = CommandRegistry::new();
            register_builtins(&mut reg);
            install_commands(reg, cx);
        });

        let mut tree = Tree::new();
        let _p = tree.create_at(ROOT, 0, "Hello");
        let (tx, rx) = futures::channel::mpsc::unbounded();
        let mut cfg = AppConfig::default();
        cfg.seen_version = Some(flowie_ui::build_info::running_version().to_string());

        let (shell, vcx) = cx.add_window_view(|window, cx| {
            let mut s = AppShell::new(
                Workspace::new(tree),
                None,
                Vec::new(),
                std::path::PathBuf::from("/tmp/settings.json"),
                cfg,
                None,
                Some(tx),
                rx,
                false,
                cx,
            );
            s.attach_window(window, cx);
            s
        });
        vcx.run_until_parked();

        assert!(!shell.read_with(vcx, |s, cx| s.config.read(cx).config().sidebar_open));

        // Open Command Palette via CommandDispatcher.
        shell.update_in(vcx, |s, window, cx| {
            CommandDispatcher::dispatch(&BindingTarget::simple("app.command_palette"), s, window, cx).unwrap();
        });
        vcx.run_until_parked();

        // Filter to Toggle Sidebar and confirm.
        let palette = shell.read_with(vcx, |s, cx| s.overlays.read(cx).active_palette().cloned().expect("command palette open"));
        palette.update(vcx, |m, cx| {
            assert_eq!(m.mode, PaletteMode::Commands);
            m.set_query("toggle sidebar".into(), cx);
            assert!(!m.entries.is_empty());
            assert_eq!(m.entries[0].choice, PaletteChoice::Command(BindingTarget::simple("nav.toggle_sidebar")));
            m.confirm(cx);
        });
        vcx.run_until_parked();

        // Palette closed and sidebar toggled open via CommandDispatcher.
        shell.read_with(vcx, |s, cx| {
            assert!(s.overlays.read(cx).is_empty(), "palette should close after executing command");
            assert!(s.config.read(cx).config().sidebar_open, "nav.toggle_sidebar should have executed");
        });
    }

    fn editing_outline(cx: &mut TestAppContext, rows: usize) -> (gpui::Entity<AppShell>, &mut gpui::VisualTestContext, NodeId) {
        use crate::actions::keymap::KeymapEngine;
        use crate::outline::node_page::Target;
        let mut cfg = AppConfig::default();
        cfg.seen_version = Some(flowie_ui::build_info::running_version().into());
        cfg.fonts.ui_size = 17;
        let host = platform::create_host();
        cx.update(|cx| {
            platform::install_platform(host.clone(), cx);
            let mut reg = CommandRegistry::new();
            register_builtins(&mut reg);
            install_commands(reg, cx);
            KeymapEngine::install(&cfg, host.as_ref(), cx);
        });
        let mut tree = Tree::new();
        let row = tree.create_at(ROOT, 0, "Preserve this line");
        for i in 1..rows {
            tree.create_at(ROOT, i, "A scrollable row");
        }
        let (tx, rx) = futures::channel::mpsc::unbounded();
        let (shell, vcx) = cx.add_window_view(|window, cx| {
            let mut shell = AppShell::new(
                Workspace::new(tree),
                None,
                Vec::new(),
                std::path::PathBuf::from("/tmp/flowie-outline-type-test.json"),
                cfg,
                None,
                Some(tx),
                rx,
                false,
                cx,
            );
            shell.attach_window(window, cx);
            shell
        });
        vcx.run_until_parked();
        let page = shell.read_with(vcx, |s, cx| s.page_host.read(cx).node_page.clone());
        page.update_in(vcx, |p, window, cx| p.start_edit(Target::Text(row), 8, window, cx));
        vcx.run_until_parked();
        (shell, vcx, row)
    }

    #[gpui::test]
    fn outline_size_shortcuts_keep_the_caret_document_and_interface_size(cx: &mut TestAppContext) {
        let (shell, vcx, row) = editing_outline(cx, 1);
        let primary = if platform::is_mac_like() { "cmd" } else { "ctrl" };
        for (key, expected) in [("=", 16), ("-", 15), ("0", 0)] {
            vcx.simulate_keystrokes(&format!("{primary}-{key}"));
            vcx.run_until_parked();
            shell.read_with(vcx, |s, cx| {
                let config = s.config.read(cx).config();
                assert_eq!(config.fonts.ui_size, 17);
                assert_eq!(config.fonts.content_size, expected);
                assert_eq!(s.session.read(cx).ws.tree.node(row).text, "Preserve this line");
            });
        }
        vcx.simulate_input("!");
        vcx.run_until_parked();
        shell.read_with(vcx, |s, cx| assert_eq!(s.session.read(cx).ws.tree.node(row).text, "Preserve! this line"));
    }

    #[gpui::test]
    fn outline_size_ctrl_wheel_on_windows(cx: &mut TestAppContext) {
        check_outline_size_ctrl_wheel(cx, gpui::OperatingSystem::Windows);
    }

    #[gpui::test]
    fn outline_size_ctrl_wheel_on_linux(cx: &mut TestAppContext) {
        check_outline_size_ctrl_wheel(cx, gpui::OperatingSystem::Linux);
    }

    fn check_outline_size_ctrl_wheel(cx: &mut TestAppContext, os: gpui::OperatingSystem) {
        use gpui::{
            point, px, size, Modifiers, OperatingSystem, PlatformInfo, PlatformTarget, ScrollDelta, ScrollEvent, ScrollSource, TouchPhase,
        };

        let native = PlatformInfo { os, target: PlatformTarget::Native };
        cx.set_platform_info(native);
        let (shell, vcx, row) = editing_outline(cx, 80);
        vcx.simulate_resize(size(px(960.), px(640.)));
        let page = shell.read_with(vcx, |s, cx| s.page_host.read(cx).node_page.clone());
        page.update(vcx, |p, cx| p.select_left(cx));
        vcx.run_until_parked();
        let (position, top) = page.read_with(vcx, |p, _| (p.list.viewport_bounds().center(), p.list.logical_scroll_top()));
        let up = ScrollEvent { position, delta: ScrollDelta::Lines(point(0., 3.)), modifiers: Modifiers::control(), ..Default::default() };
        let check = |vcx: &mut gpui::VisualTestContext, event: ScrollEvent, expected| {
            vcx.simulate_event(event);
            vcx.run_until_parked();
            shell.read_with(vcx, |s, cx| {
                let config = s.config.read(cx).config();
                assert_eq!(config.fonts.content_size, expected);
                assert_eq!(config.fonts.ui_size, 17);
                assert_eq!(s.session.read(cx).ws.tree.node(row).text, "Preserve this line");
            });
        };
        for info in [PlatformInfo { target: PlatformTarget::Web, ..native }, PlatformInfo { os: OperatingSystem::Mac, ..native }] {
            vcx.set_platform_info(info);
            check(vcx, up.clone(), 0);
        }
        vcx.set_platform_info(native);
        for event in [
            ScrollEvent { position: point(px(1.), px(1.)), ..up.clone() },
            ScrollEvent { modifiers: Modifiers::default(), ..up.clone() },
            ScrollEvent { modifiers: Modifiers { alt: true, ..up.modifiers }, ..up.clone() },
            ScrollEvent { modifiers: Modifiers { shift: true, ..up.modifiers }, ..up.clone() },
            ScrollEvent { source: ScrollSource::Touch, ..up.clone() },
            ScrollEvent { touch_phase: TouchPhase::Ended, ..up.clone() },
            ScrollEvent { delta: ScrollDelta::Lines(point(1., 0.)), ..up.clone() },
            ScrollEvent { delta: ScrollDelta::Lines(point(1., 3.)), ..up.clone() },
            ScrollEvent { delta: ScrollDelta::Lines(point(0., 0.25)), ..up.clone() },
            ScrollEvent { delta: ScrollDelta::Pixels(point(px(0.), px(3.))), ..up.clone() },
        ] {
            check(vcx, event, 0);
        }

        // A single notch can report multiple lines on either platform.
        check(vcx, up.clone(), 16);
        let down = ScrollEvent { delta: ScrollDelta::Lines(point(0., -3.)), ..up.clone() };
        for expected in [15, 14, 13, 12, 12] {
            check(vcx, down.clone(), expected);
        }
        for expected in (13..=24).chain([24]) {
            check(vcx, up.clone(), expected);
        }
        page.update_in(vcx, |p, window, _| {
            assert!(p.focus.is_focused(window));
            assert_eq!(p.edit.as_ref().unwrap().sel, 7..8);
            assert_eq!(p.list.logical_scroll_top(), top);
            assert!(!p.wheel.running());
        });
        vcx.simulate_input("!");
        vcx.run_until_parked();
        shell.read_with(vcx, |s, cx| assert_eq!(s.session.read(cx).ws.tree.node(row).text, "Preserv! this line"));
    }

    #[gpui::test]
    fn reading_find_keys_visit_matches_not_ancestors_and_wrap_without_editing(cx: &mut TestAppContext) {
        use flowie_ui::ui::anim::Channel;

        let (shell, vcx, parent) = editing_outline(cx, 1);
        let (page, session) = shell.read_with(vcx, |s, cx| (s.page_host.read(cx).node_page.clone(), s.session.clone()));
        let (a, b, c, revision) = session.update(vcx, |s, _| {
            let tree = &mut s.ws.tree;
            let a = tree.create_at(parent, 0, "hit red");
            let b = tree.create_at(parent, 1, "hit blue");
            let c = tree.create_at(parent, 2, "hit blue");
            tree.take_journal();
            (a, b, c, tree.revision())
        });
        page.update(vcx, |p, cx| p.refresh_reset(cx));
        shell.update_in(vcx, |s, window, cx| {
            CommandDispatcher::dispatch(&BindingTarget::simple("outline.reading_mode"), s, window, cx).unwrap();
        });
        vcx.run_until_parked();
        let (find, next, prev) =
            if platform::is_mac_like() { ("cmd-f", "cmd-g", "cmd-shift-g") } else { ("ctrl-f", "ctrl-g", "ctrl-shift-g") };
        let search = |vcx: &mut gpui::VisualTestContext, term: &str| {
            vcx.simulate_keystrokes(find);
            vcx.run_until_parked();
            vcx.simulate_input(term);
            vcx.run_until_parked();
            page.read_with(vcx, |p, _| assert_eq!(p.model.query, term));
        };
        let visit = |vcx: &mut gpui::VisualTestContext, key: &str| {
            // A previous flash can still be animating when the next shortcut arrives.
            page.update(vcx, |p, _| p.anims.clear());
            vcx.simulate_keystrokes(key);
            vcx.run_until_parked();
            shell.read_with(vcx, |s, cx| {
                let p = page.read(cx);
                assert!(p.reading_mode && p.edit.is_none() && p.model.block.is_none());
                let ws = &session.read(cx).ws;
                assert_eq!(ws.tree.revision(), revision);
                assert!(!ws.history.can_undo() && !ws.history.can_redo());
                let flashed = [parent, a, b, c].into_iter().filter(|&id| p.anims.t(id, Channel::Flash).is_some()).collect::<Vec<_>>();
                (flashed, s.toast.clone())
            })
        };

        search(vcx, "hit");
        page.read_with(vcx, |p, _| assert_eq!(p.model.rows.iter().map(|r| r.id).collect::<Vec<_>>(), [parent, a, b, c]));
        let first = visit(vcx, "enter").0;
        let steps = [next, next, next, prev].map(|key| visit(vcx, key));
        let expected = [(b, 2), (c, 3), (a, 1), (c, 3)].map(|(id, index)| (vec![id], Some(t!("toast.match", index = index, total = 3))));
        assert_eq!((first, steps), (vec![a], expected));

        vcx.simulate_keystrokes("escape");
        vcx.run_until_parked();
        page.read_with(vcx, |p, _| assert!(p.model.query.is_empty()));
        search(vcx, "blue");
        // Leave the field without submitting. Previous starts at the last new hit, not before the old cursor.
        page.update_in(vcx, |p, window, cx| window.focus(&p.focus, cx));
        vcx.run_until_parked();
        assert_eq!(visit(vcx, prev), (vec![c], Some(t!("toast.match", index = 2, total = 2))));
    }

    #[gpui::test]
    fn editing_find_keys_visit_first_hit_but_keep_empty_enter_on_first_row(cx: &mut TestAppContext) {
        let (shell, vcx, parent) = editing_outline(cx, 1);
        let (page, session) = shell.read_with(vcx, |s, cx| (s.page_host.read(cx).node_page.clone(), s.session.clone()));
        let hit = session.update(vcx, |s, _| {
            let hit = s.ws.tree.create_at(parent, 0, "child needle");
            s.ws.tree.take_journal();
            hit
        });
        page.update(vcx, |p, cx| p.refresh_reset(cx));
        let find = if platform::is_mac_like() { "cmd-f" } else { "ctrl-f" };
        for (term, expected) in [("", parent), ("needle", hit)] {
            vcx.simulate_keystrokes(find);
            vcx.run_until_parked();
            if !term.is_empty() {
                vcx.simulate_input(term);
                vcx.run_until_parked();
            }
            vcx.simulate_keystrokes("enter");
            vcx.run_until_parked();
            page.read_with(vcx, |p, cx| {
                assert_eq!(p.model.query, term);
                assert_eq!(p.editing_node(), Some(expected));
                let end = session.read(cx).ws.tree.node(expected).text.len();
                assert_eq!(p.edit.as_ref().unwrap().sel, end..end);
                assert_eq!(session.read(cx).ws.tree.len(), 2);
            });
        }
    }

    #[gpui::test]
    fn enter_and_escape_keystrokes_in_palette_jump_search_and_settings_never_leak_to_outline(cx: &mut TestAppContext) {
        use crate::actions::keymap::KeymapEngine;
        use crate::command_schema::SettingsTabId;
        use crate::outline::node_page::Target;
        use crate::page::PageRoute;

        let mut cfg = AppConfig::default();
        cfg.seen_version = Some(flowie_ui::build_info::running_version().to_string());
        let host_plat = platform::create_host();
        cx.update(|cx| {
            platform::install_platform(host_plat.clone(), cx);
            let mut reg = CommandRegistry::new();
            register_builtins(&mut reg);
            install_commands(reg, cx);
            KeymapEngine::install(&cfg, host_plat.as_ref(), cx);
        });

        let mut tree = Tree::new();
        let row1 = tree.create_at(ROOT, 0, "HelloWorld");
        let row2 = tree.create_at(ROOT, 1, "SecondTarget");
        let (tx, rx) = futures::channel::mpsc::unbounded();

        let (shell, vcx) = cx.add_window_view(|window, cx| {
            let mut s = AppShell::new(
                Workspace::new(tree),
                None,
                Vec::new(),
                std::path::PathBuf::from("/tmp/settings-isolation.json"),
                cfg,
                None,
                Some(tx),
                rx,
                false,
                cx,
            );
            s.attach_window(window, cx);
            s
        });
        vcx.run_until_parked();

        // Put caret right in the middle of "HelloWorld" (`Hello|World`, offset 5).
        let np = shell.read_with(vcx, |s, cx| s.page_host.read(cx).node_page.clone());
        np.update_in(vcx, |p, window, cx| {
            p.start_edit(Target::Text(row1), 5, window, cx);
        });
        vcx.run_until_parked();

        // 1. Command Palette + real `enter` keystroke must NOT split "HelloWorld".
        shell.update_in(vcx, |s, window, cx| {
            CommandDispatcher::dispatch(&BindingTarget::simple("app.command_palette"), s, window, cx).unwrap();
        });
        vcx.run_until_parked();
        let pal = shell.read_with(vcx, |s, cx| s.overlays.read(cx).active_palette().cloned().unwrap());
        pal.update(vcx, |m, cx| m.set_query("toggle sidebar".into(), cx));
        vcx.run_until_parked();
        vcx.simulate_keystrokes("enter");
        vcx.run_until_parked();

        shell.read_with(vcx, |s, cx| {
            assert!(s.overlays.read(cx).is_empty());
            assert!(s.config.read(cx).config().sidebar_open);
            let sess = s.session.read(cx);
            assert_eq!(sess.ws.tree.children(ROOT).len(), 2, "Enter in Command Palette must not split active bullet");
            assert_eq!(sess.ws.tree.node(row1).text, "HelloWorld");
        });

        // 2. Quick Jump (`nav.jump`) + real `enter` keystroke must NOT split "HelloWorld".
        np.update_in(vcx, |p, window, cx| {
            p.start_edit(Target::Text(row1), 5, window, cx);
        });
        shell.update_in(vcx, |s, window, cx| {
            CommandDispatcher::dispatch(&BindingTarget::simple("nav.jump"), s, window, cx).unwrap();
        });
        vcx.run_until_parked();
        let jump_pal = shell.read_with(vcx, |s, cx| s.overlays.read(cx).active_palette().cloned().unwrap());
        jump_pal.update(vcx, |m, cx| m.set_query("SecondTarget".into(), cx));
        vcx.run_until_parked();
        vcx.simulate_keystrokes("enter");
        vcx.run_until_parked();

        shell.read_with(vcx, |s, cx| {
            let sess = s.session.read(cx);
            assert_eq!(sess.ws.tree.node(row1).text, "HelloWorld", "Enter in Quick Jump must not split active bullet");
            assert_eq!(sess.ws.tree.node(row2).text, "SecondTarget");
        });

        // 3. Page search (`search.find`): Enter focuses first match without splitting; Escape clears search.
        shell.update_in(vcx, |s, window, cx| {
            s.page_host.update(cx, |ph, cx| ph.navigate(PageRoute::Node(ROOT), Some(window), cx));
        });
        vcx.run_until_parked();
        np.update_in(vcx, |p, window, cx| {
            p.search_for("SecondTarget", window, cx);
        });
        vcx.run_until_parked();
        vcx.simulate_keystrokes("enter");
        vcx.run_until_parked();
        shell.read_with(vcx, |s, cx| {
            assert_eq!(s.session.read(cx).ws.tree.children(ROOT).len(), 2, "Enter in page search must not split matched bullet");
        });
        np.update_in(vcx, |p, window, cx| p.find(window, cx));
        vcx.run_until_parked();
        vcx.simulate_keystrokes("escape");
        vcx.run_until_parked();
        assert_eq!(np.read_with(vcx, |p, _| p.model.query.clone()), "");

        // 4. Settings search: 1st Escape clears query; 2nd Escape unfocuses search box; 3rd Escape exits Settings.
        shell.update_in(vcx, |s, window, cx| {
            s.page_host.update(cx, |ph, cx| ph.navigate(PageRoute::Settings(SettingsTabId::General), Some(window), cx));
        });
        vcx.run_until_parked();
        // `cmd-f` / `ctrl-f` must work directly on Settings via the `"Page"` key context.
        let find_chord = if platform::is_mac_like() { "cmd-f" } else { "ctrl-f" };
        vcx.simulate_keystrokes(find_chord);
        vcx.run_until_parked();
        vcx.simulate_input("theme");
        vcx.run_until_parked();

        vcx.simulate_keystrokes("escape");
        vcx.run_until_parked();
        let route1 = shell.read_with(vcx, |s, cx| s.page_host.read(cx).active_route(cx));
        assert!(matches!(route1, PageRoute::Settings(_)));

        vcx.simulate_keystrokes("escape");
        vcx.run_until_parked();
        let route2 = shell.read_with(vcx, |s, cx| s.page_host.read(cx).active_route(cx));
        assert!(matches!(route2, PageRoute::Settings(_)));

        vcx.simulate_keystrokes("escape");
        vcx.run_until_parked();
        let route3 = shell.read_with(vcx, |s, cx| s.page_host.read(cx).active_route(cx));
        assert!(matches!(route3, PageRoute::Node(_)));
    }

    #[gpui::test]
    fn mcp_compact_read_projects_stable_links_and_pages_without_changing_the_outline(cx: &mut TestAppContext) {
        use crate::config::AgentMode;
        use flowie_core::{tree::virtual_id, Node};
        use serde_json::{json, Value};

        cx.update(|cx| {
            platform::install_platform(platform::create_host(), cx);
            let mut reg = CommandRegistry::new();
            register_builtins(&mut reg);
            install_commands(reg, cx);
        });
        let mut tree = Tree::new();
        let source = NodeId(0x3f9a1c2d_3e4f4567_89abcdef_01234567);
        let mirror = NodeId(0x3f9aff2d_3e4f4567_89abcdef_01234567);
        let mut bullet = Node::new(source, ROOT, tree.rank_at(ROOT, 0));
        bullet.text = "Review outline".into();
        bullet.note = "Private note".into();
        tree.put(bullet);
        let mut copy = Node::new(mirror, ROOT, tree.rank_at(ROOT, 1));
        copy.mirror = source;
        copy.collapsed = true;
        tree.put(copy);
        let child = NodeId(0x4abcde00_00004000_80000000_00000001);
        let mut section = Node::new(child, source, tree.rank_at(source, 0));
        section.text = "Section".into();
        tree.put(section);
        let leaf = NodeId(0x5abcde00_00004000_80000000_00000002);
        tree.put(Node::new(leaf, child, tree.rank_at(child, 0)));
        let projected = virtual_id(mirror, child);
        tree.add_virtuals([(projected, child)]);
        let deleted = NodeId(2);
        let hidden = NodeId(3);
        tree.put(Node::new(deleted, ROOT, tree.rank_at(ROOT, 2)));
        tree.put(Node::new(hidden, deleted, tree.rank_at(deleted, 0)));
        tree.trash(deleted);
        tree.star_at(mirror, 0);
        tree.take_journal();

        let dir = tempfile::tempdir().unwrap();
        let mut cfg = AppConfig::default();
        cfg.agent = AgentMode::ReadOnly;
        cfg.seen_version = Some(flowie_ui::build_info::running_version().into());
        let (tx, rx) = futures::channel::mpsc::unbounded();
        let (shell, vcx) = cx.add_window_view(|window, cx| {
            let mut s =
                AppShell::new(Workspace::new(tree), None, Vec::new(), dir.path().join("settings.json"), cfg, None, Some(tx), rx, false, cx);
            s.attach_window(window, cx);
            s
        });
        vcx.run_until_parked();
        shell.update(vcx, |s, cx| {
            let revision = s.session.read(cx).ws.tree.revision();
            let zoom = s.page_host.read(cx).current_zoom(cx);
            let read = |s: &mut AppShell, p, cx: &mut Context<AppShell>| s.handle_agent("read", &p, None, cx);
            let outline = read(s, json!({"ids":[source, mirror], "format":"outline"}), cx).unwrap();
            assert!(outline.contains("[id:3f9a1c]") && outline.contains("Private note") && outline.contains("\n---\n\n"));
            let page = |s: &mut AppShell, p, cx: &mut Context<AppShell>| -> Value {
                let out = read(s, p, cx).unwrap();
                assert!(out.len() <= 64 * 1024);
                serde_json::from_str(&out).unwrap()
            };
            let default_page = page(s, json!({}), cx);
            assert_eq!(default_page["rows"][0], json!({"id":"3f9a1","text":"Review outline"}));
            s.session.update(cx, |sess, _| sess.saved_searches = vec!["is:todo".into()]);
            let stars = page(s, json!({"starred":true, "fields":[]}), cx);
            assert_eq!(stars["rows"], json!([{"id":"3f9af"}]));
            assert_eq!(stars["saved_searches"], json!(["is:todo"]));
            let home = page(s, json!({"fields": []}), cx);
            let version = home["revision"].as_str().unwrap();
            assert_eq!(home["rows"], json!([{"id":"3f9a1"}, {"id":"3f9af"}]));
            assert_eq!(page(s, json!({"query":"Review"}), cx)["rows"], json!([{"id":"3f9a1","text":"Review outline"}]));
            let urls = page(s, json!({"ids":["id:3F9A1C", "3f9af", source], "fields":["url"]}), cx);
            assert_eq!(
                urls["rows"],
                json!([
                    {"id":"3f9a1","url":format!("flowie://node/{source}")},
                    {"id":"3f9af","url":format!("flowie://node/{mirror}")}
                ])
            );
            let all = page(s, json!({"query":"Review", "fields":["url"], "expand":"all"}), cx);
            assert_eq!(all["rows"][0]["url"], format!("flowie://node/{source}?expand=all"));
            let fields = ["note", "kind", "children", "parent", "path", "completed", "collapsed", "url"];
            let info = page(s, json!({"id":"3f9af", "fields":fields, "expand":"none"}), cx);
            assert_eq!(
                info["rows"],
                json!([{
                    "id":"3f9af", "url":format!("flowie://node/{mirror}?expand=none"), "note":"Private note",
                    "kind":"bullet", "children":1, "parent":"home", "path":"Home", "completed":false, "collapsed":true
                }])
            );
            // The later root needs more depth than the first encounter of its child.
            let mut req = json!({"ids":[source, child], "fields":[], "depth":1, "limit":2});
            let first = page(s, req.clone(), cx);
            assert_eq!(first["rows"], json!([{"id":"3f9a1"}, {"id":"4abc"}]));
            assert_eq!(first["next_offset"], 2);
            req["offset"] = first["next_offset"].clone();
            assert!(read(s, req.clone(), cx).is_err());
            req["if_revision"] = json!(version);
            let last = page(s, req.clone(), cx);
            assert_eq!(last["rows"], json!([{"id":"5abc"}]));
            assert!(last.get("next_offset").is_none());
            let ambiguous = read(s, json!({"id":"3f9a","fields":[]}), cx).unwrap_err();
            assert!(ambiguous.contains("ambiguous"), "{ambiguous}");
            for id in [json!(projected), json!(deleted), json!(hidden), json!(NodeId(4)), json!(1), json!("2099-12-15"), json!("3f9a-1c")] {
                assert!(read(s, json!({"id":id,"fields":["url"]}), cx).is_err(), "{id}");
            }
            for bad in [
                json!({"fields":["note","note"]}),
                json!({"fields":["bad"]}),
                json!({"fields":null}),
                json!({"starred":false}),
                json!({"starred":true, "id":"current"}),
                json!({"query":""}),
                json!({"fields":[], "ids":[]}),
                json!({"fields":[], "depth":21}),
                json!({"fields":[], "limit":501}),
                json!({"fields":[], "id":source, "query":"Review"}),
                json!({"fields":[], "expand":"all"}),
                json!({"fields":["url"], "expand":"full"}),
                json!({"fields":["url"], "expand":null}),
                json!({"fields":[], "format":"outline"}),
            ] {
                assert!(read(s, bad.clone(), cx).is_err(), "{bad}");
            }
            assert_eq!(s.session.read(cx).ws.tree.revision(), revision);
            assert_eq!(s.page_host.read(cx).current_zoom(cx), zoom);
            s.session.update(cx, |sess, _| sess.ws.tree.set_text(child, "Edited"));
            let stale = read(s, req, cx).unwrap_err();
            assert!(stale.contains("revision"), "{stale}");
            // JSON escaping can push two otherwise short notes over the wire budget.
            s.session.update(cx, |sess, _| sess.ws.tree.set_note(source, &"\"".repeat(18_000)));
            let bounded = page(s, json!({"fields":["note"]}), cx);
            assert_eq!(bounded["next_offset"], 1);
            assert_eq!(bounded["rows"][0]["note"].as_str().unwrap().len(), 18_000);
            s.session.update(cx, |sess, _| sess.ws.tree.set_note(source, &"\"".repeat(33_000)));
            let large = read(s, json!({"id":source, "fields":["note"]}), cx).unwrap_err();
            assert!(large.contains("3f9a1") && large.contains("outline"), "{large}");
            assert_eq!(page(s, json!({"id":source, "fields":[]}), cx)["rows"], json!([{"id":"3f9a1"}]));
            s.config.update(cx, |store, cx| store.update_mut(cx, |c| c.agent = AgentMode::Off));
            let error = read(s, json!({"fields":["url"]}), cx).unwrap_err();
            assert!(error.contains("turned off"), "{error}");
        });
    }

    #[gpui::test]
    fn mcp_outline_md_creates_mirrors_anchors_and_applies_a_patch(cx: &mut TestAppContext) {
        use flowie_core::{BlockKind, ROOT};

        let mut cfg = AppConfig::default();
        cfg.agent = crate::config::AgentMode::ReadWrite;
        cfg.seen_version = Some(flowie_ui::build_info::running_version().to_string());
        let host_plat = platform::create_host();
        cx.update(|cx| {
            platform::install_platform(host_plat.clone(), cx);
            let mut reg = CommandRegistry::new();
            register_builtins(&mut reg);
            install_commands(reg, cx);
        });

        let mut tree = Tree::new();
        let a = tree.create_at(ROOT, 0, "Alpha");
        tree.take_journal();
        let (tx, rx) = futures::channel::mpsc::unbounded();
        let (shell, vcx) = cx.add_window_view(|window, cx| {
            let mut s = AppShell::new(
                Workspace::new(tree),
                None,
                Vec::new(),
                std::path::PathBuf::from("/tmp/settings-outline-md.json"),
                cfg,
                None,
                Some(tx),
                rx,
                false,
                cx,
            );
            s.attach_window(window, cx);
            s
        });
        vcx.run_until_parked();

        // create: a mirror, an anchored child and a labelled starred bullet in one document.
        let markdown = format!("- 镜像  [mirror:{a}, id:m1]\n- [at:{a}]\n  - 新子条目  [star]\n");
        shell.update(vcx, |s, cx| {
            let params = serde_json::json!({ "markdown": markdown, "parent": "home" });
            let reply = s.handle_agent("create", &params, None, cx).unwrap();
            assert!(reply.contains("$m1"), "labels come back: {reply}");
        });
        let (mirror, child) = shell.read_with(vcx, |s, cx| {
            let t = &s.session.read(cx).ws.tree;
            let kids: Vec<_> = t.children(ROOT).to_vec();
            assert_eq!(kids.len(), 2, "Alpha and the mirror; the anchored child went under Alpha: {kids:?}");
            (kids[1], t.children(a)[0])
        });
        shell.read_with(vcx, |s, cx| {
            let t = &s.session.read(cx).ws.tree;
            assert_eq!(t.node(mirror).mirror, a);
            assert!(t.is_starred(child));
        });

        // patch: rename, star and reparent in one atomic edit, addressed by short id.
        shell.update(vcx, |s, cx| {
            let markdown =
                format!("---\noutline-md: 1\nmode: patch\n---\n\n- [at:{mirror}] 改后的镜像\n- [at:{child}, star, collapsed, kind:h2]\n");
            let params = serde_json::json!({ "markdown": markdown });
            let reply = s.handle_agent("patch", &params, None, cx).unwrap();
            assert!(reply.contains("Applied 2 edits"), "{reply}");
        });
        shell.read_with(vcx, |s, cx| {
            let t = &s.session.read(cx).ws.tree;
            assert_eq!(t.node(a).text, "改后的镜像", "patch text lands on the mirror's source");
            assert_eq!(t.kind(child), BlockKind::H2);
            assert!(t.node(child).collapsed);
        });

        // A patch whose target is missing changes nothing at all.
        shell.update(vcx, |s, cx| {
            let before = s.session.read(cx).ws.tree.node(a).text.clone();
            let markdown = "---\nmode: patch\n---\n\n- [at:ffffff] 不该生效\n";
            let params = serde_json::json!({ "markdown": markdown });
            assert!(s.handle_agent("patch", &params, None, cx).is_err());
            assert_eq!(s.session.read(cx).ws.tree.node(a).text, before);
        });

        // current reports whether the agent may read images from a folder, and omits custom instructions when blank.
        shell.update(vcx, |s, cx| {
            let reply = s.handle_agent("current", &serde_json::json!({}), None, cx).unwrap();
            assert!(reply.contains("Images: no folder set"), "{reply}");
            assert!(!reply.contains("User instructions:"), "{reply}");

            s.config.update(cx, |store, cx| {
                store.update_mut(cx, |c| c.agent_instructions = "  Always read Inbox first.\nAsk before deleting. ".into());
            });
            let reply_with_rules = s.handle_agent("current", &serde_json::json!({}), None, cx).unwrap();
            assert!(reply_with_rules.contains("User instructions:\nAlways read Inbox first.\nAsk before deleting."), "{reply_with_rules}");
        });

        // read(format: "outline") round-trips the tags.
        shell.update(vcx, |s, cx| {
            let params = serde_json::json!({ "id": a.to_string(), "format": "outline", "depth": 2 });
            let out = s.handle_agent("read", &params, None, cx).unwrap();
            assert!(out.contains("[id:"), "{out}");
            assert!(out.contains("star"), "{out}");
            assert!(out.contains("# 改后的镜像"), "kinds stay visible in the body: {out}");
        });
    }

    #[gpui::test]
    fn context_menu_set_kind_preserves_multi_selection_code_links_disabled_and_mcp_syncs_links(cx: &mut TestAppContext) {
        use crate::outline::node_page::{BlockSel, Target};
        use flowie_core::BlockKind;

        let mut cfg = AppConfig::default();
        cfg.agent = crate::config::AgentMode::ReadWrite;
        cfg.seen_version = Some(flowie_ui::build_info::running_version().to_string());
        let host_plat = platform::create_host();
        cx.update(|cx| {
            platform::install_platform(host_plat.clone(), cx);
            let mut reg = CommandRegistry::new();
            register_builtins(&mut reg);
            install_commands(reg, cx);
        });

        let mut tree = Tree::new();
        let a = tree.create_at(ROOT, 0, "Alpha");
        let b = tree.create_at(ROOT, 1, "Beta");
        let linker = tree.create_at(ROOT, 2, &format!("See [Alpha](flowie:{a})"));
        let code = tree.create_at(ROOT, 3, "let x = 1;");
        tree.set_kind(code, BlockKind::Code);
        tree.take_journal();

        let (tx, rx) = futures::channel::mpsc::unbounded();
        let (shell, vcx) = cx.add_window_view(|window, cx| {
            let mut s = AppShell::new(
                Workspace::new(tree),
                None,
                Vec::new(),
                std::path::PathBuf::from("/tmp/settings-cross-layer.json"),
                cfg,
                None,
                Some(tx),
                rx,
                false,
                cx,
            );
            s.attach_window(window, cx);
            s
        });
        vcx.run_until_parked();

        // 1. ContextMenuEvent::SetKind updates all ids without wiping multi-selection.
        let np = shell.read_with(vcx, |s, cx| s.page_host.read(cx).node_page.clone());
        np.update(vcx, |p, cx| {
            p.set_block_only(Some(BlockSel { anchor: a, head: b }), cx);
        });
        shell.update_in(vcx, |s, window, cx| {
            s.apply_context_menu_event(ContextMenuEvent::SetKind { ids: vec![a, b], kind: BlockKind::Todo }, window, cx);
        });
        vcx.run_until_parked();
        shell.read_with(vcx, |s, cx| {
            let t = &s.session.read(cx).ws.tree;
            assert_eq!(t.kind(a), BlockKind::Todo);
            assert_eq!(t.kind(b), BlockKind::Todo);
        });
        assert_eq!(np.read_with(vcx, |p, _| p.model.block), Some(BlockSel { anchor: a, head: b }));

        // 2. format.link and format.link_to_bullet are disabled on Code Target::Text, enabled on Code Target::Note.
        np.update_in(vcx, |p, window, cx| p.start_edit(Target::Text(code), 0, window, cx));
        shell.read_with(vcx, |s, cx| {
            let reg = crate::commands::commands(cx);
            assert!(!reg.evaluate(&BindingTarget::simple("format.link"), s, cx).enabled);
            assert!(!reg.evaluate(&BindingTarget::simple("format.link_to_bullet"), s, cx).enabled);
        });
        np.update_in(vcx, |p, window, cx| p.start_edit(Target::Note(code), 0, window, cx));
        shell.read_with(vcx, |s, cx| {
            let reg = crate::commands::commands(cx);
            assert!(reg.evaluate(&BindingTarget::simple("format.link"), s, cx).enabled);
            assert!(reg.evaluate(&BindingTarget::simple("format.link_to_bullet"), s, cx).enabled);
        });

        // 3. MCP update text edit syncs default link labels on backlinkers.
        shell.update(vcx, |s, cx| {
            let params = serde_json::json!({ "id": a.to_string(), "text": "Alpha Renamed" });
            s.handle_agent("update", &params, None, cx).unwrap();
        });
        shell.read_with(vcx, |s, cx| {
            let t = &s.session.read(cx).ws.tree;
            assert_eq!(t.node(linker).text, format!("See [Alpha Renamed](flowie:{a})"));
        });
    }

    #[gpui::test]
    fn mcp_read_image_works_in_read_only_mode_handles_mirrors_svg_and_missing_files(cx: &mut TestAppContext) {
        use crate::agent::Reply;
        use crate::config::AgentMode;
        use flowie_core::images::ImageDir;
        use flowie_core::BlockKind;

        let dir = std::env::temp_dir().join(format!("flowie-read-image-test-{}", uuid::Uuid::new_v4().simple()));
        let img_dir = ImageDir::new(dir.join("images"));

        // Minimal valid 2x2 PNG bytes encoded via `image`.
        let mut png_bytes = Vec::new();
        {
            use image::{ColorType, ImageEncoder};
            let pixels = [255u8, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255];
            image::codecs::png::PngEncoder::new(&mut png_bytes).write_image(&pixels, 2, 2, ColorType::Rgba8.into()).unwrap();
        }
        let png_info = img_dir.put(&png_bytes).unwrap();
        let svg_bytes = b"<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"120\" height=\"60\"><rect width=\"120\" height=\"60\"/></svg>";
        let svg_info = img_dir.put(svg_bytes).unwrap();

        let mut tree = Tree::new();
        let plain = tree.create_at(ROOT, 0, "Plain text bullet");
        let img_node = tree.create_at(ROOT, 1, "Logo preview");
        {
            let mut n = tree.node(img_node).clone();
            n.kind = BlockKind::Image;
            n.image = png_info.name.clone();
            tree.put(n);
        }
        let mirror_img = tree.create_mirror(img_node, ROOT, 2).unwrap();
        let svg_node = tree.create_at(ROOT, 3, "Vector chart");
        {
            let mut n = tree.node(svg_node).clone();
            n.kind = BlockKind::Image;
            n.image = svg_info.name.clone();
            tree.put(n);
        }
        let missing_node = tree.create_at(ROOT, 4, "Pending sync");
        {
            let mut n = tree.node(missing_node).clone();
            n.kind = BlockKind::Image;
            n.image = format!("{}.png", "a".repeat(64));
            tree.put(n);
        }
        tree.take_journal();

        let mut ws = Workspace::new(tree);
        ws.image_dir = Some(img_dir);
        ws.record_blob(png_info);
        ws.record_blob(svg_info);

        let mut cfg = AppConfig::default();
        cfg.agent = AgentMode::ReadOnly;
        cfg.agent_image_folder = None;
        cfg.seen_version = Some(flowie_ui::build_info::running_version().to_string());
        let host_plat = platform::create_host();
        cx.update(|cx| {
            platform::install_platform(host_plat.clone(), cx);
            let mut reg = CommandRegistry::new();
            register_builtins(&mut reg);
            install_commands(reg, cx);
        });

        let (tx, rx) = futures::channel::mpsc::unbounded();
        let (shell, vcx) = cx.add_window_view(|window, cx| {
            let mut s = AppShell::new(ws, None, Vec::new(), dir.join("settings.json"), cfg, None, Some(tx), rx, false, cx);
            s.attach_window(window, cx);
            s
        });
        vcx.run_until_parked();

        // A compact read discovers images without downloading them. Outline MD retains the stored names.
        shell.update(vcx, |s, cx| {
            let out = s.handle_agent("read", &serde_json::json!({ "fields": ["kind"] }), None, cx).unwrap();
            let page: serde_json::Value = serde_json::from_str(&out).unwrap();
            assert_eq!(page["rows"].as_array().unwrap().iter().filter(|row| row["kind"] == "image").count(), 4);
            let outline = s.handle_agent("read", &serde_json::json!({ "depth": 2, "format": "outline" }), None, cx).unwrap();
            assert!(outline.contains("image:"), "{outline}");
        });

        // `read_image` works in ReadOnly mode without an image folder, resolves mirrors, and returns text + image blocks.
        shell.update(vcx, |s, cx| {
            let Reply::Content(blocks) = s
                .handle_agent_reply(
                    "read_image",
                    &serde_json::json!({ "ids": [mirror_img.to_string(), svg_node.to_string()] }),
                    None,
                    None,
                    cx,
                )
                .unwrap()
            else {
                panic!("expected structured content reply");
            };
            assert_eq!(blocks.len(), 4, "raster and svg each produce text+image by default: {blocks:?}");
            assert_eq!(blocks[0]["type"], "text");
            assert!(blocks[0]["text"].as_str().unwrap().contains("Logo preview"));
            assert_eq!(blocks[1]["type"], "image");
            assert_eq!(blocks[1]["mimeType"], "image/png");
            assert_eq!(blocks[1]["data"], crate::agent::image_codec::base64_encode(&png_bytes));
            assert_eq!(blocks[2]["type"], "text");
            assert!(blocks[2]["text"].as_str().unwrap().contains("Vector chart"));
            assert!(blocks[2]["text"].as_str().unwrap().contains("image/svg+xml"));
            assert_eq!(blocks[3]["type"], "image");
            assert_eq!(blocks[3]["mimeType"], "image/png");

            // `include_source: true` keeps the rasterized PNG and appends the SVG XML source text block.
            let Reply::Content(svg_with_src) = s
                .handle_agent_reply(
                    "read_image",
                    &serde_json::json!({ "id": svg_node.to_string(), "include_source": true }),
                    None,
                    None,
                    cx,
                )
                .unwrap()
            else {
                panic!("expected structured content reply");
            };
            assert_eq!(svg_with_src.len(), 3, "svg with include_source produces text+image+xml: {svg_with_src:?}");
            assert_eq!(svg_with_src[1]["type"], "image");
            assert_eq!(svg_with_src[1]["mimeType"], "image/png");
            assert_eq!(svg_with_src[2]["type"], "text");
            assert!(svg_with_src[2]["text"].as_str().unwrap().contains("<rect"));

            // Non-image bullet and missing file both return actionable errors.
            assert!(s.handle_agent_reply("read_image", &serde_json::json!({ "id": plain.to_string() }), None, None, cx).is_err());
            let missing_err =
                s.handle_agent_reply("read_image", &serde_json::json!({ "id": missing_node.to_string() }), None, None, cx).unwrap_err();
            assert!(missing_err.contains("missing"), "{missing_err}");
        });

        // Off mode blocks `read_image`.
        shell.update(vcx, |s, cx| {
            s.config.update(cx, |store, cx| store.update_mut(cx, |c| c.agent = AgentMode::Off));
            let err = s.handle_agent_reply("read_image", &serde_json::json!({ "id": img_node.to_string() }), None, None, cx).unwrap_err();
            assert!(err.contains("turned off"), "{err}");
        });

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[gpui::test]
    fn reading_find_keys_visit_note_hit_not_expanded_mirror_with_reduced_motion(cx: &mut TestAppContext) {
        use flowie_core::SearchRole;
        use flowie_ui::ui::anim::Channel;
        use flowie_ui::ui::theme::ActiveTheme;
        use gpui::Background;

        let (shell, vcx, parent) = editing_outline(cx, 1);
        vcx.update(|_, cx| cx.set_reduce_motion(true));
        let (page, session) = shell.read_with(vcx, |s, cx| (s.page_host.read(cx).node_page.clone(), s.session.clone()));
        let (source, mirror) = session.update(vcx, |s, _| {
            let tree = &mut s.ws.tree;
            let source = tree.create_at(parent, 0, "source");
            tree.set_note(source, "needle");
            let mirror = tree.create_mirror(source, parent, 1).unwrap();
            tree.take_journal();
            (source, mirror)
        });
        page.update_in(vcx, |p, window, cx| {
            p.set_reading_mode(true, cx);
            p.model.search_expanded.insert(parent);
            p.set_query("needle".into(), cx);
            window.focus(&p.focus, cx);
            p.anims.clear();
        });
        vcx.run_until_parked();
        page.read_with(vcx, |p, _| {
            assert_eq!(
                p.model.rows.iter().map(|r| (r.id, r.role)).collect::<Vec<_>>(),
                [(parent, SearchRole::Ancestor), (source, SearchRole::Match), (mirror, SearchRole::ExpandedDescendant)]
            );
        });
        vcx.simulate_keystrokes(if platform::is_mac_like() { "cmd-g" } else { "ctrl-g" });
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.draw(cx).clear(cx);
            assert_eq!(shell.read(cx).toast, Some(t!("toast.match", index = 1, total = 1)));
            let p = page.read(cx);
            assert!(p.edit.is_none() && p.model.block.is_none());
            assert!(p.anims.t(source, Channel::Flash).is_none());
            let scale = window.scale_factor();
            let wash = Background::from(cx.theme().colors.editing_bg);
            let quads = window.painted_quads();
            let highlighted = |id| {
                let row = p.row_bounds(id, cx).unwrap();
                let y = row.center().y.scale(scale);
                quads.iter().any(|q| {
                    q.background == wash
                        && q.bounds.top() <= y
                        && q.bounds.bottom() > y
                        && q.bounds.size.width >= (row.size.width * 0.9).scale(scale)
                })
            };
            assert!(highlighted(source) && !highlighted(parent) && !highlighted(mirror));
        });
    }

    #[gpui::test]
    fn context_menu_target_selection_flash_and_drag_highlights_match_editing_column_bounds(cx: &mut TestAppContext) {
        use crate::actions::keymap::KeymapEngine;
        use crate::outline::node_page::{BlockSel, Target};
        use flowie_ui::components::outline::{outline_row_background, OutlineRowSurface};
        use flowie_ui::config::ContentWidth;
        use flowie_ui::ui::anim::{Channel, FLASH};
        use flowie_ui::ui::theme::{ActiveTheme, DEFAULT_CONTENT_GUTTER};
        use gpui::{point, px, size, Background};

        let mut cfg = AppConfig::default();
        cfg.sidebar_open = true;
        cfg.content_width = ContentWidth::Medium;
        cfg.seen_version = Some(flowie_ui::build_info::running_version().to_string());
        let host_plat = platform::create_host();
        cx.update(|cx| {
            platform::install_platform(host_plat.clone(), cx);
            let mut reg = CommandRegistry::new();
            register_builtins(&mut reg);
            install_commands(reg, cx);
            KeymapEngine::install(&cfg, host_plat.as_ref(), cx);
        });

        let mut tree = Tree::new();
        let row_edit = tree.create_at(ROOT, 0, "Active editing row");
        let row_sel_a = tree.create_at(ROOT, 1, "Selected row A");
        let row_sel_b = tree.create_at(ROOT, 2, "Selected row B");
        let row_flash = tree.create_at(ROOT, 3, "Flashed row");
        let row_target = tree.create_at(ROOT, 4, "Right-clicked menu target row");
        tree.take_journal();

        let (tx, rx) = futures::channel::mpsc::unbounded();
        let (shell, vcx) = cx.add_window_view(|window, cx| {
            let mut s = AppShell::new(
                Workspace::new(tree),
                None,
                Vec::new(),
                std::path::PathBuf::from("/tmp/settings-menu-gutter.json"),
                cfg,
                None,
                Some(tx),
                rx,
                false,
                cx,
            );
            s.attach_window(window, cx);
            s
        });
        vcx.simulate_resize(size(px(1200.), px(750.)));
        vcx.run_until_parked();

        let np = shell.read_with(vcx, |s, cx| s.page_host.read(cx).node_page.clone());
        np.update_in(vcx, |p, window, cx| {
            p.start_edit(Target::Text(row_edit), 0, window, cx);
            p.anims.start(row_flash, Channel::Flash, FLASH);
            let flash_b = p.row_bounds(row_flash, cx).expect("flash row bounds");
            p.update_drop_at_point(point(flash_b.left() + px(32.), flash_b.bottom() - px(2.)), &[row_edit], cx);
            cx.notify();
        });
        vcx.run_until_parked();

        // 1. Measure the editing band, flash band, and drag drop indicator with sidebar open at 1200px (pane = 960px).
        let (edit_col_left, edit_col_right, edit_quad_bounds, sidebar_right_s, radius_sm_s) = vcx.update(|window, cx| {
            window.draw(cx).clear(cx);
            let scale = window.scale_factor();
            let spx = |p: gpui::Pixels| p.scale(scale);
            let theme = cx.theme();
            let surface = OutlineRowSurface::from_theme(&theme);
            let view = np.read(cx).list.viewport_bounds();
            let sidebar_right = view.left();
            let win_right = window.viewport_size().width;
            let expected_left = sidebar_right + px(DEFAULT_CONTENT_GUTTER);
            let expected_right = win_right - px(DEFAULT_CONTENT_GUTTER);
            let sidebar_right_s = spx(sidebar_right);
            let radius_sm_s = spx(theme.radius.sm);

            let quads = window.painted_quads();
            let edit_quads: Vec<_> = quads
                .iter()
                .filter(|q| {
                    (q.background == Background::from(surface.editing_bg) || q.border_color == surface.editing_bg)
                        && q.bounds.left() >= sidebar_right_s
                        && q.bounds.size.width > spx(px(400.))
                })
                .collect();
            assert!(!edit_quads.is_empty(), "expected editing row highlight quad");
            for q in &edit_quads {
                assert_eq!(q.bounds.left(), spx(expected_left), "editing band must respect left side gutter");
                assert_eq!(q.bounds.right(), spx(expected_right), "editing band must respect right side gutter");
            }
            let has_rounded_edit =
                edit_quads.iter().any(|q| q.corner_radii.top_left == radius_sm_s && q.corner_radii.bottom_right == radius_sm_s);
            assert!(has_rounded_edit);
            let edit_quad = edit_quads[0];

            let flash_quads: Vec<_> = quads
                .iter()
                .filter(|q| {
                    q.bounds.left() >= sidebar_right_s
                        && q.bounds.size.width > spx(px(400.))
                        && q.bounds.top() > edit_quad.bounds.bottom()
                        && q.background != Background::from(theme.colors.bg)
                        && q.bounds.size.height > spx(px(10.))
                })
                .collect();
            assert!(!flash_quads.is_empty(), "expected flash highlight quad");
            for q in &flash_quads {
                assert_eq!(q.bounds.left(), edit_quad.bounds.left(), "flash band must match editing column left");
                assert_eq!(q.bounds.right(), edit_quad.bounds.right(), "flash band must match editing column right");
            }

            let drop_quad = quads
                .iter()
                .find(|q| q.background == Background::from(theme.colors.accent) && q.bounds.size.height == spx(px(2.)))
                .expect("drag drop-indicator quad");
            assert!(drop_quad.bounds.left() >= edit_quad.bounds.left());
            assert!(drop_quad.bounds.right() <= edit_quad.bounds.right());
            let _ = outline_row_background;

            assert!(expected_left > sidebar_right && expected_right < win_right);
            (expected_left, expected_right, edit_quad.bounds, sidebar_right_s, radius_sm_s)
        });

        // 2. Right-click `row_target` to open `BulletContextMenu`: target row highlight & `row_bounds` must match `edit_bounds` X span.
        let target_row_bounds = np.read_with(vcx, |p, cx| p.row_bounds(row_target, cx).expect("target row bounds"));
        assert_eq!(target_row_bounds.left(), edit_col_left, "row_bounds left must stay inside content column");
        assert_eq!(target_row_bounds.right(), edit_col_right, "row_bounds right must stay inside content column");

        np.update(vcx, |p, cx| {
            p.anims.clear();
            p.clear_active_drag_state(cx);
            p.open_bullet_menu(row_target, point(target_row_bounds.left() + px(40.), target_row_bounds.center().y), cx);
        });
        vcx.run_until_parked();

        vcx.update(|window, cx| {
            shell.update(cx, |s, cx| s.overlays.update(cx, |ov, cx| ov.settle_motion(cx)));
            window.draw(cx).clear(cx);
            let scale = window.scale_factor();
            let theme = cx.theme();
            let surface = OutlineRowSurface::from_theme(&theme);
            assert_eq!(np.read(cx).menu_target, Some(row_target));
            let menu = shell.read(cx).overlays.read(cx).active_context_menu().expect("context menu open");
            assert_eq!(menu.read(cx).row_bounds, Some(target_row_bounds));

            // Find the full-row highlight quads on the outline pane (wider than the 268px menu card).
            let quads = window.painted_quads();
            let target_quads: Vec<_> = quads
                .iter()
                .filter(|q| {
                    (q.background == Background::from(surface.menu_target_bg) || q.border_color == surface.menu_target_bg)
                        && q.bounds.left() >= sidebar_right_s
                        && q.bounds.size.width > px(400.).scale(scale)
                })
                .collect();
            assert!(!target_quads.is_empty(), "expected menu-target full-row highlight quad");
            for target_quad in &target_quads {
                assert_eq!(target_quad.bounds.left(), edit_quad_bounds.left());
                assert_eq!(target_quad.bounds.right(), edit_quad_bounds.right());
            }
            let has_rounded_target = target_quads.iter().any(|q| {
                q.corner_radii.top_left == radius_sm_s
                    && q.corner_radii.top_right == radius_sm_s
                    && q.corner_radii.bottom_left == radius_sm_s
                    && q.corner_radii.bottom_right == radius_sm_s
            });
            assert!(has_rounded_target);
        });

        // Pressing Escape dismisses the menu, clears `menu_target`, and preserves the active editing row.
        vcx.simulate_keystrokes("escape");
        vcx.run_until_parked();
        vcx.update(|window, cx| window.draw(cx).clear(cx));
        shell.read_with(vcx, |s, cx| {
            assert!(s.overlays.read(cx).is_empty());
            assert_eq!(np.read(cx).menu_target, None);
            assert_eq!(np.read(cx).editing_node(), Some(row_edit));
        });

        // 3. Multi-row selection while context menu is open also stays within the exact content column bounds.
        np.update(vcx, |p, cx| {
            p.set_block_only(Some(BlockSel { anchor: row_sel_a, head: row_sel_b }), cx);
            p.open_bullet_menu(row_sel_a, point(target_row_bounds.left() + px(40.), target_row_bounds.top()), cx);
        });
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            shell.update(cx, |s, cx| s.overlays.update(cx, |ov, cx| ov.settle_motion(cx)));
            window.draw(cx).clear(cx);
            let scale = window.scale_factor();
            let surface = OutlineRowSurface::from_theme(&cx.theme());
            assert_eq!(np.read(cx).menu_target, None, "multi-selection uses block selection highlight rather than single menu_target");
            let quads = window.painted_quads();
            let sel_quads: Vec<_> = quads
                .iter()
                .filter(|q| {
                    (q.background == Background::from(surface.selected_bg) || q.border_color == surface.selected_bg)
                        && q.bounds.left() >= sidebar_right_s
                        && q.bounds.size.width > px(400.).scale(scale)
                })
                .collect();
            let distinct_tops: std::collections::BTreeSet<i32> = sel_quads.iter().map(|q| (q.bounds.top().0).round() as i32).collect();
            assert_eq!(distinct_tops.len(), 2, "both selected rows must paint selection bands while menu is open");
            for q in sel_quads {
                assert_eq!(q.bounds.left(), edit_quad_bounds.left());
                assert_eq!(q.bounds.right(), edit_quad_bounds.right());
            }
        });
    }

    #[gpui::test]
    fn clicking_calendar_button_anchors_first_visible_frame_with_fade_across_sidebar_and_narrow_windows(cx: &mut TestAppContext) {
        use crate::command_schema::SettingsTabId;
        use crate::page::PageRoute;
        use gpui::{px, size};

        let mut cfg = AppConfig::default();
        cfg.sidebar_open = false;
        cfg.seen_version = Some(flowie_ui::build_info::running_version().to_string());
        let host_plat = platform::create_host();
        cx.update(|cx| {
            platform::install_platform(host_plat.clone(), cx);
            let mut reg = CommandRegistry::new();
            register_builtins(&mut reg);
            install_commands(reg, cx);
        });

        let mut tree = Tree::new();
        tree.create_at(ROOT, 0, "Calendar test item");
        let (tx, rx) = futures::channel::mpsc::unbounded();
        let (shell, vcx) = cx.add_window_view(|window, cx| {
            let mut s = AppShell::new(
                Workspace::new(tree),
                None,
                Vec::new(),
                std::path::PathBuf::from("/tmp/settings-cal.json"),
                cfg,
                None,
                Some(tx),
                rx,
                false,
                cx,
            );
            s.attach_window(window, cx);
            s
        });
        vcx.update(|_, cx| cx.set_reduce_motion(false));

        let check_click_open = |vcx: &mut gpui::VisualTestContext, win_w: f32, win_h: f32, label: &str| {
            vcx.simulate_resize(size(px(win_w), px(win_h)));
            vcx.update(|window, cx| {
                shell.update(cx, |s, cx| {
                    s.page_host.update(cx, |ph, cx| {
                        ph.settle_motion(cx);
                        ph.node_page.update(cx, |np, cx| np.settle_motion(cx));
                    });
                });
                window.refresh();
                window.draw(cx).clear(cx);
            });

            let btn_bounds =
                vcx.debug_bounds("calendar-slot").unwrap_or_else(|| panic!("{label}: calendar button bounds must be recorded"));

            vcx.simulate_click(btn_bounds.center(), Default::default());
            vcx.run_until_parked();
            vcx.update(|window, cx| {
                window.refresh();
                window.draw(cx).clear(cx);
            });

            let (cal, running) = shell.read_with(vcx, |s, cx| {
                let cal = s
                    .overlays
                    .read(cx)
                    .active_calendar()
                    .unwrap_or_else(|| panic!("{label}: calendar overlay open (btn={btn_bounds:?})"))
                    .clone();
                (cal.clone(), cal.read(cx).entrance.is_running())
            });
            let b0 = vcx.debug_bounds("calendar-popover").expect("frame 0 popover bounds");
            assert!(running, "{label}: entrance fade-in must be active on first visible frame");
            let frame0 = cal.read_with(vcx, |c, _| c.entrance.sample_at(0.0, false));
            assert!(frame0.opacity < 1.0 && frame0.opacity > 0.0, "{label}: expected fade-in opacity, got {}", frame0.opacity);

            assert!(b0.left() >= px(8.), "{label}: frame 0 left clipped: {b0:?}");
            assert!(b0.right() <= px(win_w - 8.), "{label}: frame 0 right overflow: {b0:?}");
            assert!(b0.top() >= btn_bounds.bottom(), "{label}: frame 0 overlapped button/top-left: {b0:?} vs {btn_bounds:?}");
            assert!(b0.bottom() <= px(win_h - 8.), "{label}: frame 0 bottom overflow: {b0:?}");
            if btn_bounds.right() - b0.size.width >= px(8.) {
                assert_eq!(b0.right(), btn_bounds.right(), "{label}: frame 0 must anchor to button right edge");
            }

            vcx.update(|window, cx| {
                shell.update(cx, |s, cx| s.overlays.update(cx, |ov, cx| ov.settle_motion(cx)));
                window.refresh();
                window.draw(cx).clear(cx);
            });

            let b1 = vcx.debug_bounds("calendar-popover").unwrap();
            let still_running = cal.read_with(vcx, |c, _| c.entrance.is_running());
            assert!(!still_running, "{label}: entrance must settle after 260ms");
            assert_eq!(b1.right(), b0.right(), "{label}: must not jump horizontally between frame 0 and settled");
            assert_eq!(b1.top(), btn_bounds.bottom() + px(8.), "{label}: settled top must sit 8px below button");

            vcx.simulate_keystrokes("escape");
            vcx.run_until_parked();
            assert!(shell.read_with(vcx, |s, cx| s.overlays.read(cx).is_empty()), "{label}: escape closes calendar");
        };

        // 1. Desktop wide window, sidebar closed.
        check_click_open(vcx, 1280., 800., "desktop-closed-sidebar");

        // 2. Desktop window with sidebar open (changes column width & right padding).
        shell.update(vcx, |s, cx| {
            s.config.update(cx, |store, cx| store.update_mut(cx, |c| c.sidebar_open = true));
        });
        check_click_open(vcx, 880., 640., "desktop-open-sidebar");

        // 3. Desktop window with in-page Find open (shifts calendar button left).
        shell.update_in(vcx, |s, window, cx| {
            s.page_host.update(cx, |ph, cx| {
                ph.node_page.update(cx, |np, cx| np.search_for("Calendar", window, cx));
            });
        });
        check_click_open(vcx, 1280., 800., "desktop-search-open");
        shell.update_in(vcx, |s, window, cx| {
            s.page_host.update(cx, |ph, cx| {
                ph.node_page.update(cx, |np, cx| np.clear_search(window, cx));
            });
        });

        // 4. Narrow windows (drawer closed -> clicking button anchors cleanly; drawer open + shortcut also stays anchored).
        shell.update(vcx, |s, cx| {
            s.config.update(cx, |store, cx| store.update_mut(cx, |c| c.sidebar_open = false));
        });
        check_click_open(vcx, 390., 844., "narrow-390");
        check_click_open(vcx, 320., 568., "narrow-320");

        shell.update(vcx, |s, cx| {
            s.config.update(cx, |store, cx| store.update_mut(cx, |c| c.sidebar_open = true));
        });
        vcx.simulate_resize(size(px(390.), px(844.)));
        vcx.update(|window, cx| {
            shell.update(cx, |s, cx| {
                s.page_host.update(cx, |ph, cx| ph.settle_motion(cx));
                CommandDispatcher::dispatch(&BindingTarget::simple("nav.calendar"), s, window, cx).unwrap();
            });
            window.refresh();
            window.draw(cx).clear(cx);
        });
        let b_narrow_drawer = vcx.debug_bounds("calendar-popover").expect("calendar open over narrow drawer");
        assert!(b_narrow_drawer.left() >= px(8.) && b_narrow_drawer.right() <= px(382.));
        assert!(b_narrow_drawer.top() >= px(33.));
        vcx.simulate_keystrokes("escape");
        vcx.run_until_parked();

        // 5. Auxiliary page without calendar button falls back cleanly to top-right without clipping.
        vcx.simulate_resize(size(px(1280.), px(800.)));
        vcx.update(|window, cx| {
            shell.update(cx, |s, cx| {
                s.page_host.update(cx, |ph, cx| ph.navigate(PageRoute::Settings(SettingsTabId::General), Some(window), cx));
                CommandDispatcher::dispatch(&BindingTarget::simple("nav.calendar"), s, window, cx).unwrap();
            });
            window.refresh();
            window.draw(cx).clear(cx);
        });
        let b_settings = vcx.debug_bounds("calendar-popover").expect("calendar overlay open on Settings");
        assert_eq!(b_settings.right(), px(1280. - 36.), "settings fallback must open on right, not top-left: {b_settings:?}");
        assert!(b_settings.top() >= px(38.), "settings fallback must stay below top bar: {b_settings:?}");
    }

    #[gpui::test]
    fn calendar_stays_aligned_during_continuous_resize_with_find_open(cx: &mut TestAppContext) {
        use gpui::{px, size};

        let mut cfg = AppConfig::default();
        cfg.sidebar_open = false;
        cfg.seen_version = Some(flowie_ui::build_info::running_version().to_string());
        let host_plat = platform::create_host();
        cx.update(|cx| {
            platform::install_platform(host_plat.clone(), cx);
            let mut reg = CommandRegistry::new();
            register_builtins(&mut reg);
            install_commands(reg, cx);
        });

        let mut tree = Tree::new();
        tree.create_at(ROOT, 0, "Calendar test item");
        let (tx, rx) = futures::channel::mpsc::unbounded();
        let (shell, vcx) = cx.add_window_view(|window, cx| {
            let mut s = AppShell::new(
                Workspace::new(tree),
                None,
                Vec::new(),
                std::path::PathBuf::from("/tmp/settings-cal-resize.json"),
                cfg,
                None,
                Some(tx),
                rx,
                false,
                cx,
            );
            s.attach_window(window, cx);
            s
        });
        vcx.update(|_, cx| cx.set_reduce_motion(false));

        vcx.simulate_resize(size(px(1280.), px(800.)));
        vcx.update(|window, cx| {
            shell.update(cx, |s, cx| {
                s.page_host.update(cx, |ph, cx| {
                    ph.node_page.update(cx, |np, cx| {
                        np.search_for("Calendar", window, cx);
                        np.settle_motion(cx);
                    });
                });
            });
            window.refresh();
            window.draw(cx).clear(cx);
        });

        let initial_btn = vcx.debug_bounds("calendar-slot").expect("initial button bounds");
        vcx.simulate_click(initial_btn.center(), Default::default());
        vcx.run_until_parked();
        vcx.update(|window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        });

        for (win_w, win_h) in [(1120., 760.), (960., 720.), (800., 680.), (520., 640.), (390., 720.)] {
            vcx.simulate_resize(size(px(win_w), px(win_h)));
            // `simulate_resize` already painted the first frame at the new viewport; assert on
            // that exact painted frame without drawing a catch-up frame first.
            let btn_bounds = vcx.debug_bounds("calendar-slot").expect("button bounds painted on resize frame");
            let cal_bounds = vcx.debug_bounds("calendar-popover").expect("popover bounds painted on resize frame");
            assert!(
                cal_bounds.left() >= px(8.) && cal_bounds.right() <= px(win_w - 8.),
                "resize ({win_w}x{win_h}): popover horizontally clipped/overflowed: cal={cal_bounds:?} btn={btn_bounds:?}"
            );
            assert!(
                cal_bounds.top() >= btn_bounds.bottom(),
                "resize ({win_w}x{win_h}): popover overlapped button vertically: cal={cal_bounds:?} btn={btn_bounds:?}"
            );
            if btn_bounds.right() - cal_bounds.size.width >= px(8.) {
                assert_eq!(
                    cal_bounds.right(),
                    btn_bounds.right(),
                    "resize ({win_w}x{win_h}): popover right must match button right on first resize frame (cal={cal_bounds:?} btn={btn_bounds:?})"
                );
            }
        }
    }

    #[gpui::test]
    fn calendar_first_visible_frame_tracks_same_width_find_layout_change(cx: &mut TestAppContext) {
        use gpui::{px, size};

        let mut cfg = AppConfig::default();
        cfg.sidebar_open = false;
        cfg.seen_version = Some(flowie_ui::build_info::running_version().to_string());
        let host_plat = platform::create_host();
        cx.update(|cx| {
            platform::install_platform(host_plat.clone(), cx);
            let mut reg = CommandRegistry::new();
            register_builtins(&mut reg);
            install_commands(reg, cx);
        });

        let mut tree = Tree::new();
        tree.create_at(ROOT, 0, "Calendar test item");
        let (tx, rx) = futures::channel::mpsc::unbounded();
        let (shell, vcx) = cx.add_window_view(|window, cx| {
            let mut s = AppShell::new(
                Workspace::new(tree),
                None,
                Vec::new(),
                std::path::PathBuf::from("/tmp/settings-cal-same-width.json"),
                cfg,
                None,
                Some(tx),
                rx,
                false,
                cx,
            );
            s.attach_window(window, cx);
            s
        });
        vcx.update(|_, cx| cx.set_reduce_motion(true));
        vcx.simulate_resize(size(px(1280.), px(800.)));

        // Open empty Find (Cmd+F): focuses search box, shifts calendar button left.
        vcx.update(|window, cx| {
            shell.update(cx, |s, cx| {
                s.page_host.update(cx, |ph, cx| {
                    ph.node_page.update(cx, |np, cx| np.find(window, cx));
                });
            });
            window.refresh();
            window.draw(cx).clear(cx);
        });
        let btn_with_empty_find = vcx.debug_bounds("calendar-slot").expect("button bounds with empty find");

        // Dispatching Calendar via shortcut while empty Find is focused steals focus from Find,
        // collapsing Find back to an icon on the exact same frame & same window width.
        vcx.update(|window, cx| {
            shell.update(cx, |s, cx| {
                CommandDispatcher::dispatch(&BindingTarget::simple("nav.calendar"), s, window, cx).unwrap();
            });
            window.refresh();
            window.draw(cx).clear(cx);
        });
        let btn_after_open = vcx.debug_bounds("calendar-slot").expect("btn after open");
        let cal_bounds = vcx.debug_bounds("calendar-popover").expect("cal bounds");
        let is_animating = shell.read_with(vcx, |s, cx| s.overlays.read(cx).is_animating(cx));
        assert!(!is_animating, "reduced motion must not leave calendar animating");
        assert_ne!(btn_after_open.right(), btn_with_empty_find.right(), "collapsing empty Find must shift button right");
        assert_eq!(
            cal_bounds.right(),
            btn_after_open.right(),
            "same-width Find collapse must align calendar on frame 0 (cal={cal_bounds:?} btn={btn_after_open:?} old_btn={btn_with_empty_find:?})"
        );
        assert_eq!(cal_bounds.top(), btn_after_open.bottom() + px(8.));
    }

    #[gpui::test]
    fn calendar_opened_on_first_draw_aligns_with_button_without_prior_paint(cx: &mut TestAppContext) {
        use gpui::{px, size};

        let host_plat = platform::create_host();
        cx.update(|cx| {
            platform::install_platform(host_plat.clone(), cx);
            let mut reg = CommandRegistry::new();
            register_builtins(&mut reg);
            install_commands(reg, cx);
        });

        for (win_w, win_h, with_find, reduce_motion, label) in [
            (1280., 800., true, false, "first-draw-find-wide-animated"),
            (1280., 800., false, true, "first-draw-wide-reduced-motion"),
            (390., 844., false, false, "first-draw-narrow"),
        ] {
            let mut cfg = AppConfig::default();
            cfg.sidebar_open = false;
            cfg.seen_version = Some(flowie_ui::build_info::running_version().to_string());
            let mut tree = Tree::new();
            tree.create_at(ROOT, 0, "Calendar test item");
            let (tx, rx) = futures::channel::mpsc::unbounded();
            cx.update(|cx| cx.set_reduce_motion(reduce_motion));
            let window = cx.open_window(size(px(win_w), px(win_h)), |window, cx| {
                let mut s = AppShell::new(
                    Workspace::new(tree),
                    None,
                    Vec::new(),
                    std::path::PathBuf::from("/tmp/settings-cal-first-draw.json"),
                    cfg,
                    None,
                    Some(tx),
                    rx,
                    false,
                    cx,
                );
                s.attach_window(window, cx);
                if with_find {
                    s.page_host.update(cx, |ph, cx| {
                        ph.node_page.update(cx, |np, cx| {
                            np.model.query = "Calendar".into();
                            np.search_open = true;
                            np.search_field.update(cx, |f, cx| f.set_text("Calendar", false, cx));
                        });
                    });
                }
                s.shot_open_calendar(cx);
                s
            });

            let mut vcx = gpui::VisualTestContext::from_window(*window, cx);
            let btn_bounds = vcx.debug_bounds("calendar-slot").expect("button bounds painted on first draw");
            let cal_bounds = vcx.debug_bounds("calendar-popover").expect("cal bounds on first draw");
            let (running, is_animating) = window
                .read_with(cx, |s, cx| {
                    let cal = s.overlays.read(cx).active_calendar().expect("calendar open on first draw");
                    (cal.read(cx).entrance.is_running(), s.overlays.read(cx).is_animating(cx))
                })
                .unwrap();
            assert_eq!(running, !reduce_motion, "{label}: entrance animation state mismatch");
            assert_eq!(is_animating, !reduce_motion, "{label}: overlay animating state mismatch");
            assert!(cal_bounds.left() >= px(8.) && cal_bounds.right() <= px(win_w - 8.), "{label}: cal={cal_bounds:?}");
            assert!(
                cal_bounds.top() >= btn_bounds.bottom() && cal_bounds.top() <= btn_bounds.bottom() + px(8.),
                "{label}: top mismatch cal={cal_bounds:?} btn={btn_bounds:?}"
            );
            if btn_bounds.right() - cal_bounds.size.width >= px(8.) {
                assert_eq!(
                    cal_bounds.right(),
                    btn_bounds.right(),
                    "{label}: first draw must align with button right edge (cal={cal_bounds:?} btn={btn_bounds:?})"
                );
            }
        }
    }

    #[gpui::test]
    fn ime_command_palette_and_link_palette_cancel_uncommitted_pinyin_and_preserve_confirmed_text(cx: &mut TestAppContext) {
        use crate::outline::node_page::Target;
        use crate::page::PaletteRequest;
        use gpui::EntityInputHandler as _;

        cx.update(|cx| {
            platform::install_platform(platform::create_host(), cx);
            let mut reg = CommandRegistry::new();
            register_builtins(&mut reg);
            install_commands(reg, cx);
        });

        let mut tree = Tree::new();
        let row = tree.create_at(ROOT, 0, "已确认");
        let page_b = tree.create_at(ROOT, 1, "目标页");
        let (tx, rx) = futures::channel::mpsc::unbounded();
        let mut cfg = AppConfig::default();
        cfg.seen_version = Some(flowie_ui::build_info::running_version().to_string());

        let (shell, vcx) = cx.add_window_view(|window, cx| {
            let mut s = AppShell::new(
                Workspace::new(tree),
                None,
                Vec::new(),
                std::path::PathBuf::from("/tmp/flowie-ime-palette-test.json"),
                cfg,
                None,
                Some(tx),
                rx,
                false,
                cx,
            );
            s.attach_window(window, cx);
            s
        });
        vcx.run_until_parked();

        let np = shell.read_with(vcx, |s, cx| s.page_host.read(cx).node_page.clone());
        np.update_in(vcx, |p, window, cx| {
            p.start_edit(Target::Text(row), "已确认".len(), window, cx);
            p.replace_and_mark_text_in_range(None, "nihao", None, window, cx);
            assert!(p.is_composing());
        });

        // 1. Opening Command Palette cancels uncommitted pinyin and preserves confirmed text.
        shell.update_in(vcx, |s, window, cx| {
            CommandDispatcher::dispatch(&BindingTarget::simple("app.command_palette"), s, window, cx).unwrap();
        });
        vcx.run_until_parked();
        np.read_with(vcx, |p, cx| {
            assert!(!p.is_composing(), "opening command palette must cancel composition");
            assert_eq!(p.edit_text(cx), "已确认");
            assert_eq!(p.session.read(cx).ws.tree.node(row).text, "已确认");
        });

        // Close palette and compose again, then open LinkToBullet palette.
        vcx.simulate_keystrokes("escape");
        vcx.run_until_parked();
        np.update_in(vcx, |p, window, cx| {
            p.start_edit(Target::Text(row), "已确认".len(), window, cx);
            p.replace_and_mark_text_in_range(None, "weiqueren", None, window, cx);
            assert!(p.is_composing());
        });
        shell.update_in(vcx, |s, window, cx| {
            s.open_palette(PaletteRequest::LinkToBullet, window, cx);
        });
        vcx.run_until_parked();
        shell.read_with(vcx, |s, cx| {
            let modal = s.overlays.read(cx).active_palette().expect("link palette open").read(cx);
            assert_eq!(modal.mode, PaletteMode::LinkTo { node: row, at: "已确认".len() });
        });
        np.read_with(vcx, |p, cx| {
            assert!(!p.is_composing());
            assert_eq!(p.edit_text(cx), "已确认");
        });
        let _ = page_b;
    }
}
