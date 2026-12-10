//! Package open/import and document export for `AppShell`.

use std::path::{Path, PathBuf};

#[cfg(feature = "debug-api")]
use flowie_core::NodeId;
use flowie_core::{io, Item};
use gpui::{App, Context};

use super::AppShell;
#[cfg(feature = "debug-api")]
use super::PendingWindowOp;
use flowie_commands::ExportKind;
#[cfg(feature = "debug-api")]
use flowie_commands::OverlayRequest;
#[cfg(feature = "debug-api")]
use flowie_overlays::palette::PaletteMode;
#[cfg(feature = "debug-api")]
use flowie_services::file_service::PreparedPackage;
use flowie_services::file_service::{FileEvent, FileService};
use flowie_services::session::SessionEvent;
use flowie_ui::i18n::t;
use flowie_ui::platform::{self, SaveSpec};

impl AppShell {
    pub fn open_package_file(&mut self, path: &Path, cx: &mut Context<Self>) {
        self.file_service.update(cx, |fs, cx| {
            fs.open_package_path(path.to_path_buf(), cx);
        });
    }

    pub fn open_package_bytes(&mut self, name: String, bytes: Vec<u8>, cx: &mut Context<Self>) {
        self.file_service.update(cx, |fs, cx| {
            fs.open_package_picked(platform::PickedFile::Bytes { name, bytes }, cx);
        });
    }

    pub(crate) fn reset_workspace_now(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        let db_path = self.session.read(cx).db_path.clone();
        let save_tx = self.save_status_tx.clone();
        self.session.update(cx, |s, _| FileService::reset_workspace(&mut s.ws, db_path.as_deref(), save_tx))?;
        self.session.update(cx, |s, cx| {
            s.saved_searches.clear();
            s.ws.tree.take_journal();
            s.ws.persist();
            cx.emit(SessionEvent::WorkspaceReset);
        });
        Ok(())
    }

    #[cfg(feature = "debug-api")]
    pub(crate) fn shot_clear_overlays_and_toasts(&mut self, cx: &mut Context<Self>) {
        self.menu_bar.close();
        self.toast = None;
        self.toast_timer = None;
        self.overlays.update(cx, |ov, cx| {
            let _ = ov.clear(None, cx);
        });
        self.page_host.update(cx, |ph, cx| {
            ph.node_page.update(cx, |np, _| {
                np.popover.close();
                np.inline = None;
                np.popup_scroll = gpui::ScrollHandle::new();
            });
        });
    }

    #[cfg(feature = "debug-api")]
    pub(crate) fn shot_open_palette_jump(&mut self, query: String, cx: &mut Context<Self>) {
        self.pending_ops.push(PendingWindowOp::OpenPaletteWithQuery { mode: PaletteMode::Jump, query });
        cx.notify();
    }

    #[cfg(feature = "debug-api")]
    pub(crate) fn shot_inline_confirm(&mut self, cx: &mut Context<Self>) {
        self.pending_ops.push(PendingWindowOp::InlineConfirm);
        cx.notify();
    }

    #[cfg(feature = "debug-api")]
    pub(crate) fn shot_open_calendar(&mut self, cx: &mut Context<Self>) {
        self.pending_ops.push(PendingWindowOp::OpenOverlay(OverlayRequest::Calendar));
        cx.notify();
    }

    #[cfg(feature = "debug-api")]
    pub(crate) fn shot_open_bullet_menu(&mut self, anchor: gpui::Point<gpui::Pixels>, root: NodeId, id: NodeId, cx: &mut Context<Self>) {
        self.pending_ops.push(PendingWindowOp::OpenContextMenu { anchor, root, ids: vec![id] });
        cx.notify();
    }

    #[cfg(feature = "debug-api")]
    pub(crate) fn shot_open_package_export(
        &mut self,
        id: NodeId,
        description: Option<String>,
        include_completed: Option<bool>,
        cx: &mut Context<Self>,
    ) {
        self.pending_ops.push(PendingWindowOp::OpenExportPackageConfigured { roots: vec![id], description, include_completed });
        cx.notify();
    }

    #[cfg(feature = "debug-api")]
    pub(crate) fn shot_open_package_file_sync(&mut self, path: &Path, cx: &mut Context<Self>) -> bool {
        let bytes = match std::fs::read(path) {
            Ok(b) => b,
            Err(e) => {
                self.show_toast(t!("package.import.unreadable", path = path.display(), error = e), cx);
                return false;
            }
        };
        let len = bytes.len();
        match flowie_core::package::Package::read(&bytes) {
            Ok(package) => match self.session.read(cx).compare_package(&package) {
                Ok(comparison) => {
                    self.pending_ops.push(PendingWindowOp::OpenPackageImport(PreparedPackage { package, comparison, bytes: len }));
                    cx.notify();
                    true
                }
                Err(msg) => {
                    self.show_toast(msg, cx);
                    false
                }
            },
            Err(e) => {
                let msg = match e {
                    flowie_core::package::PackageError::Newer(_) => t!("package.import.newer").to_string(),
                    flowie_core::package::PackageError::TooLarge => t!("package.import.too_large").to_string(),
                    flowie_core::package::PackageError::NotAPackage => t!("package.import.not_a_package").to_string(),
                    flowie_core::package::PackageError::Damaged(_) => t!("package.import.damaged").to_string(),
                };
                self.show_toast(msg, cx);
                false
            }
        }
    }

    #[cfg(feature = "debug-api")]
    pub(crate) fn shot_open_image_preview(&mut self, key: String, node: Option<NodeId>, cx: &mut Context<Self>) {
        let node = node.map(|target| {
            let sess = self.page_host.read(cx).active_session(cx);
            let s = sess.read(cx);
            s.ws.tree.source(target)
        });
        self.pending_ops.push(PendingWindowOp::ShowImagePreview { key, node });
        cx.notify();
    }

    #[cfg(feature = "debug-api")]
    pub(crate) fn shot_dispatch(&mut self, target: flowie_ui::command_schema::BindingTarget, cx: &mut Context<Self>) {
        self.pending_ops.push(PendingWindowOp::Dispatch(target));
        cx.notify();
    }

    #[cfg(feature = "debug-api")]
    pub(crate) fn shot_open_format_menu(&mut self, anchor: gpui::Point<gpui::Pixels>, sel: std::ops::Range<usize>, cx: &mut Context<Self>) {
        self.pending_ops.push(PendingWindowOp::OpenFormatMenu { anchor, sel });
        cx.notify();
    }

    #[cfg(feature = "debug-api")]
    pub(crate) fn shot_calendar_open_day(&mut self, date: String, cx: &mut Context<Self>) {
        self.pending_ops.push(PendingWindowOp::CalendarOpenDay(date));
        cx.notify();
    }

    #[cfg(feature = "debug-api")]
    pub(crate) fn shot_clear_toast(&mut self, cx: &mut Context<Self>) {
        self.toast = None;
        self.toast_timer = None;
        cx.notify();
    }

    pub(super) fn spawn_save_export(
        &mut self,
        file_name: String,
        mime: &'static str,
        bytes: Vec<u8>,
        extra_images: Vec<(PathBuf, String)>,
        cx: &mut App,
    ) {
        let task = platform::host(cx).pick_save_target(SaveSpec { file_name, mime }, cx);
        let file_service = self.file_service.clone();
        let shell_weak = self.page_host.read(cx).node_page.downgrade();
        let _ = shell_weak;
        cx.spawn(async move |cx| {
            let res = task.await;
            cx.update(|cx| match res {
                Ok(Some(target)) => {
                    file_service.update(cx, |fs, cx| fs.write_export(target, bytes, extra_images, cx));
                }
                Ok(None) => {}
                Err(err) => {
                    file_service.update(cx, |_, cx| {
                        cx.emit(FileEvent::ErrorToast(err.display_message()));
                    });
                }
            });
        })
        .detach();
    }

    pub(super) fn export_document_items(&mut self, title: String, mut items: Vec<Item>, kind: ExportKind, cx: &mut App) {
        if items.is_empty() {
            let msg = t!("toast.nothing_to_export").to_string();
            self.toast = Some(msg);
            return;
        }
        if let Some(np) = self.page_host.read(cx).active_node_page(cx) {
            np.update(cx, |np, cx| np.resolve_item_images(&mut items, None, cx));
        }
        let mut used_images = Vec::new();
        fn walk_imgs(items: &[Item], out: &mut Vec<String>) {
            for item in items {
                if !item.image.is_empty() && !out.contains(&item.image) {
                    out.push(item.image.clone());
                }
                walk_imgs(&item.children, out);
            }
        }
        walk_imgs(&items, &mut used_images);
        let extra_images = self.session.read(cx).ws.image_dir.as_ref().map_or_else(Vec::new, |dir| {
            used_images
                .into_iter()
                .filter_map(|name| {
                    let p = dir.path(&name)?;
                    Some((p, name))
                })
                .collect()
        });
        let (ext, mime, text) = match kind {
            ExportKind::Opml => ("opml", "text/xml;charset=utf-8", io::to_opml(&title, &items)),
            ExportKind::Markdown => ("md", "text/markdown;charset=utf-8", io::to_markdown(&items)),
            ExportKind::Text => ("txt", "text/plain;charset=utf-8", io::to_plain_text(&items)),
        };
        let safe = title.chars().map(|c| if "/\\:*?\"<>|".contains(c) || c.is_control() { '-' } else { c }).take(60).collect::<String>();
        let stem = safe.trim().trim_matches('.');
        let stem = if stem.is_empty() { "Flowie" } else { stem };
        let file_name = format!("{stem}.{ext}");
        self.spawn_save_export(file_name, mime, text.into_bytes(), extra_images, cx);
    }
}
