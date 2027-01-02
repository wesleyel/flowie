# mathglyph

Vector KaTeX-compatible LaTeX math layout and optional native GPUI rendering, built on [RaTeX](https://crates.io/crates/ratex-layout) and embedded KaTeX fonts.

> **Note:** Extracted from [Flowie](https://github.com/wesleyel/flowie). `mathglyph` is an unofficial community crate, not affiliated with the KaTeX, RaTeX, or Zed / GPUI teams.

## Highlights

- **Pure vector & GPU glyph-atlas rendering** — zero intermediate raster bitmaps and no WebView. Standard KaTeX glyphs render through GPUI's native glyph atlas, rules draw as quads, and radicals/delimiters draw as vector paths.
- **Headless by default (`default = []`)** — works on native, `wasm32-unknown-unknown`, and mobile FFI targets with zero GPU or windowing dependencies. Exposes cached `MathLayout` display lists, embedded KaTeX TTF bytes, and `ttf-parser` glyph outlines.
- **Optional GPUI renderer (`features = ["gpui"]`)** — targets `gpui = "0.3.0"` and provides `load_fonts`, `math(...)` (`MathElement`), and low-level `paint(...)`.
- **Automatic outline fallback for `'m'`-less math fonts** — GPUI's text system skips fonts without an `'m'` glyph (such as `KaTeX_AMS` and `KaTeX_Size1`–`KaTeX_Size4`); `mathglyph` automatically extracts and caches their vector contours via `ttf-parser` so blackboard bold (`\mathbb{R}`), large operators, and stretchy delimiters render reliably.
- **Bounded two-generation & live-editing caching** — committed formula layouts and glyph outlines use a two-generation cache without full-wipe eviction cliffs, while `layout_tolerant` renders incomplete live-typing LaTeX prefixes through RaTeX's single-pass `throwOnError: false` parser mode, with colored error fragments, byte-spanned `RepairDiagnostic` codes (`E-REC-01`..`E-REC-12`), and an isolated ring cache.

## Installation

Headless layout and glyph-outline extraction only:

```toml
[dependencies]
mathglyph = "0.1"
```

With native GPUI rendering (`gpui = "0.3.0"`):

```toml
[dependencies]
mathglyph = { version = "0.1", features = ["gpui"] }
```

## Usage

### Headless layout & outlines

```rust
use mathglyph::{katex_glyph_outline, layout, DisplayItem};

let laid = layout(r"\int_0^\infty e^{-x^2}\,dx = \frac{\sqrt{\pi}}{2}", true)?;
println!("size = {}x{} em (baseline at {} em)", laid.width, laid.total_height(), laid.height);

for item in laid.items() {
    if let DisplayItem::GlyphPath { font, char_code, .. } = item {
        let _outline = katex_glyph_outline(font, *char_code);
    }
}
# Ok::<(), String>(())
```

### GPUI rendering (`features = ["gpui"]`)

Call `mathglyph::load_fonts(cx)` once at startup, then mount formulas with `mathglyph::math` or draw pre-laid formulas with `mathglyph::paint`:

```rust
use gpui::{div, prelude::*, px, App, Context, Window};
use mathglyph::{load_fonts, math};

struct FormulaView;

impl Render for FormulaView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(math(r"e^{i\pi} + 1 = 0", false).font_size(px(18.)))
            .child(math(r"\sum_{n=1}^{\infty}\frac{1}{n^2} = \frac{\pi^2}{6}", true).font_size(px(22.)))
    }
}

fn init(cx: &App) {
    load_fonts(cx);
}
```

Run the interactive example:

```bash
cargo run -p mathglyph --features gpui --example math_demo
```

## License

Dual-licensed under either of:

- MIT license ([LICENSE-MIT](LICENSE-MIT))
- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))

at your option.


## Experimental STIX Two Math font choice

The optional `experimental-stix` feature embeds the unmodified OFL-licensed
STIX Two Math 2.13 b171 OTF. The ordinary `layout`, `layout_tolerant`, and
`math` paths continue to use KaTeX. `layout_stix` and
`layout_stix_tolerant` use the existing RaTeX AST but a bounded experimental
OpenType MATH layout backend; callers can inspect the explicit whole-formula
fallback reason. Unsupported or malformed formulas are not silently mixed
with KaTeX geometry. The opt-in Flowie preference remains separate from
notebook data; Classic is the default for existing installations.

Use `layout_with_font(source, display, MathFontChoice::Stix)` or
`layout_tolerant_with_font(source, display, error_color, choice)` and inspect
`layout.font_choice()` for the resolved face. For native GPUI, call
`math(source, display).font_choice(choice)` or pass the same pre-laid scene
used for measurement. The requested choice belongs in host layout caches;
a fallback scene still has Classic geometry.

See [STIX-PROTOTYPE.md](STIX-PROTOTYPE.md) for the scope, font provenance,
reproducible native GPUI example, real headless vector proof, tests and known
limitations. This is not a production replacement.


### Windows local Cambria Math

The same optional backend can use an actual compatible Cambria Math
installed in native Windows. No Microsoft font is bundled.
MathFontChoice::CambriaMath is a stable preference ID but available()
is only true after the Windows DirectWrite local-face and render-capability
probe. Use layout_with_font to honor the choice; unsupported or unavailable
faces fall back completely to Classic. Other platforms never load that
face. The app keeps local font data process-local and does not serialize/
embed it in notebooks, sharing, exports or FFI. See the Windows-local
section of [STIX-PROTOTYPE.md](STIX-PROTOTYPE.md).
