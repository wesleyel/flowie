//! Image utilities: extension detection, tree slot placement helper, and base64 decoding.

use std::path::Path;

use flowie_core::{BlockKind, NodeId, ROOT};

/// Widest and tallest an image shows in a row, in points.
const MAX_W: f32 = 560.;
const MAX_H: f32 = 360.;

/// Files whose extension says image.
pub fn is_image_path(p: &Path) -> bool {
    p.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| ["png", "jpg", "jpeg", "gif", "webp", "svg"].contains(&e.to_ascii_lowercase().as_str()))
}

pub(crate) fn image_box(info: Option<&flowie_core::images::BlobInfo>) -> (f32, f32) {
    let Some(info) = info.filter(|b| b.width > 0 && b.height > 0) else {
        return (240., 160.);
    };
    let (w, h) = (info.width as f32, info.height as f32);
    let scale = (MAX_W / w).min(MAX_H / h).min(1.);
    ((w * scale).round().max(1.), (h * scale).round().max(1.))
}

pub(crate) fn image_slot_for(
    tree: &flowie_core::Tree,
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

pub(crate) fn insert_image_nodes(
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
            b'+' => 62,
            b'/' => 63,
            b'=' | b'\n' | b'\r' | b' ' | b'\t' => continue,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((acc >> bits) & 0xff) as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flowie_core::{BlockKind, Tree, ROOT};

    #[test]
    fn base64_decodes_with_whitespace_and_missing_padding() {
        assert_eq!(decode_base64("SGVsbG8=").as_deref(), Some(b"Hello".as_slice()));
        assert_eq!(decode_base64("SGVs bG8\n").as_deref(), Some(b"Hello".as_slice()));
        assert_eq!(decode_base64("not base64!"), None);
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
}
