//! Window lifecycle, close/quit, deferred window operations, and menu/mouse dispatch for `AppShell`.

use std::rc::Rc;

use gpui::{prelude::*, App, Context, MouseButton, NavigationDirection, Window};

use super::{AppShell, PendingWindowOp};
use crate::actions::keymap;
use crate::command_schema::{BindingTarget as AppBindingTarget, MouseNavButton};
use crate::commands::dispatcher::CommandDispatcher;
use crate::commands::{build_native_menus, commands, CommandHost, ShellRoute};
use crate::config::{decide_close, CloseDecision};
use crate::overlays::close_dialog::CloseDialog;
use crate::overlays::context_menu::BulletContextMenu;
use crate::overlays::format_menu::FormatMenu;
use crate::overlays::image_preview::ImagePreviewModal;
use crate::overlays::palette::PaletteModal;
use crate::overlays::update_dialog::UpdateDialog;
use crate::share::export::PackageExportModal;
use crate::share::import::PackageImportModal;
use crate::shell::menu_bar::MenuBarAction;
use flowie_ui::command_schema::DispatchTarget;
use flowie_ui::i18n::t;
use flowie_ui::platform;

impl AppShell {
    pub fn attach_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.window_handle = Some(window.window_handle());
        self.quit_flush_settled.set(false);
        self.menu_bar.close();
        self.overlays.update(cx, |ov, cx| {
            ov.clear(Some(window), cx);
        });
        self.page_host.update(cx, |ph, cx| {
            ph.focus_active(window, cx);
        });
        self.sync_cached_page_state(cx);

        let subs = vec![
            cx.observe_window_bounds(window, |this, window, cx| {
                this.window_state.bounds_changed(window, cx);
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.record_whats_new_if_pending(cx);
                    this.session.update(cx, |s, cx| s.pump_sync(cx));
                } else {
                    cx.stop_active_drag(window);
                    this.cancel_active_composition(Some(window), cx);
                }
            }),
            cx.observe_window_appearance(window, |_this, _window, cx| {
                cx.notify();
            }),
        ];
        self.window_state.attach(window, cx, subs);
        #[cfg(not(target_family = "wasm"))]
        {
            self.titlebar_shield = flowie_ui::platform::desktop::macos_titlebar::install_transparent_titlebar_shield(window, cx);
        }
        self.sync_window_title_and_menus(window, cx);
        cx.notify();
    }

    pub fn handle_window_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.cancel_active_composition(Some(window), cx);
        let plat = platform::host(cx);
        let action = self.config.read(cx).config().close_action;
        match decide_close(plat.capabilities().os, action, self.window_state.tray_available()) {
            CloseDecision::HideToTray => {
                if let Err(err) = self.flush(cx) {
                    self.save_error = Some(err);
                    cx.notify();
                    return false;
                }
                self.window_handle = None;
                #[cfg(not(target_family = "wasm"))]
                {
                    self.titlebar_shield = None;
                }
                true
            }
            CloseDecision::Quit => {
                let res = if self.keep_alive_on_close { self.flush(cx) } else { self.flush_for_quit(cx) };
                if let Err(err) = res {
                    self.save_error = Some(err);
                    cx.notify();
                    false
                } else {
                    self.window_handle = None;
                    if !self.keep_alive_on_close {
                        cx.quit();
                    }
                    true
                }
            }
            CloseDecision::Ask => {
                let dlg = cx.new(|cx| CloseDialog::new(window, cx));
                self.overlays.update(cx, |ov, cx| ov.push_close_dialog(dlg, cx));
                cx.notify();
                false
            }
        }
    }

    pub fn request_quit(&mut self, window: &mut Window, cx: &mut App) -> bool {
        self.cancel_active_composition(Some(window), cx);
        match self.flush_for_quit(cx) {
            Ok(()) => true,
            Err(err) => {
                self.save_error = Some(err.clone());
                let detail = t!("outline.quit_unsaved_detail", error = err);
                let answer = window.prompt(
                    gpui::PromptLevel::Critical,
                    t!("outline.quit_unsaved"),
                    Some(&detail),
                    &[gpui::PromptButton::cancel(t!("outline.keep_open")), gpui::PromptButton::new(t!("outline.quit_without_saving"))],
                    cx,
                );
                let settled = Rc::clone(&self.quit_flush_settled);
                cx.spawn(async move |cx| {
                    if matches!(answer.await, Ok(1)) {
                        settled.set(true);
                        cx.update(|cx| cx.quit());
                    }
                })
                .detach();
                false
            }
        }
    }

    pub(super) fn sync_native_menus_if_needed(&mut self, cx: &mut App) {
        let plat = platform::host(cx);
        let reg = commands(cx);
        let (menus, sig) = build_native_menus(plat.as_ref(), &reg, Some(self), cx);
        match &self.last_menu_signature {
            Some(last) if *last == sig => return,
            // Only checkmarks changed: flip them in place so the menu bar doesn't flash.
            Some(last) if last.same_layout(&sig) && plat.update_native_menu_checks(&menus, cx) => {}
            _ => plat.sync_native_menus(menus, cx),
        }
        self.last_menu_signature = Some(sig);
    }

    pub(super) fn sync_window_title_and_menus(&mut self, window: &mut Window, cx: &mut App) {
        self.sync_cached_page_state(cx);
        let title = self.page_host.read(cx).title(cx);
        if title != self.last_title {
            self.last_title = title.clone();
            window.set_window_title(&title);
        }
        self.sync_native_menus_if_needed(cx);
    }

    pub(super) fn flush_pending_window_ops(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        while !self.pending_ops.is_empty() {
            let ops = std::mem::take(&mut self.pending_ops);
            for op in ops {
                self.exec_window_op(op, window, cx);
            }
        }
        self.sync_menu_target(cx);
        self.sync_cached_page_state(cx);
    }

    pub(super) fn exec_window_op(&mut self, op: PendingWindowOp, window: &mut Window, cx: &mut Context<Self>) {
        match op {
            PendingWindowOp::Navigate(route) => {
                self.navigate(route, window, cx);
            }
            PendingWindowOp::OpenPalette(req) => {
                self.open_palette(req, window, cx);
            }
            PendingWindowOp::OpenPaletteWithQuery { mode, query } => {
                self.cancel_active_composition(Some(window), cx);
                let modal = cx.new(|cx| PaletteModal::new(mode, self.session.clone(), window, cx));
                if !query.is_empty() {
                    modal.update(cx, |m, cx| {
                        m.query_field.update(cx, |f, cx| f.set_text(query, false, cx));
                        m.refresh(cx);
                    });
                }
                self.overlays.update(cx, |ov, cx| ov.push_palette(modal, true, cx));
            }
            PendingWindowOp::InlineConfirm => {
                self.page_host.update(cx, |ph, cx| {
                    ph.node_page.update(cx, |np, cx| {
                        np.inline_confirm(None, window, cx);
                    });
                });
            }
            PendingWindowOp::OpenOverlay(req) => {
                self.open_overlay(req, window, cx);
            }
            PendingWindowOp::OpenContextMenu { anchor, root, ids } => {
                self.cancel_active_composition(Some(window), cx);
                let sess = self.page_host.read(cx).active_session(cx);
                let row_bounds = self.resolve_menu_row_bounds(Some(root), anchor.y, window, cx);
                let menu = cx
                    .new(|cx| BulletContextMenu::new(sess, self.config.clone(), anchor, root, ids, window, cx).with_row_bounds(row_bounds));
                self.overlays.update(cx, |ov, cx| ov.push_context_menu(menu, cx));
            }
            PendingWindowOp::OpenFormatMenu { anchor, node, sel } => {
                self.cancel_active_composition(Some(window), cx);
                let has_sel = sel.start != sel.end;
                let row_bounds = self.resolve_menu_row_bounds(node, anchor.y, window, cx);
                let menu = cx.new(|cx| FormatMenu::new(self.config.clone(), anchor, has_sel, window, cx).with_row_bounds(row_bounds));
                self.overlays.update(cx, |ov, cx| ov.push_format_menu(menu, cx));
            }
            PendingWindowOp::ShowImagePreview { key, node } => {
                self.cancel_active_composition(Some(window), cx);
                let sess = self.page_host.read(cx).active_session(cx);
                let modal = cx.new(|cx| {
                    let mut m = ImagePreviewModal::new(sess, key, window, cx);
                    m.node = node;
                    m
                });
                self.overlays.update(cx, |ov, cx| ov.push_image_preview(modal, cx));
            }
            PendingWindowOp::OpenPackageImport(prepared) => {
                let modal = cx.new(|cx| PackageImportModal::new(prepared, self.session.clone(), window, cx));
                self.overlays.update(cx, |ov, cx| ov.push_import_package(modal, cx));
            }
            PendingWindowOp::Dispatch(target) => {
                if let Err(err) = CommandDispatcher::dispatch(&target, self, window, cx) {
                    self.show_toast(err, cx);
                }
            }
            PendingWindowOp::ApplyPaletteChoice { mode, choice } => {
                self.apply_palette_choice(mode, choice, window, cx);
            }
            PendingWindowOp::CalendarOpenDay(date) => {
                let id = self.session.update(cx, |s, cx| s.open_day(&date, cx));
                self.navigate(ShellRoute::Node(id), window, cx);
            }
            PendingWindowOp::CalendarSearchDate(date) => {
                let zoom = self.page_host.read(cx).current_zoom(cx);
                self.navigate(ShellRoute::Node(zoom), window, cx);
                self.page_host.update(cx, |ph, cx| {
                    ph.node_page.update(cx, |np, cx| np.search_for(&format!("date:{date}"), window, cx));
                });
            }
            PendingWindowOp::JumpToTemplate(id) => {
                let target = {
                    let s = self.session.read(cx);
                    let src = s.ws.tree.source(id);
                    s.ws.tree.contains(src).then(|| (src, s.ws.tree.has_children(src), s.ws.tree.parent(src)))
                };
                if let Some((src, has_kids, parent)) = target {
                    if has_kids {
                        self.navigate(ShellRoute::Node(src), window, cx);
                    } else {
                        self.page_host.update(cx, |ph, cx| {
                            ph.focus_restore_and_open(parent, src, Some(window), cx);
                        });
                        self.sync_cached_page_state(cx);
                    }
                }
            }
            PendingWindowOp::ContextMenu(ev) => {
                self.apply_context_menu_event(ev, window, cx);
            }
            PendingWindowOp::OpenExportPackage(roots) => {
                let sess = self.page_host.read(cx).active_session(cx);
                let zoom = self.page_host.read(cx).active_zoom(cx);
                if let Some(entity) = PackageExportModal::open(roots, zoom, sess, self.config.clone(), window, cx) {
                    self.overlays.update(cx, |ov, cx| ov.push_export_package(entity, cx));
                } else {
                    self.show_toast(t!("toast.nothing_to_export").to_string(), cx);
                }
            }
            PendingWindowOp::OpenExportPackageConfigured { roots, description, include_completed } => {
                let zoom = self.page_host.read(cx).current_zoom(cx);
                if let Some(entity) = PackageExportModal::open(roots, zoom, self.session.clone(), self.config.clone(), window, cx) {
                    entity.update(cx, |m, cx| {
                        if let Some(desc) = description {
                            m.desc_field.update(cx, |f, cx| f.set_text(desc, false, cx));
                            m.recompute(cx);
                        }
                        if let Some(inc) = include_completed {
                            m.set_include_completed(inc, cx);
                        }
                    });
                    self.overlays.update(cx, |ov, cx| ov.push_export_package(entity, cx));
                } else {
                    self.show_toast(t!("toast.nothing_to_export").to_string(), cx);
                }
            }
            PendingWindowOp::PromptSaveExport { file_name, mime, bytes, extra_images } => {
                self.spawn_save_export(file_name, mime, bytes, extra_images, cx);
            }
            PendingWindowOp::OpenUpdateDialog(release) => {
                if !self.overlays.read(cx).is_update_dialog_open() {
                    let modal = cx.new(|cx| {
                        UpdateDialog::new(
                            self.updater.clone(),
                            release,
                            flowie_ui::build_info::running_version(),
                            self.config.clone(),
                            window,
                            cx,
                        )
                    });
                    self.overlays.update(cx, |ov, cx| ov.push_update_dialog(modal, cx));
                }
            }
            PendingWindowOp::RestorePageFocus => {
                if self.overlays.read(cx).is_empty() {
                    self.page_host.update(cx, |ph, cx| ph.focus_active(window, cx));
                }
            }
        }
    }

    pub(super) fn on_dispatch_action(&mut self, action: &DispatchTarget, window: &mut Window, cx: &mut Context<Self>) {
        if action.target.simple_command_id() == Some("window.close") {
            if self.handle_window_close(window, cx) {
                window.remove_window();
            }
            return;
        }
        let dispatch_res = match AppBindingTarget::from_dispatch(action) {
            Ok(target) => CommandDispatcher::dispatch(&target, self, window, cx).map(|_| ()),
            Err(err) => Err(err.to_string()),
        };
        if let Err(err) = dispatch_res {
            self.show_toast(err, cx);
        }
        self.sync_window_title_and_menus(window, cx);
        cx.notify();
    }

    pub(super) fn handle_global_mouse_nav(&mut self, button: MouseButton, window: &mut Window, cx: &mut Context<Self>) {
        let dir = match button {
            MouseButton::Navigate(NavigationDirection::Back) => NavigationDirection::Back,
            MouseButton::Navigate(NavigationDirection::Forward) => NavigationDirection::Forward,
            _ => return,
        };
        if self.page_host.update(cx, |ph, cx| ph.try_capture_settings_mouse(dir, cx)) {
            cx.stop_propagation();
            return;
        }
        let mouse_btn = match dir {
            NavigationDirection::Back => MouseNavButton::MouseBack,
            NavigationDirection::Forward => MouseNavButton::MouseForward,
        };
        let snap = self.context_snapshot(window, cx);
        let cfg = self.config.read(cx).config().clone();
        if let Some(target) = keymap::resolve_mouse_target(mouse_btn, &cfg, &snap) {
            cx.stop_propagation();
            let _ = CommandDispatcher::dispatch(&target, self, window, cx);
            self.sync_window_title_and_menus(window, cx);
            cx.notify();
        }
    }

    pub(super) fn handle_menu_bar_action(&mut self, act: MenuBarAction, window: &mut Window, cx: &mut Context<Self>) {
        match act {
            MenuBarAction::ToggleMenu(ix) => {
                self.page_host.update(cx, |ph, cx| ph.dismiss_sidebar_drawer(window, cx));
                self.overlays.update(cx, |ov, cx| {
                    ov.clear(Some(window), cx);
                });
                self.menu_bar.open = if self.menu_bar.open == Some(ix) { None } else { Some(ix) };
                self.menu_bar.scroll = gpui::ScrollHandle::new();
                cx.notify();
            }
            MenuBarAction::HoverMenu(ix) => {
                if self.menu_bar.open.is_some() && self.menu_bar.open != Some(ix) {
                    self.menu_bar.open = Some(ix);
                    self.menu_bar.scroll = gpui::ScrollHandle::new();
                    cx.notify();
                }
            }
            MenuBarAction::CloseMenu => {
                if self.menu_bar.close() {
                    cx.notify();
                }
            }
            MenuBarAction::Dispatch(target) => {
                self.menu_bar.close();
                if let Err(err) = CommandDispatcher::dispatch(&target, self, window, cx) {
                    self.show_toast(err, cx);
                }
                self.sync_window_title_and_menus(window, cx);
                cx.notify();
            }
            MenuBarAction::OpenUrl(url) => {
                platform::host(cx).open_url(url, cx);
            }
        }
    }

    fn resolve_menu_row_bounds(
        &self,
        node: Option<flowie_core::NodeId>,
        anchor_y: gpui::Pixels,
        window: &Window,
        cx: &gpui::App,
    ) -> Option<gpui::Bounds<gpui::Pixels>> {
        let id = node?;
        let np = self.page_host.read(cx).active_node_page(cx)?;
        let bounds = np.read(cx).row_bounds(id, cx)?;
        let win_h = window.viewport_size().height;
        if bounds.size.height > win_h * 0.6 {
            let line = gpui::px(flowie_ui::ui::theme::active_theme(cx).content.body.line_height.max(22.0));
            let half = line * 0.5;
            let top = (anchor_y - half).clamp(bounds.top(), bounds.bottom());
            let bottom = (anchor_y + half).clamp(top, bounds.bottom());
            Some(gpui::Bounds::new(gpui::point(bounds.left(), top), gpui::size(bounds.size.width, (bottom - top).max(gpui::px(1.0)))))
        } else {
            Some(bounds)
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;
    use std::path::PathBuf;
    use std::rc::Rc;

    use flowie_core::{Tree, ROOT};
    use flowie_doc::Workspace;
    use gpui::{Entity, TestAppContext, VisualTestContext};

    use super::*;
    use crate::command_schema::BindingTarget;
    use crate::commands::builtin::register_builtins;
    use crate::commands::{install_commands, CommandRegistry};
    use crate::config::AppConfig;
    use crate::overlays::palette::{PaletteChoice, PaletteMode};

    fn setup_shell(cx: &mut TestAppContext) -> (Entity<AppShell>, &mut VisualTestContext) {
        cx.update(|cx| {
            platform::install_platform(platform::create_host(), cx);
            let mut reg = CommandRegistry::new();
            register_builtins(&mut reg);
            install_commands(reg, cx);
        });
        let mut tree = Tree::new();
        let _ = tree.create_at(ROOT, 0, "Quit test item");
        let (tx, rx) = futures::channel::mpsc::unbounded();
        let mut cfg = AppConfig::default();
        cfg.seen_version = Some(flowie_ui::build_info::running_version().to_string());
        let (shell, vcx) = cx.add_window_view(|window, cx| {
            let mut s = AppShell::new(
                Workspace::new(tree),
                None,
                Vec::new(),
                PathBuf::from("/tmp/flowie-quit-test.json"),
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
        (shell, vcx)
    }

    #[gpui::test]
    fn quit_routes_from_action_palette_and_menu_bar_unify_through_host_without_closing_window(cx: &mut TestAppContext) {
        let (shell, vcx) = setup_shell(cx);
        let quit_calls = Rc::new(Cell::new(0usize));
        let quit_calls_cb = Rc::clone(&quit_calls);
        shell.update(vcx, |s, _| {
            s.external_quit = Some(Rc::new(move |_| {
                quit_calls_cb.set(quit_calls_cb.get() + 1);
            }));
        });

        // 1. Main window Cmd+Q / native menu action dispatch.
        vcx.dispatch_action(DispatchTarget::simple("app.quit"));
        vcx.run_until_parked();
        assert_eq!(quit_calls.get(), 1);
        assert_eq!(vcx.update(|_, cx| cx.windows().len()), 1, "app.quit must delegate to host quit, not only close the window");

        // 2. Command Palette selecting Quit.
        shell.update_in(vcx, |s, window, cx| {
            s.apply_palette_choice(PaletteMode::Commands, PaletteChoice::Command(BindingTarget::simple("app.quit")), window, cx);
        });
        vcx.run_until_parked();
        assert_eq!(quit_calls.get(), 2);

        // 3. In-window MenuBar selecting Quit.
        shell.update_in(vcx, |s, window, cx| {
            s.handle_menu_bar_action(MenuBarAction::Dispatch(BindingTarget::simple("app.quit")), window, cx);
        });
        vcx.run_until_parked();
        assert_eq!(quit_calls.get(), 3);
        assert_eq!(vcx.update(|_, cx| cx.windows().len()), 1);
    }

    #[gpui::test]
    fn explicit_quit_keeps_window_for_app_quit_and_skips_duplicate_flush_on_shutdown(cx: &mut TestAppContext) {
        let (shell, vcx) = setup_shell(cx);

        // Direct CommandHost::quit (fallback without desktop_host) must explicitly quit
        // instead of removing the window on macOS, and must mark flush settled for on_app_quit.
        vcx.dispatch_action(DispatchTarget::simple("app.quit"));
        vcx.run_until_parked();

        assert_eq!(vcx.update(|_, cx| cx.windows().len()), 1, "CommandHost::quit must call cx.quit(), not window.remove_window()");
        shell.update(vcx, |s, cx| {
            assert_eq!(s.test_flush_calls.get(), 1);
            assert!(s.flush_on_app_quit(cx).is_ok());
            assert_eq!(s.test_flush_calls.get(), 1, "on_app_quit must not duplicate flush after explicit quit");
            // A subsequent OS-initiated terminate (settled flag cleared) flushes once.
            assert!(s.flush_on_app_quit(cx).is_ok());
            assert_eq!(s.test_flush_calls.get(), 2);
        });
    }

    #[gpui::test]
    fn save_failure_blocks_quit_prompts_user_and_avoids_duplicate_flush_on_force_quit(cx: &mut TestAppContext) {
        let (shell, vcx) = setup_shell(cx);
        shell.update(vcx, |s, _| {
            *s.test_flush_error.borrow_mut() = Some("disk full".into());
        });

        let allowed = shell.update_in(vcx, |s, window, cx| s.request_quit(window, cx));
        assert!(!allowed, "save failure must block immediate quit");
        assert!(vcx.has_pending_prompt());
        shell.read_with(vcx, |s, _| {
            assert_eq!(s.save_error.as_deref(), Some("disk full"));
            assert_eq!(s.test_flush_calls.get(), 1);
        });

        // Choosing "Keep open" leaves the prompt dismissed without settling quit flush.
        vcx.simulate_prompt_answer(t!("outline.keep_open"));
        vcx.run_until_parked();
        assert!(!vcx.has_pending_prompt());
        shell.read_with(vcx, |s, _| assert!(!s.quit_flush_settled.get()));

        // Retrying quit and choosing "Quit without saving" marks flush settled so on_app_quit skips it.
        let allowed = shell.update_in(vcx, |s, window, cx| s.request_quit(window, cx));
        assert!(!allowed);
        assert!(vcx.has_pending_prompt());
        vcx.simulate_prompt_answer(t!("outline.quit_without_saving"));
        vcx.run_until_parked();
        shell.update(vcx, |s, cx| {
            assert!(s.quit_flush_settled.get());
            assert_eq!(s.test_flush_calls.get(), 2);
            assert!(s.flush_on_app_quit(cx).is_ok());
            assert_eq!(s.test_flush_calls.get(), 2, "force-quit must not retry failing flush in on_app_quit");
        });
    }

    #[gpui::test]
    fn red_button_close_preserves_keep_alive_and_flush_error_guards(cx: &mut TestAppContext) {
        let (shell, vcx) = setup_shell(cx);

        // Save failure prevents closing the window and records save_error.
        shell.update(vcx, |s, _| {
            *s.test_flush_error.borrow_mut() = Some("readonly".into());
        });
        let closed = shell.update_in(vcx, |s, window, cx| s.handle_window_close(window, cx));
        assert!(!closed);
        shell.read_with(vcx, |s, _| assert_eq!(s.save_error.as_deref(), Some("readonly")));

        // With keep_alive_on_close (e.g., macOS Quick Capture hotkey active), red-button close
        // flushes and allows closing without settling app-quit flush.
        shell.update(vcx, |s, _| {
            *s.test_flush_error.borrow_mut() = None;
            s.save_error = None;
            s.keep_alive_on_close = true;
            s.test_flush_calls.set(0);
        });
        let closed = shell.update_in(vcx, |s, window, cx| s.handle_window_close(window, cx));
        assert!(closed);
        shell.update(vcx, |s, cx| {
            assert_eq!(s.test_flush_calls.get(), 1);
            assert!(!s.quit_flush_settled.get(), "keep_alive_on_close must stay resident rather than marking app quit");
            assert!(s.flush_on_app_quit(cx).is_ok());
            assert_eq!(s.test_flush_calls.get(), 2);
        });

        // Without keep_alive_on_close, red-button close triggers explicit quit and avoids duplicate flush.
        shell.update(vcx, |s, _| {
            s.keep_alive_on_close = false;
            s.test_flush_calls.set(0);
        });
        let closed = shell.update_in(vcx, |s, window, cx| s.handle_window_close(window, cx));
        assert!(closed);
        shell.update(vcx, |s, cx| {
            assert_eq!(s.test_flush_calls.get(), 1);
            assert!(s.quit_flush_settled.get());
            assert!(s.flush_on_app_quit(cx).is_ok());
            assert_eq!(s.test_flush_calls.get(), 1);
        });
    }

    #[gpui::test]
    fn toggle_theme_command_flips_system_appearance_persists_and_respects_custom_shortcut(cx: &mut TestAppContext) {
        use flowie_ui::config::ThemeMode;
        use flowie_ui::ui::theme::ActiveTheme;

        cx.update(|cx| {
            platform::install_platform(platform::create_host(), cx);
            let mut reg = CommandRegistry::new();
            register_builtins(&mut reg);
            install_commands(reg, cx);
        });
        let cfg_path = std::env::temp_dir().join(format!("flowie-toggle-theme-test-{}.json", std::process::id()));
        let _ = std::fs::remove_file(&cfg_path);

        let mut tree = Tree::new();
        let _ = tree.create_at(ROOT, 0, "Theme toggle test item");
        let (tx, rx) = futures::channel::mpsc::unbounded();
        let mut cfg = AppConfig::default();
        cfg.theme = ThemeMode::System;
        cfg.light_theme = "celadon-light".into();
        cfg.dark_theme = "tokyonight".into();
        cfg.sidebar_open = true;
        cfg.seen_version = Some(flowie_ui::build_info::running_version().to_string());
        cx.update(|cx| {
            let plat = platform::host(cx);
            keymap::KeymapEngine::install(&cfg, plat.as_ref(), cx);
        });

        let cfg_path_for_shell = cfg_path.clone();
        let (shell, vcx) = cx.add_window_view(|window, cx| {
            let mut s = AppShell::new(Workspace::new(tree), None, Vec::new(), cfg_path_for_shell, cfg, None, Some(tx), rx, false, cx);
            s.attach_window(window, cx);
            s
        });
        vcx.run_until_parked();
        vcx.refresh().unwrap();

        let initial_dark = vcx.update(|_, cx| cx.theme().dark);
        let expected_first_mode = if initial_dark { ThemeMode::Light } else { ThemeMode::Dark };
        let expected_first_id = if initial_dark { "celadon-light" } else { "tokyonight" };

        // 1. Default shortcut toggles from System to the opposite explicit mode.
        let default_stroke = if platform::OS == platform::Os::Mac { "cmd-shift-l" } else { "ctrl-shift-l" };
        vcx.simulate_keystrokes(default_stroke);
        vcx.run_until_parked();
        vcx.refresh().unwrap();

        shell.read_with(vcx, |s, cx| {
            let c = s.config.read(cx).config();
            assert_eq!(c.theme, expected_first_mode);
            assert_eq!(c.light_theme, "celadon-light");
            assert_eq!(c.dark_theme, "tokyonight");
        });
        vcx.update(|_, cx| {
            assert_eq!(cx.theme().dark, !initial_dark);
            assert_eq!(cx.theme().id, expected_first_id);
        });

        // Persisted settings.json records the toggled mode and retains selected themes.
        shell.update(vcx, |s, cx| {
            s.file_service.update(cx, |fs, cx| fs.flush_config_sync(cx));
        });
        let saved = AppConfig::from_json_str(&std::fs::read_to_string(&cfg_path).unwrap()).unwrap();
        assert_eq!(saved.theme, expected_first_mode);
        assert_eq!(saved.light_theme, "celadon-light");
        assert_eq!(saved.dark_theme, "tokyonight");

        // 2. Command Palette execution flips back to the opposite mode.
        let expected_second_mode = if initial_dark { ThemeMode::Dark } else { ThemeMode::Light };
        let expected_second_id = if initial_dark { "tokyonight" } else { "celadon-light" };
        shell.update_in(vcx, |s, window, cx| {
            s.apply_palette_choice(PaletteMode::Commands, PaletteChoice::Command(BindingTarget::simple("app.toggle_theme")), window, cx);
        });
        vcx.run_until_parked();
        vcx.refresh().unwrap();

        shell.read_with(vcx, |s, cx| {
            assert_eq!(s.config.read(cx).config().theme, expected_second_mode);
        });
        vcx.update(|_, cx| {
            assert_eq!(cx.theme().dark, initial_dark);
            assert_eq!(cx.theme().id, expected_second_id);
        });

        // 3. Custom shortcut override takes effect through ConfigStore -> KeymapEngine.
        shell.update(vcx, |s, cx| {
            s.config.update(cx, |store, cx| {
                store.update_mut(cx, |c| c.set_shortcut_override("toggle-theme", vec!["alt-shift-l".into()]));
            });
        });
        vcx.run_until_parked();

        // Old default stroke no longer toggles.
        vcx.simulate_keystrokes(default_stroke);
        vcx.run_until_parked();
        shell.read_with(vcx, |s, cx| {
            assert_eq!(s.config.read(cx).config().theme, expected_second_mode);
        });

        // New custom stroke toggles theme again.
        vcx.simulate_keystrokes("alt-shift-l");
        vcx.run_until_parked();
        vcx.refresh().unwrap();
        shell.read_with(vcx, |s, cx| {
            assert_eq!(s.config.read(cx).config().theme, expected_first_mode);
        });
        vcx.update(|_, cx| {
            assert_eq!(cx.theme().dark, !initial_dark);
            assert_eq!(cx.theme().id, expected_first_id);
        });

        let _ = std::fs::remove_file(&cfg_path);
    }

    #[gpui::test]
    fn recording_active_toggle_theme_shortcut_captures_keystroke_without_toggling_theme(cx: &mut TestAppContext) {
        use crate::command_schema::SettingsTabId;
        use flowie_ui::config::ThemeMode;
        use flowie_ui::ui::theme::ActiveTheme;

        cx.update(|cx| {
            platform::install_platform(platform::create_host(), cx);
            let mut reg = CommandRegistry::new();
            register_builtins(&mut reg);
            install_commands(reg, cx);
        });
        let mut tree = Tree::new();
        let _ = tree.create_at(ROOT, 0, "Record shortcut test");
        let (tx, rx) = futures::channel::mpsc::unbounded();
        let mut cfg = AppConfig::default();
        cfg.theme = ThemeMode::Light;
        cfg.seen_version = Some(flowie_ui::build_info::running_version().to_string());
        cx.update(|cx| {
            let plat = platform::host(cx);
            keymap::KeymapEngine::install(&cfg, plat.as_ref(), cx);
        });

        let (shell, vcx) = cx.add_window_view(|window, cx| {
            let mut s = AppShell::new(
                Workspace::new(tree),
                None,
                Vec::new(),
                PathBuf::from("/tmp/flowie-record-toggle-theme.json"),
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
        vcx.refresh().unwrap();

        let default_stroke = if platform::OS == platform::Os::Mac { "cmd-shift-l" } else { "ctrl-shift-l" };

        // Open Settings -> Shortcuts and begin recording the currently bound `toggle-theme` stroke onto `star`
        // (an unbound shortcut) so we can observe both that recording finishes AND writes `default_stroke`,
        // without triggering `app.toggle_theme`.
        shell.update_in(vcx, |s, window, cx| {
            s.navigate(ShellRoute::Settings(SettingsTabId::Shortcuts), window, cx);
        });
        vcx.run_until_parked();
        vcx.refresh().unwrap();

        let settings = shell.read_with(vcx, |s, cx| s.page_host.read(cx).active_settings_page().expect("settings page open"));
        settings.update_in(vcx, |p, window, cx| {
            p.begin_recording_shortcut("star", None, window, cx);
        });
        vcx.run_until_parked();

        assert!(settings.read_with(vcx, |p, _| p.is_recording()));

        // Dispatch the live `toggle-theme` chord through GPUI window input (not `finish_recording`).
        vcx.simulate_keystrokes(default_stroke);
        vcx.run_until_parked();

        assert!(!settings.read_with(vcx, |p, _| p.is_recording()), "recording should complete after pressing {default_stroke}");
        shell.read_with(vcx, |s, cx| {
            let c = s.config.read(cx).config();
            assert_eq!(c.theme, ThemeMode::Light, "recording {default_stroke} must not toggle theme");
            assert_eq!(keymap::keys_for("star", c), vec![default_stroke], "recording should capture {default_stroke}");
        });
        vcx.update(|_, cx| assert!(!cx.theme().dark));

        // Also re-record `toggle-theme` itself with its currently active stroke (replace slot 0):
        // must finish recording cleanly without toggling theme.
        settings.update_in(vcx, |p, window, cx| {
            p.begin_recording_shortcut("toggle-theme", Some(0), window, cx);
        });
        vcx.run_until_parked();
        vcx.simulate_keystrokes(default_stroke);
        vcx.run_until_parked();

        assert!(!settings.read_with(vcx, |p, _| p.is_recording()));
        shell.read_with(vcx, |s, cx| {
            let c = s.config.read(cx).config();
            assert_eq!(c.theme, ThemeMode::Light, "re-recording {default_stroke} must not toggle theme");
            assert_eq!(keymap::keys_for("toggle-theme", c), vec![default_stroke]);
        });

        // Escape while recording cancels recording without leaving Settings.
        settings.update_in(vcx, |p, window, cx| {
            p.begin_recording_shortcut("toggle-theme", Some(0), window, cx);
        });
        vcx.run_until_parked();
        vcx.simulate_keystrokes("escape");
        vcx.run_until_parked();
        assert!(!settings.read_with(vcx, |p, _| p.is_recording()));
        assert!(shell.read_with(vcx, |s, cx| s.page_host.read(cx).active_settings_page().is_some()));

        // Once recording has ended, pressing `default_stroke` toggles the theme again.
        // Remove the duplicate binding from `star` first so only `toggle-theme` handles it.
        shell.update(vcx, |s, cx| {
            s.config.update(cx, |store, cx| store.update_mut(cx, |c| c.clear_shortcut_override("star")));
        });
        vcx.run_until_parked();
        vcx.simulate_keystrokes(default_stroke);
        vcx.run_until_parked();
        vcx.refresh().unwrap();
        shell.read_with(vcx, |s, cx| {
            assert_eq!(s.config.read(cx).config().theme, ThemeMode::Dark);
        });
        vcx.update(|_, cx| assert!(cx.theme().dark));
    }

    #[gpui::test]
    fn custom_printable_key_binding_does_not_swallow_text_input_in_editor_or_text_field(cx: &mut TestAppContext) {
        use crate::command_schema::SettingsTabId;
        use flowie_ui::config::ThemeMode;

        cx.update(|cx| {
            platform::install_platform(platform::create_host(), cx);
            let mut reg = CommandRegistry::new();
            register_builtins(&mut reg);
            install_commands(reg, cx);
        });
        let mut tree = Tree::new();
        let node = tree.create_at(ROOT, 0, "");
        let (tx, rx) = futures::channel::mpsc::unbounded();
        let mut cfg = AppConfig::default();
        cfg.theme = ThemeMode::Light;
        cfg.seen_version = Some(flowie_ui::build_info::running_version().to_string());
        cfg.set_shortcut_override("toggle-theme", vec!["l".into(), "shift-l".into(), "space".into()]);
        cx.update(|cx| {
            let plat = platform::host(cx);
            keymap::KeymapEngine::install(&cfg, plat.as_ref(), cx);
        });

        let (shell, vcx) = cx.add_window_view(|window, cx| {
            let mut s = AppShell::new(
                Workspace::new(tree),
                None,
                Vec::new(),
                PathBuf::from("/tmp/flowie-printable-key-test.json"),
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
        vcx.refresh().unwrap();

        // 1. Editing a bullet in NodePage: typing `l`, `Shift+L`, and `Space` must insert text, not toggle theme.
        let np = shell.read_with(vcx, |s, cx| s.page_host.read(cx).node_page.clone());
        np.update_in(vcx, |p, window, cx| {
            p.start_edit(flowie_editor::Target::Text(node), 0, window, cx);
        });
        vcx.run_until_parked();
        vcx.refresh().unwrap();

        vcx.simulate_keystrokes("l");
        vcx.simulate_keystrokes("shift-l");
        vcx.simulate_keystrokes("space");
        vcx.run_until_parked();
        vcx.refresh().unwrap();

        shell.read_with(vcx, |s, cx| {
            assert_eq!(s.session.read(cx).ws.tree.node(node).text, "lL ", "outline editing must receive l, L, and space");
            assert_eq!(s.config.read(cx).config().theme, ThemeMode::Light, "typing l/Shift+L/space in editor must not toggle theme");
        });

        // Safe custom chords (`alt-shift-l`, `f9`) still work while editing a bullet.
        shell.update(vcx, |s, cx| {
            s.config.update(cx, |store, cx| {
                store.update_mut(cx, |c| c.set_shortcut_override("toggle-theme", vec!["l".into(), "alt-shift-l".into(), "f9".into()]));
            });
        });
        vcx.run_until_parked();
        vcx.simulate_keystrokes("alt-shift-l");
        vcx.run_until_parked();
        shell.read_with(vcx, |s, cx| {
            assert_eq!(s.config.read(cx).config().theme, ThemeMode::Dark, "safe alt-shift-l chord must still work while editing");
        });
        vcx.simulate_keystrokes("f9");
        vcx.run_until_parked();
        shell.read_with(vcx, |s, cx| {
            assert_eq!(s.config.read(cx).config().theme, ThemeMode::Light, "safe f9 chord must still work while editing");
            assert_eq!(s.session.read(cx).ws.tree.node(node).text, "lL ");
        });

        // Outside editing (block selection mode after Escape), custom single-key `l` still triggers cleanly.
        vcx.simulate_keystrokes("escape");
        vcx.run_until_parked();
        vcx.simulate_keystrokes("l");
        vcx.run_until_parked();
        shell.read_with(vcx, |s, cx| {
            assert_eq!(s.config.read(cx).config().theme, ThemeMode::Dark, "custom single-key l works outside text editing");
            assert_eq!(s.session.read(cx).ws.tree.node(node).text, "lL ");
        });

        // 2. Typing in a TextField (Settings shortcut search): `l`, `Shift+L`, and `Space` must insert text, not toggle theme.
        shell.update(vcx, |s, cx| {
            s.config.update(cx, |store, cx| {
                store.update_mut(cx, |c| {
                    c.theme = ThemeMode::Light;
                    c.set_shortcut_override("toggle-theme", vec!["l".into(), "shift-l".into(), "space".into()]);
                });
            });
        });
        shell.update_in(vcx, |s, window, cx| {
            s.navigate(ShellRoute::Settings(SettingsTabId::Shortcuts), window, cx);
        });
        vcx.run_until_parked();
        vcx.refresh().unwrap();

        let settings = shell.read_with(vcx, |s, cx| s.page_host.read(cx).active_settings_page().expect("settings page open"));
        let search = settings.read_with(vcx, |p, _| p.shortcut_search_field());
        search.update_in(vcx, |f, window, cx| f.focus(window, cx));
        vcx.run_until_parked();
        vcx.refresh().unwrap();

        vcx.simulate_keystrokes("l");
        vcx.simulate_keystrokes("shift-l");
        vcx.simulate_keystrokes("space");
        vcx.run_until_parked();
        vcx.refresh().unwrap();

        assert_eq!(search.read_with(vcx, |f, _| f.text().to_string()), "lL ", "TextField must receive l, L, and space");
        shell.read_with(vcx, |s, cx| {
            assert_eq!(s.config.read(cx).config().theme, ThemeMode::Light, "typing l/Shift+L/space in TextField must not toggle theme");
        });
    }

    #[gpui::test]
    fn ime_window_blur_close_and_quit_cancel_uncommitted_pinyin_and_preserve_confirmed_text(cx: &mut TestAppContext) {
        use crate::outline::node_page::Target;
        use gpui::EntityInputHandler as _;

        let (shell, vcx) = setup_shell(cx);
        let row = shell.update(vcx, |s, cx| {
            s.session.update(cx, |sess, cx| {
                let id = sess.ws.tree.create_at(ROOT, 1, "已确认");
                sess.commit_structure(None, None, None, false, false, cx);
                id
            })
        });
        let np = shell.read_with(vcx, |s, cx| s.page_host.read(cx).node_page.clone());
        np.update_in(vcx, |p, _window, cx| p.refresh(false, cx));
        vcx.run_until_parked();

        // 1. Window deactivation cancels uncommitted pinyin without committing it.
        np.update_in(vcx, |p, window, cx| {
            window.activate_window();
            p.start_edit(Target::Text(row), "已确认".len(), window, cx);
            p.replace_and_mark_text_in_range(None, "nihao", None, window, cx);
            assert!(p.is_composing());
        });
        vcx.run_until_parked();
        vcx.deactivate_window();
        vcx.run_until_parked();
        np.read_with(vcx, |p, cx| {
            assert!(!p.is_composing(), "window blur must cancel uncommitted composition");
            assert_eq!(p.edit_text(cx), "已确认");
            assert_eq!(p.session.read(cx).ws.tree.node(row).text, "已确认");
        });

        // 2. Window close with keep_alive_on_close cancels composition before hiding.
        np.update_in(vcx, |p, window, cx| {
            p.start_edit(Target::Text(row), "已确认".len(), window, cx);
            p.replace_and_mark_text_in_range(None, "shijie", None, window, cx);
        });
        shell.update(vcx, |s, _| s.keep_alive_on_close = true);
        let closed = shell.update_in(vcx, |s, window, cx| s.handle_window_close(window, cx));
        assert!(closed);
        np.read_with(vcx, |p, cx| {
            assert!(!p.is_composing(), "window close must cancel uncommitted composition");
            assert_eq!(p.edit_text(cx), "已确认");
            assert_eq!(p.session.read(cx).ws.tree.node(row).text, "已确认");
        });

        // 3. Explicit quit cancels composition without committing uncommitted pinyin.
        np.update_in(vcx, |p, window, cx| {
            p.start_edit(Target::Text(row), "已确认".len(), window, cx);
            p.replace_and_mark_text_in_range(None, "tuichu", None, window, cx);
        });
        let allowed = shell.update_in(vcx, |s, window, cx| s.request_quit(window, cx));
        assert!(allowed);
        np.read_with(vcx, |p, cx| {
            assert!(!p.is_composing(), "quit must cancel uncommitted composition");
            assert_eq!(p.session.read(cx).ws.tree.node(row).text, "已确认");
        });
    }
}
