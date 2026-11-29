use std::cell::RefCell;

use flowie_core::Item;
use gpui::{ClipboardItem, Context};

use crate::outline::Outline;

thread_local! {
    static COPIED_ITEMS: RefCell<Option<(String, Vec<Item>)>> = const { RefCell::new(None) };
}

pub fn read(
    _outline: &mut Outline,
    cx: &mut Context<Outline>,
    on_read: impl FnOnce(Option<ClipboardItem>, &mut Outline, &mut Context<Outline>) + 'static,
) {
    let task = cx.read_from_clipboard_async();
    cx.spawn(async move |this, cx| {
        if let Ok(item) = task.await {
            let _ = this.update(cx, |this, cx| on_read(item, this, cx));
        }
    })
    .detach();
}

pub fn remember_copied_items(text: String, items: Vec<Item>) {
    COPIED_ITEMS.with(|cell| {
        *cell.borrow_mut() = Some((text, items));
    });
}

pub fn cached_copied_items(text: &str) -> Option<Vec<Item>> {
    COPIED_ITEMS.with(|cell| cell.borrow().as_ref().filter(|(saved, _)| saved == text).map(|(_, items)| items.clone()))
}
