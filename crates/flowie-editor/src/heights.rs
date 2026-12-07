//! Row-height bookkeeping for the virtualized outline list: re-exports [`Fenwick`], [`HeightMap`],
//! [`ScrollTarget`], and [`wrap_lines`] from [`scrollmap`], and defines Flowie's [`RowKey`] cache
//! key. Pure numbers, no UI types, so the arithmetic is tested without GPUI.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use flowie_core::BlockKind;
pub use scrollmap::{wrap_lines, Fenwick, HeightMap, ScrollTarget};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RowKey {
    content: u64,
    image_box: Option<(u32, u32)>,
    kind: BlockKind,
    pub depth: u16,
    column: u32,
    extra: u64,
}

impl RowKey {
    pub fn new(text: &str, note: &str, image: &str, image_box: Option<(f32, f32)>, kind: BlockKind, depth: u16, column: f32) -> Self {
        let mut h = DefaultHasher::new();
        text.hash(&mut h);
        note.hash(&mut h);
        image.hash(&mut h);
        Self {
            content: h.finish(),
            image_box: image_box.map(|(w, h)| (w.to_bits(), h.to_bits())),
            kind,
            depth,
            column: column.to_bits(),
            extra: 0,
        }
    }

    pub fn with_extra(mut self, extra: u64) -> Self {
        self.extra = extra;
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_key_invalidates_on_same_length_text_newline_note_and_image_changes() {
        let base = RowKey::new("iiii", "aaaa", "", None, BlockKind::Bullet, 0, 600.);
        assert_eq!(base, RowKey::new("iiii", "aaaa", "", None, BlockKind::Bullet, 0, 600.));
        assert_ne!(base, RowKey::new("mmmm", "aaaa", "", None, BlockKind::Bullet, 0, 600.));
        let one_line = RowKey::new("ab cd", "", "", None, BlockKind::Bullet, 0, 600.);
        assert_ne!(one_line, RowKey::new("ab\ncd", "", "", None, BlockKind::Bullet, 0, 600.));
        assert_ne!(base, RowKey::new("iiii", "a\nbb", "", None, BlockKind::Bullet, 0, 600.));
        let with_img = RowKey::new("iiii", "aaaa", "img1", Some((560., 216.)), BlockKind::Image, 0, 600.);
        let loaded_img = RowKey::new("iiii", "aaaa", "img1", Some((200., 100.)), BlockKind::Image, 0, 600.);
        let swapped_img = RowKey::new("iiii", "aaaa", "img2", Some((200., 100.)), BlockKind::Image, 0, 600.);
        assert_ne!(with_img, loaded_img);
        assert_ne!(loaded_img, swapped_img);
        assert_ne!(base, RowKey::new("iiii", "aaaa", "", None, BlockKind::Code, 0, 600.));
        assert_ne!(base, RowKey::new("iiii", "aaaa", "", None, BlockKind::Bullet, 1, 600.));
        assert_ne!(base, RowKey::new("iiii", "aaaa", "", None, BlockKind::Bullet, 0, 640.));
        assert_ne!(base, base.with_extra(42));
    }
}
