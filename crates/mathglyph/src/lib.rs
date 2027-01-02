//! Vector KaTeX-compatible math layout and optional native GPUI rendering built on
//! [RaTeX](https://crates.io/crates/ratex-layout).
//!
//! By default (`default = []`), `mathglyph` builds in **headless mode** with no GPU or windowing
//! dependencies (suitable for `wasm32-unknown-unknown`, iOS/Android FFI, servers, and custom
//! renderers):
//!
//! - [`layout`] parses and lays out LaTeX formulas into cached [`MathLayout`] display lists in `em`
//!   units.
//! - [`layout_tolerant`] renders incomplete or partially typed live-editing LaTeX formulas through
//!   RaTeX's `throwOnError: false` parser mode, coloring broken fragments and returning
//!   byte-spanned [`RepairDiagnostic`] records while isolating transient typing prefixes from the
//!   primary formula cache.
//! - [`FONT_FILES`] and [`font_bytes`] expose the embedded KaTeX TrueType fonts.
//! - [`katex_glyph_outline`] extracts and caches vector glyph contours via `ttf-parser`.
//! - [`katex_has_m_glyph`] checks whether an embedded KaTeX face contains an `'m'` glyph.
//!
//! Enabling the optional `gpui` feature adds native GPUI rendering without intermediate bitmaps or
//! a WebView: standard KaTeX glyphs go through GPUI's GPU glyph atlas, rules draw as quads,
//! radicals/delimiters draw as paths, and `'m'`-less math symbol fonts (`KaTeX_AMS`,
//! `KaTeX_Size1`–`KaTeX_Size4`) automatically fall back to cached `ttf-parser` vector outlines.
//!
//! # Examples
//!
//! Lay out a formula in headless mode and inspect its metrics and display items:
//!
//! ```
//! let laid = mathglyph::layout(r"\frac{a}{b} + \sqrt{x^2 + y^2}", false).unwrap();
//! assert!(laid.width > 0.0);
//! assert!(laid.total_height() > 0.0);
//! assert!(!laid.items().is_empty());
//! ```

use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use ratex_types::MathStyle;
pub use ratex_types::{Color, DisplayItem, PathCommand};

/// Embedded KaTeX TrueType font filenames bundled with this crate.
pub const FONT_FILES: &[&str] = &[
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

/// Return the embedded TTF bytes for a KaTeX font file name (e.g. `"KaTeX_Main-Regular.ttf"`).
pub fn font_bytes(name: &str) -> Option<Cow<'static, [u8]>> {
    ratex_katex_fonts::ttf_bytes(name)
}

/// Per-device formula typeface choice. This affects only the math layout
/// backend, not the notebook source or surrounding UI/content/code fonts.
/// Persist the stable serialised IDs rather than font filenames.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum MathFontChoice {
    #[serde(rename = "stix_two_math")]
    Stix,
    #[serde(rename = "cambria_math")]
    CambriaMath,
    #[default]
    #[serde(rename = "katex_classic", other)]
    Classic,
}

impl MathFontChoice {
    pub const ALL: [Self; 3] = [Self::Classic, Self::Stix, Self::CambriaMath];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Classic => "katex_classic",
            Self::Stix => "stix_two_math",
            Self::CambriaMath => "cambria_math",
        }
    }

    /// Safe migration for missing/unknown stored values and future fonts.
    pub fn from_id(id: &str) -> Self {
        match id {
            "stix_two_math" => Self::Stix,
            "cambria_math" => Self::CambriaMath,
            _ => Self::Classic,
        }
    }

    /// A process-local render identity that changes whenever the pinned font
    /// bytes or layout policy changes. Host layout/image caches should include
    /// the requested choice so an unsupported STIX formula cannot hide a change.
    pub fn revision_id(self) -> &'static str {
        match self {
            Self::Classic => "katex-classic-ratex-0.1.16",
            Self::Stix => {
                #[cfg(feature = "experimental-stix")]
                if let Some(revision) = stix::revision_for(self) {
                    return revision;
                }
                "stix-2.13-b171-math-layout-v2"
            }
            Self::CambriaMath => {
                #[cfg(all(target_os = "windows", feature = "experimental-stix"))]
                if let Some(revision) = stix::revision_for(self) {
                    return revision;
                }
                "cambria-math-unavailable"
            }
        }
    }

    pub fn available(self) -> bool {
        match self {
            Self::Classic => true,
            Self::Stix => cfg!(feature = "experimental-stix"),
            Self::CambriaMath => {
                #[cfg(all(target_os = "windows", feature = "experimental-stix"))]
                {
                    stix::revision_for(self).is_some()
                }
                #[cfg(not(all(target_os = "windows", feature = "experimental-stix")))]
                false
            }
        }
    }
}

/// A laid-out formula in `em` units (multiply by font size for pixels).
///
/// The coordinate origin is at the top-left corner and the baseline sits at `height`.
#[derive(Debug)]
pub struct MathLayout {
    /// Total advance width of the formula in `em`.
    pub width: f32,
    /// Ascent above the baseline in `em`.
    pub height: f32,
    /// Descent below the baseline in `em`.
    pub depth: f32,
    items: Vec<DisplayItem>,
    font_choice: MathFontChoice,
}

impl MathLayout {
    /// Actual resolved typeface. An unsupported STIX request reports Classic
    /// because its whole formula was laid out with the original KaTeX metrics.
    pub fn font_choice(&self) -> MathFontChoice {
        self.font_choice
    }

    /// Total vertical height (`height + depth`) in `em`.
    pub fn total_height(&self) -> f32 {
        self.height + self.depth
    }

    /// Vector display items (glyphs, lines, rectangles, and paths) positioned in `em`.
    pub fn items(&self) -> &[DisplayItem] {
        &self.items
    }
}

const CACHE_GENERATION_ENTRIES: usize = 2048;

pub(crate) struct TwoGenCache<K, V> {
    active: HashMap<K, V>,
    warm: HashMap<K, V>,
    gen_cap: usize,
}

impl<K, V> Default for TwoGenCache<K, V>
where
    K: Eq + std::hash::Hash,
{
    fn default() -> Self {
        Self::new(CACHE_GENERATION_ENTRIES)
    }
}

impl<K, V> TwoGenCache<K, V>
where
    K: Eq + std::hash::Hash,
{
    pub(crate) fn new(gen_cap: usize) -> Self {
        Self { active: HashMap::new(), warm: HashMap::new(), gen_cap: gen_cap.max(1) }
    }

    pub(crate) fn get_cloned<Q>(&mut self, key: &Q) -> Option<V>
    where
        K: std::borrow::Borrow<Q>,
        Q: Eq + std::hash::Hash + ?Sized,
        V: Clone,
    {
        if let Some(val) = self.active.get(key) {
            return Some(val.clone());
        }
        if let Some((owned_key, val)) = self.warm.remove_entry(key) {
            if self.active.len() >= self.gen_cap {
                self.warm = std::mem::take(&mut self.active);
            }
            let out = val.clone();
            self.active.insert(owned_key, val);
            return Some(out);
        }
        None
    }

    pub(crate) fn insert(&mut self, key: K, value: V) {
        if let Some(slot) = self.active.get_mut(&key) {
            *slot = value;
            return;
        }
        self.warm.remove(&key);
        if self.active.len() >= self.gen_cap {
            self.warm = std::mem::take(&mut self.active);
        }
        self.active.insert(key, value);
    }

    #[cfg(test)]
    fn len(&self) -> usize {
        self.active.len() + self.warm.len()
    }
}

#[derive(PartialEq, Eq)]
pub(crate) struct LayoutKey {
    pub(crate) source: Box<str>,
    pub(crate) display: bool,
}

pub(crate) trait LayoutLookup {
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

pub(crate) type LayoutCache = Mutex<TwoGenCache<LayoutKey, Result<Arc<MathLayout>, String>>>;

pub(crate) fn layout_cache() -> &'static LayoutCache {
    static CACHE: OnceLock<LayoutCache> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

pub(crate) fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Parse and lay out LaTeX `source` (without `$` delimiters).
///
/// Results are cached in a bounded two-generation global cache with zero-allocation lookups on
/// cache hits. Pass `display = true` for display-style math (`$$...$$`) or `false` for inline
/// math (`$...$`).
///
/// # Examples
///
/// ```
/// let inline = mathglyph::layout(r"\sum_{i=1}^n i", false).unwrap();
/// let display = mathglyph::layout(r"\sum_{i=1}^n i", true).unwrap();
/// assert!(display.total_height() > inline.total_height());
/// ```
pub fn layout(source: &str, display: bool) -> Result<Arc<MathLayout>, String> {
    let lookup = (source, display);
    if let Some(hit) = lock_unpoisoned(layout_cache()).get_cloned(&lookup as &dyn LayoutLookup) {
        return hit;
    }
    // Laid out without the lock held; another thread may have cached it meanwhile, and
    // the first copy stays the one everybody gets.
    let result = layout_uncached(source, display);
    let mut cache = lock_unpoisoned(layout_cache());
    if let Some(hit) = cache.get_cloned(&lookup as &dyn LayoutLookup) {
        return hit;
    }
    let key = LayoutKey { source: source.into(), display };
    cache.insert(key, result.clone());
    result
}

/// Strict layout with an explicit typeface. Existing layout() remains Classic.
/// STIX fallback is whole-formula, and an unavailable optional feature degrades
/// gracefully to Classic rather than making old documents unreadable.
pub fn layout_with_font(source: &str, display: bool, choice: MathFontChoice) -> Result<Arc<MathLayout>, String> {
    #[cfg(feature = "experimental-stix")]
    if choice != MathFontChoice::Classic {
        return stix::layout_open_type(source, display, choice).map(|out| out.layout);
    }
    let _ = choice;
    layout(source, display)
}

/// Tolerant layout with an explicit user preference. Unsupported and partially
/// typed STIX requests reuse the original recovery path, diagnostics and rich
/// red-fragment rendering instead of mixing incompatible font geometry.
pub fn layout_tolerant_with_font(source: &str, display: bool, error_color: &str, choice: MathFontChoice) -> Result<TolerantLayout, String> {
    #[cfg(feature = "experimental-stix")]
    if choice != MathFontChoice::Classic {
        return stix::layout_open_type_tolerant(source, display, error_color, choice).map(|out| out.result);
    }
    let _ = choice;
    layout_tolerant(source, display, error_color)
}

pub(crate) fn layout_nodes(nodes: &[ratex_parser::ParseNode], display: bool) -> Result<Arc<MathLayout>, String> {
    let options = ratex_layout::LayoutOptions { style: if display { MathStyle::Display } else { MathStyle::Text }, ..Default::default() };
    let root = ratex_layout::layout(nodes, &options);
    ratex_layout::validate_layout(&root)?;
    let list = ratex_layout::to_display_list(&root);
    Ok(Arc::new(MathLayout {
        width: list.width as f32,
        height: list.height as f32,
        depth: list.depth as f32,
        items: list.items,
        font_choice: MathFontChoice::Classic,
    }))
}

pub(crate) fn layout_uncached(source: &str, display: bool) -> Result<Arc<MathLayout>, String> {
    let nodes = ratex_parser::parse(source).map_err(|e| e.to_string())?;
    layout_nodes(&nodes, display)
}

#[derive(PartialEq, Eq)]
pub(crate) struct GlyphKey {
    pub(crate) font: Box<str>,
    pub(crate) char_code: u32,
}

pub(crate) trait GlyphLookup {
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

type OutlineCache = Mutex<TwoGenCache<GlyphKey, Option<Arc<Vec<PathCommand>>>>>;

fn outline_cache() -> &'static OutlineCache {
    static CACHE: OnceLock<OutlineCache> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

fn katex_face(font: &str) -> Option<ttf_parser::Face<'static>> {
    let bytes = match font_bytes(&format!("KaTeX_{font}.ttf"))? {
        Cow::Borrowed(b) => b,
        Cow::Owned(_) => return None,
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

/// Whether `font` is an embedded KaTeX face containing an `'m'` glyph.
///
/// GPUI's text system skips fonts that lack an `'m'` glyph (such as `AMS-Regular` and
/// `Size1-Regular` through `Size4-Regular`), so the GPUI renderer uses this check to fall back
/// to [`katex_glyph_outline`].
///
/// # Examples
///
/// ```
/// assert!(mathglyph::katex_has_m_glyph("Main-Regular"));
/// assert!(!mathglyph::katex_has_m_glyph("AMS-Regular"));
/// ```
pub fn katex_has_m_glyph(font: &str) -> bool {
    katex_face(font).is_some_and(|face| face.glyph_index('m').is_some())
}

/// Extract and cache the vector outline for `char_code` in an embedded KaTeX font
/// (in `em` units, `y` pointing down, origin on the baseline).
///
/// # Examples
///
/// ```
/// let outline = mathglyph::katex_glyph_outline("AMS-Regular", 'R' as u32).unwrap();
/// assert!(!outline.is_empty());
/// ```
pub fn katex_glyph_outline(font: &str, char_code: u32) -> Option<Arc<Vec<PathCommand>>> {
    if glyph_address_is_index(font) {
        return None;
    }
    let lookup = (font, char_code);
    if let Some(hit) = lock_unpoisoned(outline_cache()).get_cloned(&lookup as &dyn GlyphLookup) {
        return hit;
    }
    let outline = katex_glyph_outline_uncached(font, char_code);
    let mut cache = lock_unpoisoned(outline_cache());
    if let Some(hit) = cache.get_cloned(&lookup as &dyn GlyphLookup) {
        return hit;
    }
    cache.insert(GlyphKey { font: font.into(), char_code }, outline.clone());
    outline
}

fn katex_glyph_outline_uncached(font: &str, char_code: u32) -> Option<Arc<Vec<PathCommand>>> {
    let ch = char::from_u32(char_code)?;
    let face = katex_face(font)?;
    let gid = face.glyph_index(ch)?;
    let mut sink = OutlineSink(Vec::new(), 1.0 / face.units_per_em() as f64);
    face.outline_glyph(gid, &mut sink)?;
    Some(Arc::new(sink.0))
}

/// Whether a display face uses a real glyph index instead of a Unicode scalar.
pub fn glyph_address_is_index(font: &str) -> bool {
    // Never reinterpret an index-addressed face as Unicode, even on a host
    // where that face is unavailable (including a stale local face revision).
    font == "STIXTwoMath-2.13b171-gid" || font.starts_with("CambriaMath-local-")
}

/// Resolve the face-specific glyph address from a display item. KaTeX addresses
/// are Unicode characters; the opt-in STIX face tag addresses actual glyph IDs.
pub fn glyph_outline(font: &str, code: u32) -> Option<Arc<Vec<PathCommand>>> {
    if glyph_address_is_index(font) {
        #[cfg(feature = "experimental-stix")]
        {
            return stix::outline_gid(font, code);
        }
        #[cfg(not(feature = "experimental-stix"))]
        {
            return None;
        }
    }
    katex_glyph_outline(font, code)
}

#[cfg(feature = "experimental-stix")]
mod stix;
#[cfg(all(target_os = "windows", feature = "experimental-stix"))]
mod windows_math;
#[cfg(feature = "experimental-stix")]
pub use stix::{layout_stix, layout_stix_tolerant, StixLayout, StixTolerantLayout, STIX_FONT_BYTES, STIX_FONT_LICENSE, STIX_GLYPH_FACE};

#[cfg(any(feature = "gpui", test))]
mod face_style;
mod raster;
mod tolerant;
pub use raster::{rule_raster_span, RuleRasterSpan};
pub use tolerant::{layout_tolerant, RecoveryCode, RepairDiagnostic, ToleranceStatus, TolerantLayout};

#[cfg(feature = "gpui")]
mod element;
#[cfg(feature = "gpui")]
mod gpui_support;
#[cfg(feature = "gpui")]
pub use element::{math, MathElement, MathState};
#[cfg(feature = "gpui")]
pub use gpui_support::{load_fonts, paint};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explicit_choice_preserves_the_classic_default_and_unknown_ids() {
        use serde::de::{
            value::{Error, StrDeserializer},
            Deserialize,
        };
        assert_eq!(MathFontChoice::default(), MathFontChoice::Classic);
        assert_eq!(MathFontChoice::Classic.id(), "katex_classic");
        assert_eq!(MathFontChoice::Stix.id(), "stix_two_math");
        for choice in MathFontChoice::ALL {
            let decoded = MathFontChoice::deserialize(StrDeserializer::<Error>::new(choice.id())).unwrap();
            assert_eq!(decoded, choice);
        }
        assert_eq!(MathFontChoice::from_id("future_font"), MathFontChoice::Classic);
        assert_eq!(MathFontChoice::deserialize(StrDeserializer::<Error>::new("future_font")).unwrap(), MathFontChoice::Classic);
        let a = layout("x^2", false).unwrap();
        let b = layout_with_font("x^2", false, MathFontChoice::Classic).unwrap();
        assert!(Arc::ptr_eq(&a, &b));
        assert_eq!(b.font_choice(), MathFontChoice::Classic);
    }

    #[test]
    fn unavailable_cambria_request_uses_whole_classic_and_never_reinterprets_gid() {
        let choice = MathFontChoice::CambriaMath;
        assert_eq!(choice.id(), "cambria_math");
        assert_eq!(MathFontChoice::from_id(choice.id()), choice);
        #[cfg(not(all(target_os = "windows", feature = "experimental-stix")))]
        assert!(!choice.available());
        if !choice.available() {
            let source = r"\frac{x}{y}";
            let classic = layout(source, true).unwrap();
            let selected = layout_with_font(source, true, choice).unwrap();
            assert_eq!(selected.font_choice(), MathFontChoice::Classic);
            assert_eq!(selected.width, classic.width);
            let selected = layout_tolerant_with_font(r"\frac{x}{", true, "#dc2626", choice).unwrap();
            let classic = layout_tolerant(r"\frac{x}{", true, "#dc2626").unwrap();
            assert_eq!(selected.status, classic.status);
            assert_eq!(selected.diagnostics, classic.diagnostics);
            assert_eq!(selected.layout.font_choice(), MathFontChoice::Classic);
        }
        let stale = "CambriaMath-local-stale-invalid";
        assert!(glyph_address_is_index(stale));
        assert!(glyph_outline(stale, 'x' as u32).is_none());
        assert!(katex_glyph_outline(stale, 'x' as u32).is_none());
    }

    #[test]
    fn requested_and_resolved_font_differ_only_on_whole_formula_fallback() {
        let src = r"\frac{x}{y}";
        let a = layout_with_font(src, false, MathFontChoice::Classic).unwrap();
        let b = layout_with_font(src, false, MathFontChoice::Stix).unwrap();
        if MathFontChoice::Stix.available() {
            assert_ne!(b.font_choice(), a.font_choice());
            assert!(!Arc::ptr_eq(&a, &b));
            let hit = layout_tolerant_with_font(src, false, "#dc2626", MathFontChoice::Stix).unwrap();
            assert!(Arc::ptr_eq(&b, &hit.layout));
            let unsupported = layout_with_font(r"x+\text{中文}", false, MathFontChoice::Stix).unwrap();
            assert_eq!(unsupported.font_choice(), MathFontChoice::Classic);
            assert!(Arc::ptr_eq(&unsupported, &layout(r"x+\text{中文}", false).unwrap()));
        } else {
            assert!(Arc::ptr_eq(&a, &b));
            assert_eq!(b.font_choice(), MathFontChoice::Classic);
        }
        let broken = layout_tolerant_with_font(r"\frac{1}{", false, "#dc2626", MathFontChoice::Stix).unwrap();
        assert_eq!(broken.layout.font_choice(), MathFontChoice::Classic);
        assert!(broken.has_repairs());
    }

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
                assert!(!laid.items().is_empty(), "`{formula}` (display={display}) should emit display items");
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
    fn katex_face_loads_embedded_fonts_and_rejects_unknown() {
        let main = katex_face("Main-Regular").expect("Main-Regular should be embedded");
        assert!(main.glyph_index('m').is_some());

        let ams = katex_face("AMS-Regular").expect("AMS-Regular should be embedded");
        assert!(ams.units_per_em() > 0);

        assert!(katex_face("NonExistent-Regular").is_none());
        assert!(katex_face("").is_none());
    }

    #[test]
    fn font_bytes_loads_all_declared_font_files() {
        for name in FONT_FILES {
            let bytes = font_bytes(name).unwrap_or_else(|| panic!("{name} should be embedded"));
            assert!(!bytes.is_empty(), "{name} should not be empty");
        }
        assert!(font_bytes("KaTeX_NonExistent-Regular.ttf").is_none());
    }

    #[test]
    fn katex_has_m_glyph_distinguishes_text_and_symbol_faces() {
        assert!(katex_has_m_glyph("Main-Regular"));
        assert!(!katex_has_m_glyph("AMS-Regular"));
        assert!(!katex_has_m_glyph("Size1-Regular"));
        assert!(!katex_has_m_glyph("NonExistent-Regular"));
    }

    #[test]
    fn katex_glyph_outline_extracts_and_caches_outlines() {
        let x1 = katex_glyph_outline("Math-Italic", 'x' as u32).expect("Math-Italic 'x' should have an outline");
        assert!(!x1.is_empty());
        let x2 = katex_glyph_outline("Math-Italic", 'x' as u32).expect("cached outline");
        assert!(Arc::ptr_eq(&x1, &x2));

        let real = katex_glyph_outline("AMS-Regular", 'R' as u32).expect("AMS-Regular 'R' should have an outline");
        assert!(!real.is_empty());

        let laid = layout(r"\mathbb{R}", false).expect("blackboard R layout");
        let glyph = laid
            .items()
            .iter()
            .find_map(|item| match item {
                DisplayItem::GlyphPath { font, char_code, .. } => Some((font.as_str(), *char_code)),
                _ => None,
            })
            .expect("blackboard R should emit a GlyphPath");
        let laid_outline = katex_glyph_outline(glyph.0, glyph.1).expect("laid-out glyph should have an outline");
        assert!(!laid_outline.is_empty());

        assert!(katex_glyph_outline("NonExistent-Regular", 'x' as u32).is_none());
        assert!(katex_glyph_outline("Main-Regular", 0xD800).is_none());
        assert!(katex_glyph_outline("AMS-Regular", ' ' as u32).is_none());
    }

    #[test]
    fn two_gen_cache_rotates_without_full_eviction_cliff() {
        let mut cache = TwoGenCache::new(4);
        for i in 0..4 {
            cache.insert(i, i * 10);
        }
        assert_eq!(cache.len(), 4);

        // Updating an existing entry in active does not rotate.
        cache.insert(0, 999);
        assert_eq!(cache.len(), 4);
        assert_eq!(cache.get_cloned(&0), Some(999));

        // 5th distinct entry rotates active -> warm instead of wiping all 4 entries.
        cache.insert(4, 40);
        assert_eq!(cache.len(), 5);
        // Promoting entry 0 from warm moves it back into active.
        assert_eq!(cache.get_cloned(&0), Some(999));

        // Fill active and rotate again: hot entry 0 survives while cold warm entries drop.
        cache.insert(5, 50);
        cache.insert(6, 60);
        cache.insert(7, 70);
        assert!(cache.len() <= 8);
        assert_eq!(cache.get_cloned(&0), Some(999));
        assert_eq!(cache.get_cloned(&1), None);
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
