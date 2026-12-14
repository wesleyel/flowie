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
            PaletteMode::Jump => match choice {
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

    #[gpui::test]
    fn outline_size_shortcuts_keep_the_caret_document_and_interface_size(cx: &mut TestAppContext) {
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

        // `read` annotates image bullets with dimensions in read format and `image:<name>` in outline format.
        shell.update(vcx, |s, cx| {
            let out = s.handle_agent("read", &serde_json::json!({ "depth": 2 }), None, cx).unwrap();
            assert!(out.contains("image 2×2"), "{out}");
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
}
