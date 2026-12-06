//! KaTeX-compatible math for Flowie: RaTeX lays formulas out, GPUI paints them
//! natively (KaTeX glyphs through the GPU glyph atlas, rules as quads, radicals
//! and big delimiters as paths). Layouts are cached per (source, display).

use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use gpui::{point, px, App, Bounds, FontStyle, FontWeight, GlyphId, Hsla, PathBuilder, Pixels, Point, SharedString, TextRun, Window};
use ratex_types::{Color, DisplayItem, MathStyle, PathCommand};

const FONT_FILES: &[&str] = &[
    "KaTeX_AMS-Regular.ttf",
    "KaTeX_Caligraphic-Bold.ttf",
    "KaTeX_Caligraphic-Regular.ttf",
    "KaTeX_Fraktur-Bold.ttf",
    "KaTeX_Fraktur-Regular.ttf",
    "KaTeX_Main-Bold.ttf",
    "KaTeX_Main-BoldItalic.ttf",
    "KaTeX_Main-Italic.ttf",
    "KaTeX_Main-Regular.ttf",
    "KaTeX_Math-BoldItalic.ttf",
    "KaTeX_Math-Italic.ttf",
    "KaTeX_SansSerif-Bold.ttf",
    "KaTeX_SansSerif-Italic.ttf",
    "KaTeX_SansSerif-Regular.ttf",
    "KaTeX_Script-Regular.ttf",
    "KaTeX_Size1-Regular.ttf",
    "KaTeX_Size2-Regular.ttf",
    "KaTeX_Size3-Regular.ttf",
    "KaTeX_Size4-Regular.ttf",
    "KaTeX_Typewriter-Regular.ttf",
];

/// Register the embedded KaTeX fonts with GPUI. Call once at startup.
pub fn load_fonts(cx: &App) {
    let fonts = FONT_FILES.iter().filter_map(|name| ratex_katex_fonts::ttf_bytes(name)).collect::<Vec<_>>();
    if let Err(err) = cx.text_system().add_fonts(fonts) {
        eprintln!("flowie-math: failed to load KaTeX fonts: {err}");
    }
}

/// A laid-out formula in em units (multiply by font size for pixels).
/// Origin is top-left; the baseline sits at `height`.
#[derive(Debug)]
pub struct MathLayout {
    pub width: f32,
    pub height: f32,
    pub depth: f32,
    items: Vec<DisplayItem>,
}

impl MathLayout {
    pub fn total_height(&self) -> f32 {
        self.height + self.depth
    }
}

const MAX_CACHE_ENTRIES: usize = 4096;

#[derive(PartialEq, Eq)]
struct LayoutKey {
    source: Box<str>,
    display: bool,
}

trait LayoutLookup {
    fn as_key(&self) -> (&str, bool);
}

impl LayoutLookup for LayoutKey {
    fn as_key(&self) -> (&str, bool) {
        (&self.source, self.display)
    }
}

impl LayoutLookup for (&str, bool) {
    fn as_key(&self) -> (&str, bool) {
        *self
    }
}

impl std::hash::Hash for LayoutKey {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.as_key().hash(state);
    }
}

impl std::hash::Hash for dyn LayoutLookup + '_ {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.as_key().hash(state);
    }
}

impl PartialEq for dyn LayoutLookup + '_ {
    fn eq(&self, other: &Self) -> bool {
        self.as_key() == other.as_key()
    }
}

impl Eq for dyn LayoutLookup + '_ {}

impl<'a> std::borrow::Borrow<dyn LayoutLookup + 'a> for LayoutKey {
    fn borrow(&self) -> &(dyn LayoutLookup + 'a) {
        self
    }
}

type LayoutCache = Mutex<HashMap<LayoutKey, Result<Arc<MathLayout>, String>>>;

fn layout_cache() -> &'static LayoutCache {
    static CACHE: OnceLock<LayoutCache> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

fn insert_bounded<K: Eq + std::hash::Hash, V>(cache: &mut HashMap<K, V>, key: K, value: V) {
    if cache.len() >= MAX_CACHE_ENTRIES && !cache.contains_key(&key) {
        cache.clear();
    }
    cache.insert(key, value);
}

/// Parse and lay out `source` (without `$` delimiters). Cached; zero-allocation on cache hit.
pub fn layout(source: &str, display: bool) -> Result<Arc<MathLayout>, String> {
    let lookup = (source, display);
    if let Some(hit) = lock_unpoisoned(layout_cache()).get(&lookup as &dyn LayoutLookup) {
        return hit.clone();
    }
    // Laid out without the lock held; another thread may have cached it meanwhile, and
    // the first copy stays the one everybody gets.
    let result = layout_uncached(source, display);
    let mut cache = lock_unpoisoned(layout_cache());
    if let Some(hit) = cache.get(&lookup as &dyn LayoutLookup) {
        return hit.clone();
    }
    let key = LayoutKey { source: source.into(), display };
    insert_bounded(&mut cache, key, result.clone());
    result
}

fn layout_uncached(source: &str, display: bool) -> Result<Arc<MathLayout>, String> {
    let nodes = ratex_parser::parse(source).map_err(|e| e.to_string())?;
    let options = ratex_layout::LayoutOptions { style: if display { MathStyle::Display } else { MathStyle::Text }, ..Default::default() };
    let root = ratex_layout::layout(&nodes, &options);
    ratex_layout::validate_layout(&root)?;
    let list = ratex_layout::to_display_list(&root);
    Ok(Arc::new(MathLayout { width: list.width as f32, height: list.height as f32, depth: list.depth as f32, items: list.items }))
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

#[derive(PartialEq, Eq)]
struct GlyphKey {
    font: Box<str>,
    char_code: u32,
}

trait GlyphLookup {
    fn as_key(&self) -> (&str, u32);
}

impl GlyphLookup for GlyphKey {
    fn as_key(&self) -> (&str, u32) {
        (&self.font, self.char_code)
    }
}

impl GlyphLookup for (&str, u32) {
    fn as_key(&self) -> (&str, u32) {
        *self
    }
}

impl std::hash::Hash for GlyphKey {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.as_key().hash(state);
    }
}

impl std::hash::Hash for dyn GlyphLookup + '_ {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.as_key().hash(state);
    }
}

impl PartialEq for dyn GlyphLookup + '_ {
    fn eq(&self, other: &Self) -> bool {
        self.as_key() == other.as_key()
    }
}

impl Eq for dyn GlyphLookup + '_ {}

impl<'a> std::borrow::Borrow<dyn GlyphLookup + 'a> for GlyphKey {
    fn borrow(&self) -> &(dyn GlyphLookup + 'a) {
        self
    }
}

type GlyphCache = Mutex<HashMap<GlyphKey, Option<GlyphSource>>>;

fn glyph_cache() -> &'static GlyphCache {
    static CACHE: OnceLock<GlyphCache> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

fn katex_face(font: &str) -> Option<ttf_parser::Face<'static>> {
    let bytes = match ratex_katex_fonts::ttf_bytes(&format!("KaTeX_{font}.ttf"))? {
        std::borrow::Cow::Borrowed(b) => b,
        std::borrow::Cow::Owned(_) => return None,
    };
    ttf_parser::Face::parse(bytes, 0).ok()
}

struct OutlineSink(Vec<PathCommand>, f64);

impl ttf_parser::OutlineBuilder for OutlineSink {
    fn move_to(&mut self, x: f32, y: f32) {
        let k = self.1;
        self.0.push(PathCommand::MoveTo { x: x as f64 * k, y: -y as f64 * k });
    }
    fn line_to(&mut self, x: f32, y: f32) {
        let k = self.1;
        self.0.push(PathCommand::LineTo { x: x as f64 * k, y: -y as f64 * k });
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let k = self.1;
        self.0.push(PathCommand::QuadTo { x1: x1 as f64 * k, y1: -y1 as f64 * k, x: x as f64 * k, y: -y as f64 * k });
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let k = self.1;
        self.0.push(PathCommand::CubicTo {
            x1: x1 as f64 * k,
            y1: -y1 as f64 * k,
            x2: x2 as f64 * k,
            y2: -y2 as f64 * k,
            x: x as f64 * k,
            y: -y as f64 * k,
        });
    }
    fn close(&mut self) {
        self.0.push(PathCommand::Close);
    }
}

fn resolve_glyph(font: &str, char_code: u32, window: &Window) -> Option<GlyphSource> {
    let lookup = (font, char_code);
    if let Some(hit) = lock_unpoisoned(glyph_cache()).get(&lookup as &dyn GlyphLookup) {
        return hit.clone();
    }
    let ch = char::from_u32(char_code);
    let resolved = ch.and_then(|ch| {
        if let Some(face) = katex_face(font) {
            if face.glyph_index('m').is_none() {
                let gid = face.glyph_index(ch)?;
                let mut sink = OutlineSink(Vec::new(), 1.0 / face.units_per_em() as f64);
                face.outline_glyph(gid, &mut sink)?;
                return Some(GlyphSource::Outline(Arc::new(sink.0)));
            }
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
    if let Some(hit) = cache.get(&lookup as &dyn GlyphLookup) {
        return hit.clone();
    }
    insert_bounded(&mut cache, GlyphKey { font: font.into(), char_code }, resolved.clone());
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

/// Paint `layout` with its top-left at `origin`, at `font_size` px per em.
/// Must be called during an element's paint phase.
pub fn paint(layout: &MathLayout, origin: Point<Pixels>, font_size: Pixels, color: Hsla, window: &mut Window) {
    let fs = f32::from(font_size);
    let at = |x: f64, y: f64| point(origin.x + px(x as f32 * fs), origin.y + px(y as f32 * fs));
    for item in &layout.items {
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
                // Keep rules at least one device pixel thick so fraction bars never vanish.
                let min = 1.0 / window.scale_factor();
                let h = (*thickness as f32 * fs).max(min);
                let top = at(*x, *y) - point(px(0.), px(h / 2.));
                window.paint_quad(gpui::fill(Bounds::new(top, gpui::size(px(*width as f32 * fs), px(h))), tint(c, color)));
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

mod element;
pub use element::{math, MathElement};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layout_basic_formulas() {
        let formulas =
            ["x^2 + y^2", r"\frac{a}{b}", r"\sqrt{x}", r"\sum_{i=1}^n i", r"\left(\begin{matrix} a & b \\ c & d \end{matrix}\right)"];
        for formula in formulas {
            for display in [false, true] {
                let laid = layout(formula, display).unwrap_or_else(|e| panic!("failed to lay out `{formula}` (display={display}): {e}"));
                assert!(laid.width > 0.0, "`{formula}` (display={display}) should have positive width");
                assert!(laid.height > 0.0, "`{formula}` (display={display}) should have positive height");
                assert!(laid.total_height() > 0.0, "`{formula}` (display={display}) should have positive total height");
                assert_eq!(laid.total_height(), laid.height + laid.depth);
                assert!(!laid.items.is_empty(), "`{formula}` (display={display}) should emit display items");
            }
        }
    }

    #[test]
    fn layout_display_differs_from_inline() {
        for formula in [r"\sum_{i=1}^n i", r"\frac{1}{2}"] {
            let inline = layout(formula, false).expect("inline layout");
            let display = layout(formula, true).expect("display layout");
            assert!(
                display.total_height() > inline.total_height(),
                "`{formula}` display total_height ({}) should exceed inline ({})",
                display.total_height(),
                inline.total_height()
            );
        }
    }

    #[test]
    fn layout_cache_hit_reuses_arc() {
        let first = layout("x^2 + y^2", false).expect("first layout");
        let second = layout("x^2 + y^2", false).expect("second layout");
        assert!(Arc::ptr_eq(&first, &second));

        let display = layout("x^2 + y^2", true).expect("display layout");
        assert!(!Arc::ptr_eq(&first, &display));
    }

    #[test]
    fn layout_from_many_threads_hands_out_one_copy() {
        let source = r"\int_0^1 x^{17} \, dx";
        let layouts: Vec<Arc<MathLayout>> = std::thread::scope(|s| {
            let handles: Vec<_> = (0..8).map(|_| s.spawn(|| layout(source, true).unwrap())).collect();
            handles.into_iter().map(|h| h.join().unwrap()).collect()
        });
        let cached = layout(source, true).unwrap();
        assert!(layouts.iter().all(|l| Arc::ptr_eq(l, &cached)));
    }

    #[test]
    fn layout_invalid_latex_returns_and_caches_err() {
        let first = layout(r"\frac{1", false);
        assert!(first.is_err());
        let first_err = first.unwrap_err();
        assert!(!first_err.is_empty());

        let second = layout(r"\frac{1", false);
        assert_eq!(second.unwrap_err(), first_err);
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

    #[test]
    fn katex_face_loads_embedded_fonts_and_rejects_unknown() {
        let main = katex_face("Main-Regular").expect("Main-Regular should be embedded");
        assert!(main.glyph_index('m').is_some());

        let ams = katex_face("AMS-Regular").expect("AMS-Regular should be embedded");
        assert!(ams.units_per_em() > 0);

        assert!(katex_face("NonExistent-Regular").is_none());
        assert!(katex_face("").is_none());
    }

    #[test]
    fn insert_bounded_enforces_upper_bound() {
        let mut map = HashMap::new();
        for i in 0..MAX_CACHE_ENTRIES {
            insert_bounded(&mut map, i, i);
        }
        assert_eq!(map.len(), MAX_CACHE_ENTRIES);

        // Updating an existing entry at capacity should not clear the cache.
        insert_bounded(&mut map, 0, 999);
        assert_eq!(map.len(), MAX_CACHE_ENTRIES);
        assert_eq!(map.get(&0), Some(&999));

        // Inserting a new entry beyond capacity resets the cache before inserting.
        insert_bounded(&mut map, MAX_CACHE_ENTRIES, 42);
        assert_eq!(map.len(), 1);
        assert_eq!(map.get(&MAX_CACHE_ENTRIES), Some(&42));
    }

    #[test]
    fn lock_unpoisoned_recovers_after_panic() {
        let mutex = Arc::new(Mutex::new(123usize));
        let poisoned = Arc::clone(&mutex);
        let _ = std::thread::spawn(move || {
            let mut guard = poisoned.lock().unwrap();
            *guard = 456;
            panic!("intentional poison");
        })
        .join();
        assert!(mutex.is_poisoned());
        assert_eq!(*lock_unpoisoned(&mutex), 456);
    }
}
