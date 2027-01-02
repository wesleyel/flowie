use std::sync::{Arc, Mutex, OnceLock, Weak};

use gpui::{
    point, px, App, Bounds, FontStyle, FontWeight, GlyphId, Hsla, PathBuilder, Pixels, Point, SharedString, TextRun, TextSystem, Window,
};

use crate::{
    font_bytes, katex_glyph_outline, katex_has_m_glyph, lock_unpoisoned, rule_raster_span, Color, DisplayItem, GlyphKey, GlyphLookup,
    MathLayout, PathCommand, TwoGenCache, FONT_FILES,
};

/// Register the embedded KaTeX fonts with GPUI. Call once at startup.
///
/// Requires the `gpui` feature.
pub fn load_fonts(cx: &App) {
    let fonts = FONT_FILES
        .iter()
        .filter_map(|name| font_bytes(name).map(|bytes| crate::face_style::with_style_flags(name, bytes)))
        .collect::<Vec<_>>();
    if let Err(err) = cx.text_system().add_fonts(fonts) {
        eprintln!("mathglyph: failed to load KaTeX fonts: {err}");
    }
}

fn font_for(name: &str) -> gpui::Font {
    let (family, style) = name.split_once('-').unwrap_or((name, "Regular"));
    let mut font = match family {
        // Delegate to GPUI's default system UI font so platform glyph fallback handles CJK/emoji on macOS, Windows, and Linux.
        "CJK" | "Emoji" => gpui::Font::default(),
        _ => gpui::font(SharedString::from(format!("KaTeX_{family}"))),
    };
    if style.contains("Bold") {
        font.weight = FontWeight::BOLD;
    }
    if style.contains("Italic") {
        font.style = FontStyle::Italic;
    }
    font
}

#[derive(Clone)]
enum GlyphSource {
    /// Rasterized by the platform text system through GPUI's glyph atlas (crisp, hinted).
    Atlas(gpui::FontId, GlyphId),
    /// Vector outline in em units (y down, origin on the baseline). Used for KaTeX faces
    /// GPUI refuses to load (it skips fonts without an `m` glyph: AMS, Size1–4, …).
    Outline(Arc<Vec<PathCommand>>),
}

type Glyphs = TwoGenCache<GlyphKey, Option<GlyphSource>>;

/// Resolved glyphs of one text system: a `FontId` is an index into the fonts that system has
/// loaded, so it means nothing (or another font) to the next app in the same process.
#[derive(Default)]
struct GlyphCache {
    owner: Weak<TextSystem>,
    glyphs: Glyphs,
}

impl GlyphCache {
    /// The glyphs resolved with `text_system`, starting over when another one filled the cache.
    fn of(&mut self, text_system: &Arc<TextSystem>) -> &mut Glyphs {
        // The `Weak` keeps the allocation, so a new text system can't reuse its address.
        if self.owner.as_ptr() != Arc::as_ptr(text_system) {
            *self = Self { owner: Arc::downgrade(text_system), glyphs: Glyphs::default() };
        }
        &mut self.glyphs
    }
}

fn glyph_cache() -> &'static Mutex<GlyphCache> {
    static CACHE: OnceLock<Mutex<GlyphCache>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

fn resolve_glyph(font: &str, char_code: u32, window: &Window) -> Option<GlyphSource> {
    let lookup = (font, char_code);
    let text_system: &Arc<TextSystem> = window.text_system();
    if let Some(hit) = lock_unpoisoned(glyph_cache()).of(text_system).get_cloned(&lookup as &dyn GlyphLookup) {
        return hit;
    }
    #[cfg(feature = "experimental-stix")]
    if font == crate::STIX_GLYPH_FACE {
        // A STIX display item addresses a concrete OpenType GID, not a Unicode
        // scalar. Use the same cached vector outlines as the headless / UIKit scene.
        // This also covers the unencoded MATH variants and assembly parts.
        let resolved = crate::glyph_outline(font, char_code).map(GlyphSource::Outline);
        lock_unpoisoned(glyph_cache()).of(text_system).insert(GlyphKey { font: font.into(), char_code }, resolved.clone());
        return resolved;
    }
    // GPUI asserts on control characters (newlines in a recovered multi-line fragment, `\char10`), so
    // they have no glyph.
    let ch = char::from_u32(char_code).filter(|c| !c.is_control());
    let resolved = ch.and_then(|ch| {
        if font_bytes(&format!("KaTeX_{font}.ttf")).is_some() && !katex_has_m_glyph(font) {
            return katex_glyph_outline(font, char_code).map(GlyphSource::Outline);
        }
        let text: SharedString = ch.to_string().into();
        let run = TextRun {
            len: text.len(),
            font: font_for(font),
            color: gpui::black(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let line = window.text_system().shape_line(text, px(16.), &[run], None);
        let run = line.runs.first()?;
        let glyph = run.glyphs.first()?;
        Some(GlyphSource::Atlas(run.font_id, glyph.id))
    });
    let mut cache = lock_unpoisoned(glyph_cache());
    let cache = cache.of(text_system);
    if let Some(hit) = cache.get_cloned(&lookup as &dyn GlyphLookup) {
        return hit;
    }
    cache.insert(GlyphKey { font: font.into(), char_code }, resolved.clone());
    resolved
}

fn paint_commands(commands: &[PathCommand], fill: bool, map: impl Fn(f64, f64) -> Point<Pixels>, color: Hsla, window: &mut Window) {
    let mut builder = if fill { PathBuilder::fill() } else { PathBuilder::stroke(px(1.)) };
    for cmd in commands {
        match *cmd {
            PathCommand::MoveTo { x, y } => builder.move_to(map(x, y)),
            PathCommand::LineTo { x, y } => builder.line_to(map(x, y)),
            PathCommand::QuadTo { x1, y1, x, y } => builder.curve_to(map(x, y), map(x1, y1)),
            PathCommand::CubicTo { x1, y1, x2, y2, x, y } => builder.cubic_bezier_to(map(x, y), map(x1, y1), map(x2, y2)),
            PathCommand::Close => builder.close(),
        }
    }
    if let Ok(path) = builder.build() {
        window.paint_path(path, color);
    }
}

fn tint(c: &Color, fallback: Hsla) -> Hsla {
    if c.r == 0.0 && c.g == 0.0 && c.b == 0.0 {
        Hsla { a: fallback.a * c.a, ..fallback }
    } else {
        gpui::Rgba { r: c.r, g: c.g, b: c.b, a: c.a }.into()
    }
}

/// Paint `layout` with its top-left at `origin`, at `font_size` px per `em`.
///
/// Must be called during an element's paint phase. Requires the `gpui` feature.
pub fn paint(layout: &MathLayout, origin: Point<Pixels>, font_size: Pixels, color: Hsla, window: &mut Window) {
    let fs = f32::from(font_size);
    let at = |x: f64, y: f64| point(origin.x + px(x as f32 * fs), origin.y + px(y as f32 * fs));
    for item in layout.items() {
        match item {
            DisplayItem::GlyphPath { x, y, scale, font, char_code, color: c } => match resolve_glyph(font, *char_code, window) {
                Some(GlyphSource::Atlas(font_id, glyph_id)) => {
                    let _ = window.paint_glyph(at(*x, *y), font_id, glyph_id, px(fs * *scale as f32), tint(c, color));
                }
                Some(GlyphSource::Outline(cmds)) => {
                    let (gx, gy, k) = (*x, *y, *scale);
                    paint_commands(&cmds, true, |px_, py_| at(gx + px_ * k, gy + py_ * k), tint(c, color), window);
                }
                None => {}
            },
            DisplayItem::Line { x, y, width, thickness, color: c, .. } => {
                // Align thin rules before GPUI rounds the two quad edges independently.
                // This keeps a one-device-pixel bar from changing thickness or vanishing
                // at fractional scroll/zoom positions. Use the window's absolute origin.
                let center = at(*x, *y);
                if let Some(span) =
                    rule_raster_span(f64::from(center.y), f64::from(*thickness as f32 * fs), f64::from(window.scale_factor()))
                {
                    let top = point(center.x, px(span.top as f32));
                    window.paint_quad(gpui::fill(
                        Bounds::new(top, gpui::size(px(*width as f32 * fs), px(span.height as f32))),
                        tint(c, color),
                    ));
                }
            }
            DisplayItem::Rect { x, y, width, height, color: c } => {
                window.paint_quad(gpui::fill(
                    Bounds::new(at(*x, *y), gpui::size(px(*width as f32 * fs), px(*height as f32 * fs))),
                    tint(c, color),
                ));
            }
            DisplayItem::Path { x, y, commands, fill, color: c } => {
                paint_commands(commands, *fill, |px_, py_| at(x + px_, y + py_), tint(c, color), window);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glyphs_resolved_by_one_text_system_are_not_used_by_another() {
        let system = || Arc::new(TextSystem::new(Arc::new(gpui::NoopTextSystem::new())));
        let key = ("Main-Regular", 'x' as u32);
        let (first, second) = (system(), system());
        let mut cache = GlyphCache::default();
        cache.of(&first).insert(GlyphKey { font: key.0.into(), char_code: key.1 }, Some(GlyphSource::Atlas(gpui::FontId(10), GlyphId(1))));
        assert!(cache.of(&first).get_cloned(&key as &dyn GlyphLookup).is_some());
        assert!(cache.of(&second).get_cloned(&key as &dyn GlyphLookup).is_none());
        assert!(cache.of(&first).get_cloned(&key as &dyn GlyphLookup).is_none());
    }

    #[test]
    fn font_for_katex_and_fallback_families() {
        let regular = font_for("Main-Regular");
        assert_eq!(regular.family.as_ref(), "KaTeX_Main");
        assert_eq!(regular.weight, FontWeight::NORMAL);
        assert_eq!(regular.style, FontStyle::Normal);

        let bold = font_for("Main-Bold");
        assert_eq!(bold.family.as_ref(), "KaTeX_Main");
        assert_eq!(bold.weight, FontWeight::BOLD);
        assert_eq!(bold.style, FontStyle::Normal);

        let italic = font_for("Math-Italic");
        assert_eq!(italic.family.as_ref(), "KaTeX_Math");
        assert_eq!(italic.weight, FontWeight::NORMAL);
        assert_eq!(italic.style, FontStyle::Italic);

        let bold_italic = font_for("Main-BoldItalic");
        assert_eq!(bold_italic.family.as_ref(), "KaTeX_Main");
        assert_eq!(bold_italic.weight, FontWeight::BOLD);
        assert_eq!(bold_italic.style, FontStyle::Italic);

        let no_style = font_for("Main");
        assert_eq!(no_style.family.as_ref(), "KaTeX_Main");
        assert_eq!(no_style.weight, FontWeight::NORMAL);
        assert_eq!(no_style.style, FontStyle::Normal);

        let default_font = gpui::Font::default();
        assert_eq!(font_for("CJK"), default_font);
        assert_eq!(font_for("Emoji"), default_font);

        let cjk_bold = font_for("CJK-Bold");
        assert_eq!(cjk_bold.family, default_font.family);
        assert_eq!(cjk_bold.weight, FontWeight::BOLD);
        assert_eq!(cjk_bold.style, FontStyle::Normal);
    }
}
