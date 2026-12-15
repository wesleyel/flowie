//! Image bullets inside `NodePage`: paste/drop/pick insertion, copy, and row thumbnail rendering.

use std::path::{Path, PathBuf};

use flowie_core::images::{self, BlobInfo};
use flowie_core::{BlockKind, Caret, Item, NodeId, Tree, ROOT};
use gpui::{prelude::*, AnyElement, App, Context, ImageSource, MouseButton, Window};

use crate::page::PageEvent;
use flowie_ui::i18n::t;
use flowie_ui::image::{fit_image_frame, image_frame, is_image_path};
use flowie_ui::platform::{self, OpenSpec, PickedFile};
use flowie_ui::ui::theme::{ActiveTheme, ContentMetrics};

use super::{BlockSel, Edit, NodePage, Target};

pub struct PreviewTargetNode(pub Option<NodeId>);

impl gpui::Global for PreviewTargetNode {}

#[derive(PartialEq)]
struct ImagePickTarget {
    tree_id: u64,
    zoom: NodeId,
    zoom_source: NodeId,
    edit: Option<Target>,
    block: Option<BlockSel>,
    anchor_source: Option<NodeId>,
    source: NodeId,
    parent_source: NodeId,
    slot: (NodeId, usize, Option<NodeId>),
}

// Replace only the two I/O boundaries. Even a ready picker result resumes
// through the same asynchronous page callback as a browser file choice.
#[cfg(test)]
pub(super) struct MemoryImages;

#[cfg(test)]
impl gpui::Global for MemoryImages {}

pub(super) fn pick_image_files(multiple: bool, cx: &mut App) -> gpui::Task<Result<Option<Vec<PickedFile>>, platform::PlatformError>> {
    #[cfg(test)]
    if cx.try_global::<MemoryImages>().is_some() {
        let mut files = MemoryImages::files();
        if !multiple {
            files.truncate(1);
        }
        return gpui::Task::ready(Ok(Some(files)));
    }
    platform::host(cx).pick_files(
        OpenSpec {
            accept: "image/png,image/jpeg,image/gif,image/webp,image/svg+xml,.png,.jpg,.jpeg,.gif,.webp,.svg",
            prompt: t!("image.prompt"),
            multiple,
        },
        cx,
    )
}

pub(super) fn image_dimensions(info: Option<&BlobInfo>) -> Option<(u32, u32)> {
    info.map(|b| (b.width, b.height))
}

/// Choose the `(parent, index, optional_reuse_node)` slot for inserting new
/// image bullets in `tree` given the current editing bullet, block selection,
/// and zoomed root.
pub fn image_slot_for(
    tree: &Tree,
    editing: Option<NodeId>,
    last_selected: Option<NodeId>,
    zoom: NodeId,
) -> (NodeId, usize, Option<NodeId>) {
    if let Some(id) = editing {
        let n = tree.node(id);
        if n.text.is_empty() && n.kind != BlockKind::Image && n.mirror == ROOT {
            return (tree.parent(id), tree.index_in_parent(id), Some(id));
        }
        return (tree.parent(id), tree.index_in_parent(id) + 1, None);
    }
    if let Some(last) = last_selected {
        return (tree.parent(last), tree.index_in_parent(last) + 1, None);
    }
    (zoom, tree.children(zoom).len(), None)
}

/// Insert one image bullet per stored blob name at `(parent, index)`, reusing
/// `reuse` (when present) for the first image instead of creating a new node.
pub fn insert_image_nodes(
    tree: &mut Tree,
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

impl NodePage {
    pub(super) fn scaled_image_frame(info: Option<&BlobInfo>, col_w: f32, depth: u16, content: &ContentMetrics) -> (f32, f32) {
        let avail_w = (col_w > 0.).then(|| super::heights::row_text_width(col_w, depth, BlockKind::Image, content));
        fit_image_frame(image_dimensions(info), avail_w)
    }
    fn image_slot(&self, cx: &App) -> (NodeId, usize, Option<NodeId>) {
        let editing = self.editing_node().filter(|id| *id != self.model.zoom && !id.is_virtual());
        let last_selected = self.last_block_id();
        let s = self.session.read(cx);
        image_slot_for(&s.ws.tree, editing, last_selected, self.model.zoom)
    }

    pub(super) fn store_bullet_image(&self, bytes: &[u8], cx: &mut App) -> Result<String, String> {
        #[cfg(test)]
        if cx.try_global::<MemoryImages>().is_some() {
            let info = images::info(bytes).unwrap();
            let name = info.name.clone();
            self.session.update(cx, |s, _| s.ws.record_blob(info));
            return Ok(name);
        }
        self.session.update(cx, |s, _| s.store_image_bytes(bytes))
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
            match self.store_bullet_image(&bytes, cx) {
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

    pub(super) fn picker_row_source(&self, id: NodeId, tree: &Tree) -> Option<NodeId> {
        if !tree.contains(id) {
            return None;
        }
        if id.is_virtual() && id != self.model.zoom {
            // Virtual IDs stay resolvable after their mirror disappears. Also
            // check the projected path if the page has not refreshed yet.
            let ix = self.model.row_index(id)?;
            let mut depth = self.model.rows[ix].depth;
            let mut rows = self.model.rows[..ix].iter().rev();
            let mut child = id;
            while child.is_virtual() && child != self.model.zoom {
                let parent = if depth == 0 {
                    self.model.zoom
                } else {
                    depth -= 1;
                    rows.find(|r| r.depth == depth)?.id
                };
                if !tree.contains(parent) || tree.parent(child) != tree.source(parent) {
                    return None;
                }
                child = parent;
            }
        }
        Some(tree.source(id))
    }

    // The picker can take focus. Compare the row and its actual insertion
    // position instead, including the empty bullet that would be reused.
    fn image_pick_target(&self, requested: Option<(NodeId, usize)>, cx: &App) -> Option<ImagePickTarget> {
        let tree = &self.session.read(cx).ws.tree;
        let zoom = self.model.zoom;
        let edit = self.edit_target();
        let block = self.model.block;
        if self.reading_mode || self.is_composing() || !tree.contains(zoom) {
            return None;
        }
        let row = edit.map(Target::node).or_else(|| block.map(|b| b.head)).unwrap_or(zoom);
        let source = self.picker_row_source(row, tree)?;
        // A backward block selection inserts after its anchor, not its head.
        let anchor_source = match block {
            Some(b) if b.anchor != row => Some(self.picker_row_source(b.anchor, tree)?),
            Some(_) => Some(source),
            None => None,
        };
        let slot = match requested {
            Some((parent, index)) => (parent, index, None),
            None => self.image_slot(cx),
        };
        let parent_source = tree.get(tree.source(slot.0))?.id;
        let zoom_source = tree.source(zoom);
        let tree_id = tree.instance_id();
        Some(ImagePickTarget { tree_id, zoom, zoom_source, edit, block, anchor_source, source, parent_source, slot })
    }

    pub fn pick_and_insert_images(&mut self, slot: Option<(NodeId, usize)>, cx: &mut Context<Self>) {
        let Some(origin) = self.image_pick_target(slot, cx) else { return };
        let task = pick_image_files(true, cx);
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
                    // Reject a stale result before reading paths or storing any image.
                    if this.image_pick_target(slot, cx).as_ref() != Some(&origin) {
                        return;
                    }
                    let (parent, index, reuse) = origin.slot;
                    let slot = reuse.is_none().then_some((parent, index));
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
        Some(
            image_frame(("image", id.as_usize()), path, (w, h), t!("image.missing"), &theme)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::AppConfig;
    use crate::services::config_store::ConfigStore;
    use crate::services::session::DocumentSession;
    use flowie_doc::Workspace;
    use gpui::TestAppContext;

    impl MemoryImages {
        pub(super) fn files() -> Vec<PickedFile> {
            ["<svg/>", "<svg width='2' height='3'/>"]
                .into_iter()
                .enumerate()
                .map(|(i, svg)| PickedFile::Bytes { name: format!("{i}.svg"), bytes: svg.as_bytes().to_vec() })
                .collect()
        }
    }

    #[gpui::test]
    fn image_picker_keeps_the_original_slot_or_skips_storage(cx: &mut TestAppContext) {
        use flowie_core::tree::Remote;

        cx.update(|cx| cx.set_global(MemoryImages));
        let mut misdirected = Vec::new();
        for action in ["switch", "note", "blocks", "mirror", "backward", "typed", "prepend", "workspace", "normal"] {
            let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
            let (a, b, row) = session.update(cx, |s, cx| {
                let mirrored = matches!(action, "mirror" | "backward");
                let text = if matches!(action, "switch" | "typed" | "normal") { "" } else { "A" };
                let a = s.ws.tree.create_at(ROOT, 0, text);
                let b = s.ws.tree.create_at(ROOT, 1, if mirrored { text } else { "" });
                let row = if mirrored { s.ws.tree.create_mirror(a, ROOT, 2).unwrap() } else { a };
                s.commit_structure(None, None, None, false, false, cx);
                (a, b, row)
            });
            let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
            let page = cx.new(|cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
            page.update(cx, |p, cx| {
                if action == "backward" {
                    p.set_block_only(Some(BlockSel { anchor: row, head: a }), cx);
                    assert_eq!(p.block_ids().last(), Some(&row));
                } else if action == "blocks" {
                    p.set_block_only(Some(BlockSel { anchor: a, head: b }), cx);
                } else {
                    p.set_edit_only(Some(Edit::new(Target::Text(row), 0)), cx);
                }
                p.pick_and_insert_images(None, cx);
                match action {
                    "switch" => p.set_edit_only(Some(Edit::new(Target::Text(b), 0)), cx),
                    "note" => p.set_edit_only(Some(Edit::new(Target::Note(a), 0)), cx),
                    "blocks" => p.set_block_only(Some(BlockSel { anchor: b, head: b }), cx),
                    "typed" => p.replace_edit_text(0..0, "先写", false, cx),
                    "mirror" | "backward" => session.update(cx, |s, _| {
                        let mut changed = s.ws.tree.node(row).clone();
                        changed.mirror = b;
                        s.ws.tree.apply_remote([Remote::Put(changed)]);
                    }),
                    "prepend" => session.update(cx, |s, _| {
                        s.ws.tree.create_at(ROOT, 0, "before A");
                    }),
                    "workspace" => session.update(cx, |s, _| {
                        let replacement = Tree::from_nodes(s.ws.tree.nodes().cloned());
                        assert_ne!(replacement.instance_id(), s.ws.tree.instance_id());
                        s.ws = Workspace::new(replacement);
                    }),
                    _ => session.update(cx, |s, _| {
                        let mut other = s.ws.tree.node(b).clone();
                        other.note = "别处备注".into();
                        s.ws.tree.apply_remote([Remote::Put(other)]);
                    }),
                }
            });
            cx.run_until_parked();
            session.read_with(cx, |s, _| {
                let tree = &s.ws.tree;
                if action == "typed" {
                    assert_eq!(tree.node(a).text, "先写");
                }
                let slots: Vec<_> = tree
                    .children(ROOT)
                    .iter()
                    .enumerate()
                    .filter_map(|(i, &id)| (tree.kind(id) == BlockKind::Image).then_some(i))
                    .collect();
                if action == "normal" {
                    assert_eq!(slots, [0, 1]);
                    assert_eq!(s.ws.blobs.len(), 2);
                    assert_eq!(tree.children(ROOT)[0], a);
                    assert_eq!(tree.children(ROOT)[2], b);
                } else if !slots.is_empty() || !s.ws.blobs.is_empty() {
                    misdirected.push((action, slots, tree.kind(a), tree.kind(b), s.ws.blobs.len()));
                }
            });
            if action == "normal" {
                session.update(cx, |s, cx| {
                    assert!(s.undo(cx).is_some());
                    assert_eq!(s.ws.tree.children(ROOT), &[a, b]);
                    assert_eq!(s.ws.tree.kind(a), BlockKind::Bullet);
                    assert!(s.ws.tree.node(a).image.is_empty());
                    assert_eq!(s.ws.tree.node(b).note, "别处备注");
                });
            }
        }
        assert!(misdirected.is_empty(), "{misdirected:?}");
    }

    #[gpui::test]
    fn image_picker_checks_the_selected_projection_before_refresh(cx: &mut TestAppContext) {
        use flowie_core::tree::virtual_id;

        cx.update(|cx| cx.set_global(MemoryImages));
        for keep in [true, false] {
            let mut tree = Tree::new();
            let folder = tree.create_at(ROOT, 0, "文件夹");
            let child = tree.create_at(folder, 0, "子项");
            let first = tree.create_mirror(folder, ROOT, 1).unwrap();
            let second = tree.create_mirror(folder, ROOT, 2).unwrap();
            let row = virtual_id(first, child);
            let session = cx.new(|_| DocumentSession::new(Workspace::new(tree), None, &[], None));
            let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
            let page = cx.new(|cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
            page.update(cx, |p, cx| {
                p.set_block_only(Some(BlockSel { anchor: row, head: row }), cx);
                assert_eq!(p.image_slot(cx), (folder, 1, None));
                p.pick_and_insert_images(None, cx);
                session.update(cx, |s, _| {
                    s.ws.tree.trash(if keep { second } else { first });
                    assert!(s.ws.tree.contains(row));
                });
                assert_eq!(p.image_slot(cx), (folder, 1, None));
            });
            cx.run_until_parked();
            session.read_with(cx, |s, _| {
                let count = if keep { 2 } else { 0 };
                assert_eq!(s.ws.blobs.len(), count);
                assert_eq!(s.ws.tree.children(folder).len(), 1 + count);
                assert_eq!(s.ws.tree.children(folder)[0], child);
            });
        }
    }

    #[gpui::test]
    fn image_picker_accepts_dialog_focus_and_inserts_after_the_edited_row(cx: &mut TestAppContext) {
        cx.update(|cx| cx.set_global(MemoryImages));
        let dialog = cx.update(|cx| cx.focus_handle());
        let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
        let row = session.update(cx, |s, cx| {
            let row = s.ws.tree.create_at(ROOT, 0, "原文");
            s.commit_structure(None, None, None, false, false, cx);
            row
        });
        let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
        let (page, cx) = cx.add_window_view(|_, cx| NodePage::new(session.clone(), config, ROOT, Default::default(), cx));
        page.update_in(cx, |p, window, cx| {
            p.start_edit(Target::Text(row), 0, window, cx);
            p.pick_and_insert_images(None, cx);
            window.focus(&dialog, cx);
            assert!(!p.focus.is_focused(window));
        });
        cx.run_until_parked();
        session.read_with(cx, |s, _| {
            let tree = &s.ws.tree;
            let &[original, first, second] = tree.children(ROOT) else { panic!("expected two images after the row") };
            assert_eq!(original, row);
            assert_eq!(tree.node(row).text, "原文");
            assert_eq!((tree.kind(first), tree.kind(second)), (BlockKind::Image, BlockKind::Image));
            assert_ne!(tree.node(first).image, tree.node(second).image);
        });
    }

    #[test]
    fn empty_non_mirror_bullet_becomes_the_image_next_bullet_stays_below() {
        let mut t = Tree::new();
        let blank = t.create_at(ROOT, 0, "");
        let filled = t.create_at(ROOT, 1, "note");
        let (p, ix, reuse) = image_slot_for(&t, Some(blank), None, ROOT);
        assert_eq!((p, ix, reuse), (ROOT, 0, Some(blank)));
        let added = insert_image_nodes(&mut t, p, ix, reuse, ["a.png".into(), "b.png".into()]);
        assert_eq!(added.len(), 2);
        assert_eq!(added[0], blank);
        assert_eq!(t.children(ROOT), &[blank, added[1], filled]);
        assert_eq!(t.node(blank).kind, BlockKind::Image);
        assert_eq!(t.node(blank).image, "a.png");

        // Adding onto an existing text bullet keeps its text and places images after it.
        let (p, ix, reuse) = image_slot_for(&t, Some(filled), None, ROOT);
        assert_eq!((p, ix, reuse), (ROOT, 3, None));
        let more = insert_image_nodes(&mut t, p, ix, reuse, ["c.png".into()]);
        assert_eq!(t.children(ROOT), &[blank, added[1], filled, more[0]]);
        assert_eq!(t.node(filled).text, "note");
    }

    #[test]
    fn mirror_image_selection_and_zoom_end_slots_never_overwrite_existing_nodes() {
        let mut t = Tree::new();
        let origin = t.create_at(ROOT, 0, "");
        let mirror = t.create_mirror(origin, ROOT, 1).expect("mirror created");
        let existing_img = t.create_at(ROOT, 2, "");
        let mut img_rec = t.node(existing_img).clone();
        img_rec.kind = BlockKind::Image;
        img_rec.image = "existing.png".into();
        t.put(img_rec);

        // Editing an empty mirror or an existing image inserts after it without reusing it.
        assert_eq!(image_slot_for(&t, Some(mirror), None, ROOT), (ROOT, 2, None));
        assert_eq!(image_slot_for(&t, Some(existing_img), None, ROOT), (ROOT, 3, None));

        // Block selection without inline edit inserts after the last selected node.
        assert_eq!(image_slot_for(&t, None, Some(origin), ROOT), (ROOT, 1, None));

        // With no edit or selection, images append to the zoomed root.
        assert_eq!(image_slot_for(&t, None, None, ROOT), (ROOT, 3, None));
    }
}
