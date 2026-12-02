//! Image bullets in the app: storing files (`flowie_core::images`), adding
//! them (paste, drop, Insert Image…, agents), showing them in a row and in
//! a full-window preview.

use std::path::{Path, PathBuf};

use flowie_core::images::{self, BlobInfo};
use flowie_core::{BlockKind, NodeId, ROOT};
use gpui::{div, img, prelude::*, px, AnyElement, Context, ImageSource, MouseButton, ObjectFit, StyledImage, Window};

use crate::app::host::{self, OpenSpec, PickedFile};
use crate::app::i18n::t;
use crate::outline::{BlockSel, Edit, InsertImage, Outline, Target};

/// Widest and tallest an image shows in a row, in points.
const MAX_W: f32 = 560.;
const MAX_H: f32 = 360.;

/// Files whose extension says image.
pub fn is_image_path(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| ["png", "jpg", "jpeg", "gif", "webp", "svg"].contains(&e.to_ascii_lowercase().as_str()))
}

pub(crate) fn image_error(error: images::ImageError) -> String {
    match error {
        images::ImageError::Unsupported => t!("image.unsupported").to_string(),
        images::ImageError::TooLarge => t!("image.too_large").to_string(),
        images::ImageError::Io(message) => message,
    }
}

impl Outline {
    /// Store image bytes; the name a bullet refers to them by.
    pub fn store_image(&mut self, bytes: &[u8]) -> Result<String, String> {
        let info = host::images::store(&self.ws, bytes).map_err(image_error)?;
        let name = info.name.clone();
        self.record_image(info);
        Ok(name)
    }

    pub(crate) fn has_image(&self, name: &str) -> bool {
        host::images::has(&self.ws, name)
    }

    pub(crate) fn read_image_bytes(&self, name: &str) -> Option<Vec<u8>> {
        host::images::read(&self.ws, name)
    }

    pub(crate) fn record_image(&mut self, info: BlobInfo) {
        self.ws.record_blob(info);
    }

    /// Where a new image goes: into the non-image bullet being edited (converting
    /// it to an image bullet and keeping its text as the caption), else after the
    /// edited image bullet or last selected bullet, else at the end of the page.
    fn image_slot(&self) -> (NodeId, usize, Option<NodeId>) {
        let editing = self.editing_node().filter(|id| *id != self.zoom && !id.is_virtual());
        let last_selected = self.block_ids().last().copied();
        image_slot_for(&self.ws.tree, editing, last_selected, self.zoom)
    }

    /// Add images as bullets at `slot` (or `image_slot`), one undo step.
    /// Returns the new bullets; problems are toasted.
    pub fn insert_images(&mut self, files: Vec<Vec<u8>>, slot: Option<(NodeId, usize)>, cx: &mut Context<Self>) -> Vec<NodeId> {
        let before = self.edit.as_ref().and_then(|e| match e.target {
            Target::Text(id) | Target::Note(id) => Some(flowie_core::Caret { node: id, offset: e.caret() }),
            _ => None,
        });
        let was_editing_text = matches!(self.edit.as_ref().map(|e| e.target), Some(Target::Text(_)));
        let (parent, index, reuse) = match slot {
            Some((p, i)) => (p, i, None),
            None => self.image_slot(),
        };
        let mut names = Vec::with_capacity(files.len());
        let mut error = None;
        for bytes in files {
            match self.store_image(&bytes) {
                Ok(n) => names.push(n),
                Err(e) => error = Some(e),
            }
        }
        let made = insert_image_nodes(&mut self.ws.tree, parent, index, reuse, names);
        if let Some(e) = error {
            self.toast(e);
        }
        if let Some(&last) = made.last() {
            self.ws.tree.set_collapsed(parent, false);
            // Keep the caret where it was when converting the edited bullet, else at the end of the new caption.
            let len = self.ws.tree.node(last).text.len();
            let offset = match before {
                Some(c) if was_editing_text && c.node == last => c.offset.min(len),
                _ => len,
            };
            self.block = None;
            self.inline = None;
            self.edit = Some(Edit::new(Target::Text(last), offset));
            self.commit_structure(before, cx);
        }
        cx.notify();
        made
    }

    /// Image files by path (drop, Insert Image…).
    pub fn insert_image_files(&mut self, paths: &[PathBuf], slot: Option<(NodeId, usize)>, cx: &mut Context<Self>) {
        let mut files = Vec::new();
        for p in paths {
            match std::fs::metadata(p) {
                Ok(m) if m.len() as usize > images::MAX_BYTES => self.toast(t!("image.too_large")),
                Ok(_) => match std::fs::read(p) {
                    Ok(b) => files.push(b),
                    Err(e) => self.toast(t!("package.import.unreadable", path = p.display(), error = e)),
                },
                Err(e) => self.toast(t!("package.import.unreadable", path = p.display(), error = e)),
            }
        }
        if !files.is_empty() {
            self.insert_images(files, slot, cx);
        }
    }

    /// File → Insert Image…
    pub fn insert_image(&mut self, _: &InsertImage, _: &mut Window, cx: &mut Context<Self>) {
        self.pick_images(None, cx);
    }

    /// Ask for image files, then add them at `slot` (or where the caret is).
    pub fn pick_images(&mut self, slot: Option<(NodeId, usize)>, cx: &mut Context<Self>) {
        let slot = slot.or_else(|| {
            let (p, i, reuse) = self.image_slot();
            reuse.is_none().then_some((p, i))
        });
        host::files::pick(
            OpenSpec {
                accept: "image/png,image/jpeg,image/gif,image/webp,image/svg+xml,.png,.jpg,.jpeg,.gif,.webp,.svg",
                prompt: t!("image.prompt"),
                multiple: true,
            },
            cx,
            move |files, this, cx| {
                let mut paths = Vec::new();
                let mut raw = Vec::new();
                for f in files {
                    match f {
                        PickedFile::Path(p) => paths.push(p),
                        PickedFile::Bytes { bytes, .. } => raw.push(bytes),
                    }
                }
                if !paths.is_empty() {
                    this.insert_image_files(&paths, slot, cx);
                }
                if !raw.is_empty() {
                    this.insert_images(raw, slot, cx);
                }
            },
        );
    }

    /// Images on the clipboard (copied pixels, or image files copied in the
    /// file manager); true if there were any.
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
            self.insert_images(files, None, cx);
        } else {
            self.insert_image_files(&paths, None, cx);
        }
        true
    }

    /// The image a row shows, with its file's metadata.
    pub fn row_image(&self, id: NodeId) -> Option<(ImageSource, Option<&BlobInfo>)> {
        let n = self.ws.tree.node(self.ws.tree.source(id));
        if n.image.is_empty() || self.ws.tree.node(id).kind != BlockKind::Image {
            return None;
        }
        let info = self.ws.blobs.get(&n.image);
        host::images::source(&self.ws, &n.image).map(|src| (src, info))
    }

    /// The size an image shows at in a row (points): raster pixel size at 2×
    /// (SVG in logical pixels at 1×), scaled down to fit.
    pub fn image_box(info: Option<&BlobInfo>) -> (f32, f32) {
        let (w, h) = info.map_or((MAX_W, MAX_H * 0.6), |b| {
            let scale = if b.mime == "image/svg+xml" { 1. } else { 2. };
            (b.width as f32 / scale, b.height as f32 / scale)
        });
        let scale = (MAX_W / w).min(MAX_H / h).min(1.0);
        ((w * scale).max(16.), (h * scale).max(16.))
    }

    /// The picture part of an image row.
    pub fn render_row_image(&mut self, id: NodeId, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (path, info) = self.row_image(id)?;
        let (w, h) = Self::image_box(info);
        let theme = self.theme;
        let missing = t!("image.missing");
        Some(
            div()
                .id(("image", id.as_usize()))
                .mt(px(2.))
                .mb(px(4.))
                .w(px(w))
                .h(px(h))
                .max_w_full()
                .rounded(px(6.))
                .overflow_hidden()
                .cursor_pointer()
                .child(
                    img(path)
                        .size_full()
                        .object_fit(ObjectFit::Contain)
                        .with_fallback(move || {
                            div()
                                .size_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .bg(theme.code_bg)
                                .text_color(theme.muted)
                                .text_size(px(12.))
                                .child(missing)
                                .into_any_element()
                        })
                        .with_loading(move || div().size_full().bg(theme.code_bg).into_any_element()),
                )
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, _, cx| {
                    if ev.click_count() >= 2 {
                        this.open_image_preview(id, cx);
                    } else {
                        // Select the bullet; Space or a double-click opens the preview.
                        this.edit = None;
                        this.block = Some(BlockSel { anchor: id, head: id });
                        cx.notify();
                    }
                }))
                .into_any_element(),
        )
    }

    pub fn open_image_preview(&mut self, id: NodeId, cx: &mut Context<Self>) {
        let src = self.ws.tree.source(id);
        if self.row_image(id).is_some() {
            self.image_preview = Some(src);
            cx.notify();
        }
    }

    /// Space with one image bullet selected opens its preview. True if it did.
    pub fn preview_selected_image(&mut self, cx: &mut Context<Self>) -> bool {
        let ids = self.block_ids();
        match ids.as_slice() {
            [id] if self.row_image(*id).is_some() => {
                self.open_image_preview(*id, cx);
                true
            }
            _ => false,
        }
    }

    pub fn image_preview_key(&mut self, ev: &gpui::KeyDownEvent, cx: &mut Context<Self>) {
        if matches!(ev.keystroke.key.as_str(), "escape" | "space" | "enter") {
            self.image_preview = None;
            cx.stop_propagation();
            cx.notify();
        }
    }

    pub fn render_image_preview(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let id = self.image_preview?;
        let Some((path, _)) = self.ws.tree.contains(id).then(|| self.row_image(id)).flatten() else {
            self.image_preview = None;
            return None;
        };
        let caption = flowie_core::markup::plain_text(&self.ws.tree.node(id).text);
        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .p(px(32.))
                .bg(gpui::black().opacity(0.82))
                .occlude()
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.image_preview = None;
                        cx.notify();
                    }),
                )
                .child(div().flex_1().min_h_0().w_full().child(img(path).size_full().object_fit(ObjectFit::ScaleDown)))
                .children((!caption.is_empty()).then(|| div().text_color(gpui::white()).text_size(px(14.)).child(caption)))
                .child(div().text_size(px(11.)).text_color(gpui::white().opacity(0.5)).child(t!("image.preview_hint")))
                .into_any_element(),
        )
    }

    /// ⌘C with one image bullet selected copies the picture (other apps paste it).
    pub fn copy_selected_image(&self, cx: &mut Context<Self>) -> bool {
        let ids = self.block_ids();
        let [id] = ids.as_slice() else { return false };
        let name = self.ws.tree.node(self.ws.tree.source(*id)).image.clone();
        if self.ws.tree.node(*id).kind != BlockKind::Image {
            return false;
        }
        let Some(bytes) = self.read_image_bytes(&name) else { return false };
        let format = match images::mime_of(&name) {
            "image/jpeg" => gpui::ImageFormat::Jpeg,
            "image/gif" => gpui::ImageFormat::Gif,
            "image/webp" => gpui::ImageFormat::Webp,
            "image/svg+xml" => gpui::ImageFormat::Svg,
            _ => gpui::ImageFormat::Png,
        };
        cx.write_to_clipboard(gpui::ClipboardItem::new_image(&gpui::Image::from_bytes(format, bytes)));
        true
    }

    /// Image items from Markdown name a path (`![caption](path)`): store
    /// those files (paths relative to `base`, the Markdown file's folder) and
    /// refer to them by name. One that can't be read stays as its text.
    pub fn resolve_item_images(&mut self, items: &mut [flowie_core::Item], base: Option<&Path>) {
        for it in items.iter_mut() {
            if it.kind == BlockKind::Image && it.image.is_empty() {
                it.kind = BlockKind::Bullet;
            } else if it.kind == BlockKind::Image && !self.has_image(&it.image) {
                let stored = base.and_then(|b| {
                    let path = b.join(it.image.trim_start_matches("./"));
                    let bytes = std::fs::read(&path).ok()?;
                    self.store_image(&bytes).ok()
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
            self.resolve_item_images(&mut it.children, base);
        }
    }
}

fn image_slot_for(
    tree: &flowie_core::Tree,
    editing: Option<NodeId>,
    last_selected: Option<NodeId>,
    zoom: NodeId,
) -> (NodeId, usize, Option<NodeId>) {
    if let Some(id) = editing {
        let n = tree.node(id);
        if n.kind != BlockKind::Image && n.mirror == ROOT {
            return (tree.parent(id), tree.index_in_parent(id), Some(id));
        }
        return (tree.parent(id), tree.index_in_parent(id) + 1, None);
    }
    if let Some(last) = last_selected {
        return (tree.parent(last), tree.index_in_parent(last) + 1, None);
    }
    (zoom, tree.children(zoom).len(), None)
}

fn insert_image_nodes(
    tree: &mut flowie_core::Tree,
    parent: NodeId,
    mut index: usize,
    mut reuse: Option<NodeId>,
    names: impl IntoIterator<Item = String>,
) -> Vec<NodeId> {
    let mut made = Vec::new();
    for name in names {
        let id = match reuse.take() {
            Some(id) => {
                index += 1;
                id
            }
            None => {
                let id = tree.create_at(parent, index, "");
                index += 1;
                id
            }
        };
        let mut node = tree.node(id).clone();
        node.kind = BlockKind::Image;
        node.image = name;
        tree.put(node);
        made.push(id);
    }
    made
}

/// Standard base64 (with or without padding and line breaks), for agents
/// sending image data.
#[cfg_attr(target_family = "wasm", allow(dead_code))]
pub fn decode_base64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b'\n' | b'\r' | b' ' => continue,
            _ => return None,
        };
        acc = acc << 6 | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_decodes() {
        assert_eq!(decode_base64("aGVsbG8="), Some(b"hello".to_vec()));
        assert_eq!(decode_base64("aGVs\nbG8"), Some(b"hello".to_vec()));
        assert_eq!(decode_base64("a*b"), None);
    }

    #[test]
    fn image_boxes_fit_the_column() {
        let info = |w, h, mime: &str| BlobInfo { name: String::new(), mime: mime.into(), width: w, height: h, size: 0 };
        assert_eq!(Outline::image_box(Some(&info(400, 200, "image/png"))), (200., 100.));
        assert_eq!(Outline::image_box(Some(&info(4000, 1000, "image/png"))), (560., 140.));
        assert_eq!(Outline::image_box(Some(&info(1000, 4000, "image/png"))), (90., 360.));
        assert_eq!(Outline::image_box(Some(&info(200, 100, "image/svg+xml"))), (200., 100.));
        assert_eq!(Outline::image_box(Some(&info(1120, 560, "image/svg+xml"))), (560., 280.));
        assert!(is_image_path(Path::new("a/B.JPG")) && is_image_path(Path::new("a.svg")) && !is_image_path(Path::new("a.txt")));
    }

    #[test]
    fn inserting_image_in_text_converts_bullet_and_keeps_text_as_caption() {
        let mut tree = flowie_core::Tree::new();
        let text_row = tree.create_at(ROOT, 0, "architecture diagram");
        tree.set_kind(text_row, BlockKind::H2);
        let child = tree.create_at(text_row, 0, "sub-bullet");
        let after = tree.create_at(ROOT, 1, "following");

        // Editing a non-empty bullet reuses it and keeps its text and children.
        let (parent, index, reuse) = image_slot_for(&tree, Some(text_row), None, ROOT);
        assert_eq!((parent, index, reuse), (ROOT, 0, Some(text_row)));
        let img_a = "a".repeat(64) + ".svg";
        let img_b = "b".repeat(64) + ".png";
        let made = insert_image_nodes(&mut tree, parent, index, reuse, [img_a.clone(), img_b.clone()]);
        assert_eq!(made.len(), 2);
        assert_eq!(made[0], text_row);
        assert_eq!(tree.node(text_row).kind, BlockKind::Image);
        assert_eq!(tree.node(text_row).image, img_a);
        assert_eq!(tree.node(text_row).text, "architecture diagram");
        assert_eq!(tree.children(text_row), &[child]);
        // Any additional images inserted in the same batch go right after the converted node.
        assert_eq!(tree.children(ROOT), &[text_row, made[1], after]);

        // Editing an existing image bullet inserts the new image after it instead of overwriting it.
        let (parent, index, reuse) = image_slot_for(&tree, Some(text_row), None, ROOT);
        assert_eq!((parent, index, reuse), (ROOT, 1, None));
    }
}
