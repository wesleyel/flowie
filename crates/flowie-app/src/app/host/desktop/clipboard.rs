use flowie_core::Item;
use gpui::{ClipboardItem, Context};

use crate::outline::Outline;

pub fn read(
    outline: &mut Outline,
    cx: &mut Context<Outline>,
    on_read: impl FnOnce(Option<ClipboardItem>, &mut Outline, &mut Context<Outline>) + 'static,
) {
    let item = cx.read_from_clipboard();
    on_read(item, outline, cx);
}

pub fn remember_copied_items(_text: String, _items: Vec<Item>) {}

pub fn cached_copied_items(_text: &str) -> Option<Vec<Item>> {
    None
}
