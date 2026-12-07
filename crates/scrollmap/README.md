# scrollmap

Fenwick variable-height virtual list map and optional macOS-style overlay scrollbar for GPUI.

> **Note:** Extracted from [Flowie](https://github.com/wesleyel/flowie). Unofficial community crate; optional GPUI integration targets `gpui-pre = "0.3.14"`.

## Features

- **Zero-dependency core (`--no-default-features`, `wasm32`-ready)**:
  - `Fenwick`: `f64` Fenwick tree (binary indexed tree) for `O(log n)` prefix sums, point height updates, and pixel-offset binary search without `f32` precision loss on tall documents.
  - `HeightMap` & `ScrollTarget`: virtual-list height map with **drag-freeze anti-jitter** (`freeze(true)` buffers background height updates and flushes them on release), sub-half-pixel drift suppression, and range `splice` that keeps pending measurements attached to their original items.
  - `wrap_lines`: word- and CJK-aware line-wrap counter for fast row-height prediction.
  - `ScrollModel`: framework-agnostic trait with optional `(scroll_epoch, reset_epoch)` activity tracking so background height refinement does not wake or jitter a lingering scrollbar.
- **Optional GPUI overlay scrollbar (`features = ["gpui"]`)**:
  - `scrollmap::gpui::scrollbar` and `scrollmap::gpui::ScrollArea`: macOS-style overlay scrollbar that appears on scroll or hover, widens under the pointer, supports thumb dragging and track-click jumping, and fades out after lingering.
  - `scrollmap::gpui::ScrollbarStyle`: light/dark presets (`ScrollbarStyle::light()`, `ScrollbarStyle::dark()`, `ScrollbarStyle::for_dark(...)`), custom foreground color, and optional `on_animate` frame probe hook.
  - `scrollmap::gpui::{list_scroll_px, list_max_scroll, scroll_list_to, scroll_list_by}`: `ListState` ↔ `HeightMap` helpers with end-sentinel handling.

## Usage

Core height map (zero dependencies):

```toml
[dependencies]
scrollmap = "0.1"
```

```rust
use scrollmap::{HeightMap, ScrollTarget};

let mut map = HeightMap::default();
map.reset(vec![40.0, 60.0, 100.0]);
assert_eq!(map.max_scroll(80.0), 120.0);
assert_eq!(map.scroll_target(80.0, 55.0), ScrollTarget::At { item_ix: 1, into: 15.0 });

// Freeze during a scrollbar drag so background measurements do not jitter the thumb.
map.freeze(true);
map.set(1, 90.0);
assert_eq!(map.sums.total(), 200.0);
map.freeze(false);
assert_eq!(map.sums.total(), 230.0);
```

With GPUI overlay scrollbar support:

```toml
[dependencies]
scrollmap = { version = "0.1", features = ["gpui"] }
```

```rust,ignore
use scrollmap::gpui::{ScrollArea, ScrollbarStyle};

ScrollArea::new("my-list-bar", &scroll_handle, content, ScrollbarStyle::for_dark(is_dark))
```

## License

Dual-licensed under [MIT](LICENSE-MIT) or [Apache-2.0](LICENSE-APACHE), at your option.
