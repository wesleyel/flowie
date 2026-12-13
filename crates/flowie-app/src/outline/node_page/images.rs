//! Image bullets inside `NodePage`: paste/drop/pick insertion, copy, and row thumbnail rendering.

use std::path::{Path, PathBuf};

use flowie_core::images::{self, BlobInfo};
use flowie_core::{BlockKind, Caret, Item, NodeId};
use gpui::{div, img, prelude::*, px, AnyElement, App, Context, ImageSource, MouseButton, ObjectFit, StyledImage, Window};

use crate::page::PageEvent;
use flowie_ui::i18n::t;
use flowie_ui::image::{image_box, image_slot_for, insert_image_nodes, is_image_path};
use flowie_ui::platform::{self, OpenSpec, PickedFile};
use flowie_ui::ui::theme::{ActiveTheme, ContentMetrics};

use super::{BlockSel, Edit, NodePage, Target};

pub struct PreviewTargetNode(pub Option<NodeId>);

impl gpui::Global for PreviewTargetNode {}

impl NodePage {
    pub(super) fn scaled_image_frame(info: Option<&BlobInfo>, col_w: f32, depth: u16, content: &ContentMetrics) -> (f32, f32) {
        let (base_w, base_h) = image_box(info);
        if col_w <= 0. {
            return (base_w + 4., base_h + 4.);
        }
        let avail_w = super::heights::row_text_width(col_w, depth, BlockKind::Image, content);
        let max_inner_w = (avail_w - 4.).max(1.);
        let scale = (max_inner_w / base_w.max(1.)).min(1.);
        let inner_w = (base_w * scale).round().max(1.);
        let inner_h = (base_h * scale).round().max(1.);
        (inner_w + 4., inner_h + 4.)
    }
    fn image_slot(&self, cx: &App) -> (NodeId, usize, Option<NodeId>) {
        let editing = self.editing_node().filter(|id| *id != self.model.zoom && !id.is_virtual());
        let last_selected = self.block_ids().last().copied();
        let s = self.session.read(cx);
        image_slot_for(&s.ws.tree, editing, last_selected, self.model.zoom)
    }

    pub fn insert_images(
        &mut self,
        files: Vec<Vec<u8>>,
        slot: Option<(NodeId, usize)>,
        window: Option<&mut Window>,
        cx: &mut Context<Self>,
    ) -> Vec<NodeId> {
        let _ = window;
        let before = self.caret();
        let was_editing_text = matches!(self.edit.as_ref().map(|e| e.target), Some(Target::Text(_)));
        let (parent, index, reuse) = match slot {
            Some((p, i)) => (p, i, None),
            None => self.image_slot(cx),
        };
        let mut names = Vec::with_capacity(files.len());
        let mut error = None;
        for bytes in files {
            let res = self.session.update(cx, |s, _| s.store_image_bytes(&bytes));
            match res {
                Ok(n) => names.push(n),
                Err(e) => error = Some(e),
            }
        }
        let made = self.session.update(cx, |s, _| {
            let made = insert_image_nodes(&mut s.ws.tree, parent, index, reuse, names);
            if !made.is_empty() {
                s.ws.tree.set_collapsed(parent, false);
            }
            made
        });
        if let Some(e) = error {
            cx.emit(PageEvent::Toast(e));
        }
        if let Some(&last) = made.last() {
            let len = self.session.read(cx).ws.tree.content(last).text.len();
            let offset = match before {
                Some(Caret { node, offset, .. }) if was_editing_text && node == last => offset.min(len),
                _ => len,
            };
            self.model.block = None;
            self.close_inline();
            self.set_edit_only(Some(Edit::new(Target::Text(last), offset)), cx);
            self.commit_structure(before, false, cx);
        }
        cx.notify();
        made
    }

    pub fn insert_image_files(&mut self, paths: &[PathBuf], slot: Option<(NodeId, usize)>, cx: &mut Context<Self>) {
        let mut files = Vec::new();
        for p in paths {
            match std::fs::metadata(p) {
                Ok(m) if m.len() as usize > images::MAX_BYTES => {
                    cx.emit(PageEvent::Toast(t!("image.too_large").to_string()));
                }
                Ok(_) => match std::fs::read(p) {
                    Ok(b) => files.push(b),
                    Err(e) => cx.emit(PageEvent::Toast(t!("package.import.unreadable", path = p.display(), error = e))),
                },
                Err(e) => cx.emit(PageEvent::Toast(t!("package.import.unreadable", path = p.display(), error = e))),
            }
        }
        if !files.is_empty() {
            self.insert_images(files, slot, None, cx);
        }
    }

    pub fn pick_and_insert_images(&mut self, slot: Option<(NodeId, usize)>, cx: &mut Context<Self>) {
        let slot = slot.or_else(|| {
            let (p, i, reuse) = self.image_slot(cx);
            reuse.is_none().then_some((p, i))
        });
        let task = platform::host(cx).pick_files(
            OpenSpec {
                accept: "image/png,image/jpeg,image/gif,image/webp,image/svg+xml,.png,.jpg,.jpeg,.gif,.webp,.svg",
                prompt: t!("image.prompt"),
                multiple: true,
            },
            cx,
        );
        cx.spawn(async move |page, cx| match task.await {
            Ok(Some(files)) => {
                let mut paths = Vec::new();
                let mut raw = Vec::new();
                for f in files {
                    match f {
                        PickedFile::Path(p) => paths.push(p),
                        PickedFile::Bytes { bytes, .. } => raw.push(bytes),
                    }
                }
                let _ = page.update(cx, |this, cx| {
                    if !paths.is_empty() {
                        this.insert_image_files(&paths, slot, cx);
                    }
                    if !raw.is_empty() {
                        this.insert_images(raw, slot, None, cx);
                    }
                });
            }
            Ok(None) => {}
            Err(err) => {
                let _ = page.update(cx, |_, cx| {
                    cx.emit(PageEvent::Toast(err.display_message()));
                });
            }
        })
        .detach();
    }

    pub fn paste_images(&mut self, item: &gpui::ClipboardItem, cx: &mut Context<Self>) -> bool {
        let mut files = Vec::new();
        let mut paths = Vec::new();
        for e in item.entries() {
            match e {
                gpui::ClipboardEntry::Image(i) => files.push(i.bytes.clone()),
                gpui::ClipboardEntry::ExternalPaths(p) => paths.extend(p.paths().iter().filter(|p| is_image_path(p)).cloned()),
                gpui::ClipboardEntry::String(_) => {}
            }
        }
        if files.is_empty() && paths.is_empty() {
            return false;
        }
        if !files.is_empty() {
            self.insert_images(files, None, None, cx);
        } else {
            self.insert_image_files(&paths, None, cx);
        }
        true
    }

    pub fn row_image<'a>(&self, id: NodeId, cx: &'a App) -> Option<(ImageSource, Option<&'a BlobInfo>)> {
        let s = self.session.read(cx);
        let n = s.ws.tree.content(id);
        if n.image.is_empty() || n.kind != BlockKind::Image {
            return None;
        }
        let info = s.ws.blobs.get(&n.image);
        s.image_source(&n.image).map(|src| (src, info))
    }

    pub fn render_row_image(&mut self, id: NodeId, depth: u16, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let col_w = if self.heights.column > 0. { self.heights.column } else { self.content_width(window, cx) };
        let (path, (w, h), key, src_id) = {
            let s = self.session.read(cx);
            let src_id = s.ws.tree.source(id);
            let n = s.ws.tree.node(src_id);
            if n.image.is_empty() || n.kind != BlockKind::Image {
                return None;
            }
            let info = s.ws.blobs.get(&n.image);
            let src = s.image_source(&n.image)?;
            (src, Self::scaled_image_frame(info, col_w, depth, &cx.theme().content), n.image.clone(), src_id)
        };
        let theme = cx.theme();
        let inner_radius = flowie_ui::ui::theme::Radii::inner(theme.radius.md);
        let missing = t!("image.missing");
        Some(
            div()
                .id(("image", id.as_usize()))
                .mt(px(2.))
                .mb(px(4.))
                .w(px(w))
                .h(px(h))
                .max_w_full()
                .p(px(1.))
                .border_1()
                .border_color(theme.colors.divider)
                .bg(theme.colors.input_bg)
                .rounded(theme.radius.md)
                .overflow_hidden()
                .cursor_pointer()
                .child(
                    img(path)
                        .size_full()
                        .rounded(inner_radius)
                        .object_fit(ObjectFit::Contain)
                        .with_fallback(move || {
                            div()
                                .size_full()
                                .rounded(inner_radius)
                                .flex()
                                .items_center()
                                .justify_center()
                                .bg(theme.colors.code_bg)
                                .text_color(theme.colors.muted)
                                .text_size(px(12.))
                                .child(missing)
                                .into_any_element()
                        })
                        .with_loading(move || div().size_full().rounded(inner_radius).bg(theme.colors.code_bg).into_any_element()),
                )
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, ev: &gpui::MouseDownEvent, window, cx| {
                        let Some(cap) = this.image_capsule(id, cx) else { return };
                        cx.stop_propagation();
                        this.set_edit_only(None, cx);
                        this.set_block_only(Some(BlockSel { anchor: id, head: id }), cx);
                        this.open_capsule_panel(cap, ev.position, window, cx);
                    }),
                )
                .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                    this.set_edit_only(None, cx);
                    this.set_block_only(Some(BlockSel { anchor: id, head: id }), cx);
                    if ev.click_count() >= 2 {
                        cx.set_global(PreviewTargetNode(Some(src_id)));
                        cx.emit(PageEvent::ShowImagePreview { key: key.clone() });
                    } else {
                        cx.notify();
                    }
                }))
                .into_any_element(),
        )
    }

    pub fn preview_selected_image(&mut self, cx: &mut Context<Self>) -> bool {
        let ids = self.block_ids();
        match ids.as_slice() {
            [id] if self.row_image(*id, cx).is_some() => {
                let (src_id, key) = {
                    let s = self.session.read(cx);
                    let src_id = s.ws.tree.source(*id);
                    (src_id, s.ws.tree.node(src_id).image.clone())
                };
                cx.set_global(PreviewTargetNode(Some(src_id)));
                cx.emit(PageEvent::ShowImagePreview { key });
                true
            }
            _ => false,
        }
    }

    pub fn copy_selected_image(&self, cx: &mut App) -> bool {
        let ids = self.block_ids();
        let [id] = ids.as_slice() else { return false };
        self.copy_image(*id, cx)
    }

    /// Copy image bullet `id`'s picture; false when it is not an image or cannot be read.
    pub fn copy_image(&self, id: NodeId, cx: &mut App) -> bool {
        let (is_image, name, bytes) = {
            let s = self.session.read(cx);
            let content = s.ws.tree.content(id);
            let is_image = content.kind == BlockKind::Image;
            let name = content.image.clone();
            let bytes = if is_image { s.read_image_bytes(&name) } else { None };
            (is_image, name, bytes)
        };
        if !is_image {
            return false;
        }
        let Some(bytes) = bytes else { return false };
        let format = match images::mime_of(&name) {
            "image/jpeg" => gpui::ImageFormat::Jpeg,
            "image/gif" => gpui::ImageFormat::Gif,
            "image/webp" => gpui::ImageFormat::Webp,
            "image/svg+xml" => gpui::ImageFormat::Svg,
            _ => gpui::ImageFormat::Png,
        };
        platform::host(cx).write_clipboard(gpui::ClipboardItem::new_image(&gpui::Image::from_bytes(format, bytes)), cx);
        true
    }

    pub fn resolve_item_images(&mut self, items: &mut [Item], base: Option<&Path>, cx: &mut Context<Self>) {
        for it in items.iter_mut() {
            if it.kind == BlockKind::Image && it.image.is_empty() {
                it.kind = BlockKind::Bullet;
            } else if it.kind == BlockKind::Image && !self.session.read(cx).has_image(&it.image) {
                let stored = base.and_then(|b| {
                    let path = b.join(it.image.trim_start_matches("./"));
                    let bytes = std::fs::read(&path).ok()?;
                    self.session.update(cx, |s, _| s.store_image_bytes(&bytes).ok())
                });
                match stored {
                    Some(name) => it.image = name,
                    None => {
                        it.text = format!("![{}]({})", it.text, it.image);
                        it.kind = BlockKind::Bullet;
                        it.image.clear();
                    }
                }
            }
            self.resolve_item_images(&mut it.children, base, cx);
        }
    }
}
