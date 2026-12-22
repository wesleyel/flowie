//! Rune stores virtual keys of up to 22 bytes inline. Encode the entire
//! UUID as unpadded URL-safe base64. The document, mounted tree item,
//! editor, drag payload and saved scroll anchor retain the canonical ID.
use crate::State;
use flowie_core::NodeId;

pub(super) struct VirtualKey([u8; 22]);

impl VirtualKey {
    pub(super) fn new(id: NodeId) -> Self {
        const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
        let mut bytes = [0; 22];
        // The final two bits occupy the high bits of the last digit.
        bytes[21] = DIGITS[((id.0 & 3) << 4) as usize];
        let mut rest = id.0 >> 2;
        for digit in bytes[..21].iter_mut().rev() {
            *digit = DIGITS[(rest & 63) as usize];
            rest >>= 6;
        }
        Self(bytes)
    }

    pub(super) fn as_str(&self) -> &str {
        std::str::from_utf8(&self.0).expect("base64 is ASCII")
    }
}

impl State {
    /// Translate only at Rune's scrolling boundary. The destination may be
    /// off screen, so the virtualizer must resolve it before it can mount.
    pub(crate) fn row_key(&self, id: &str) -> String {
        if self.virtualized() {
            self.pin_row(id);
            id.parse().map_or_else(|_| id.to_owned(), |node| VirtualKey::new(node).as_str().to_owned())
        } else {
            format!("item-{id}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::outline::tests::{fixture, frame, rect};
    use std::collections::HashSet;

    #[test]
    fn virtual_keys_include_all_uuid_bits_and_fit_inline() {
        let sample = NodeId(0x0001_0203_0405_0607_0809_0a0b_0c0d_0e0f);
        assert_eq!(VirtualKey::new(sample).as_str(), "AAECAwQFBgcICQoLDA0ODw");
        assert_eq!(VirtualKey::new(NodeId(u128::MAX)).as_str(), "_____________________w");
        let mut keys = HashSet::new();
        for value in std::iter::once(0).chain((0..128).map(|i| 1u128 << i)) {
            let key = VirtualKey::new(NodeId(value));
            assert_eq!(key.as_str().len(), 22);
            assert!(keys.insert(key.as_str().to_owned()));
        }
    }

    #[test]
    fn offscreen_jump_keeps_the_mounted_row_and_editor_addressable_by_id() {
        let s = fixture(&"- row\n".repeat(170));
        let target = s.rows[127].id.clone();
        let key = s.row_key(&target);
        let mut rt = crate::tests::window(s, (960., 620.));
        assert!(rt.find(&target).is_none());
        rt.update(|s, tx| s.focus(&target, false, None, tx));
        for _ in 0..4 {
            frame(&mut rt);
        }
        assert_eq!(rect(&rt, &key), rect(&rt, &target));
        assert!(rt.find(&crate::edit::field(&target, false)).is_some());
        assert_eq!(rt.state.editing.as_ref(), Some(&target));
    }
}
