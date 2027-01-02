//! Experimental OpenType MATH backend for STIX and supported local faces. Deliberately an allow-list of
//! RaTeX AST nodes, not a KaTeX metric-table/font-name substitution. Unsupported
//! nodes (or geometry limits) cause *whole formula* fallback to the existing path.
use std::sync::{Arc, Mutex, OnceLock};

use ratex_layout::spacing::{atom_spacing, MathClass as Class};
use ratex_parser::{
    parse_node::{AlignType, AtomFamily, StyleStr},
    Mode, ParseNode as N,
};
use ttf_parser::{
    math::{Constants, GlyphPart, Kern},
    Face, GlyphId, Tag,
};

use crate::{
    lock_unpoisoned, Color, DisplayItem as D, LayoutKey, LayoutLookup, MathFontChoice, MathLayout, OutlineSink, PathCommand,
    ToleranceStatus, TolerantLayout, TwoGenCache,
};

/// Distinguishes glyph-index addresses from the legacy KaTeX character-code addresses.
/// This stable sentinel refers only to the pinned, embedded face (face index zero).
pub const STIX_GLYPH_FACE: &str = "STIXTwoMath-2.13b171-gid";
pub const STIX_FONT_BYTES: &[u8] = include_bytes!("../fonts/STIXTwoMath-Regular.otf");
pub const STIX_FONT_LICENSE: &str = include_str!("../fonts/OFL-STIX.txt");

#[derive(Clone, Debug)]
pub struct StixLayout {
    pub layout: Arc<MathLayout>,
    /// None when the complete formula used OpenType STIX; Some(reason) means it
    /// used the original KaTeX backend, not a mix of incompatible glyph metrics.
    pub fallback: Option<String>,
}

#[derive(Clone, Debug)]
pub struct StixTolerantLayout {
    pub result: TolerantLayout,
    pub fallback: Option<String>,
}

type Cache = Mutex<TwoGenCache<LayoutKey, Result<StixLayout, String>>>;
type FaceOutlineCache = Mutex<TwoGenCache<u32, Option<Arc<Vec<PathCommand>>>>>;

/// Integral side-limit optics are not interchangeable font metrics. The
/// embedded STIX proof has a measured tuck policy; unverified local faces
/// use their native OpenType MATH italic correction and kerning instead.
#[derive(Clone, Copy, PartialEq, Eq)]
enum IntegralOptics {
    StixTuck,
    #[cfg(any(target_os = "windows", test))]
    FontNative,
}

#[derive(Clone, Copy)]
struct GlyphMetrics {
    advance: u16,
    bounds: ttf_parser::Rect,
    italics: i16,
}

/// A face, its independent bounded glyph/layout caches and exact address
/// namespace. No glyph IDs, advances, MATH tables, or GSUB results are shared
/// between different fonts or versions. Installed bytes remain process-local.
struct MathFace {
    face: Face<'static>,
    choice: MathFontChoice,
    tag: &'static str,
    revision: &'static str,
    optics: IntegralOptics,
    cache: Cache,
    outlines: FaceOutlineCache,
    metrics: OnceLock<Vec<OnceLock<Option<GlyphMetrics>>>>,
    script_ids: OnceLock<Vec<[OnceLock<GlyphId>; 2]>>,
}

impl MathFace {
    fn new(face: Face<'static>, choice: MathFontChoice, tag: &'static str, revision: &'static str, optics: IntegralOptics) -> Self {
        Self {
            face,
            choice,
            tag,
            revision,
            optics,
            cache: Default::default(),
            outlines: Default::default(),
            metrics: OnceLock::new(),
            script_ids: OnceLock::new(),
        }
    }

    /// Bounded by this font's actual GID count. For CFF this avoids repeatedly
    /// interpreting charstrings for ink bounds.
    fn glyph_metrics(&self, id: GlyphId) -> Option<GlyphMetrics> {
        let f = &self.face;
        let entries = self.metrics.get_or_init(|| (0..f.number_of_glyphs()).map(|_| OnceLock::new()).collect());
        let slot = entries.get(usize::from(id.0))?;
        *slot.get_or_init(|| {
            Some(GlyphMetrics {
                advance: f.glyph_hor_advance(id)?,
                bounds: f.glyph_bounding_box(id)?,
                italics: f
                    .tables()
                    .math
                    .and_then(|m| m.glyph_info)
                    .and_then(|g| g.italic_corrections)
                    .and_then(|c| c.get(id))
                    .map_or(0, |v| v.value),
            })
        })
    }

    fn outline_gid(&self, code: u32) -> Option<Arc<Vec<PathCommand>>> {
        if let Some(hit) = lock_unpoisoned(&self.outlines).get_cloned(&code) {
            return hit;
        }
        let result = (|| {
            let id = GlyphId(u16::try_from(code).ok()?);
            if id.0 == 0 {
                return None;
            }
            let mut sink = OutlineSink(Vec::new(), 1.0 / f64::from(self.face.units_per_em()));
            self.face.outline_glyph(id, &mut sink)?;
            Some(Arc::new(sink.0))
        })();
        let mut cache = lock_unpoisoned(&self.outlines);
        if let Some(hit) = cache.get_cloned(&code) {
            return hit;
        }
        cache.insert(code, result.clone());
        result
    }
}

fn stix_face() -> Option<&'static MathFace> {
    static FACE: OnceLock<Option<MathFace>> = OnceLock::new();
    FACE.get_or_init(|| {
        let face = Face::parse(STIX_FONT_BYTES, 0).ok()?;
        Some(MathFace::new(face, MathFontChoice::Stix, STIX_GLYPH_FACE, "stix-2.13-b171-math-layout-v2", IntegralOptics::StixTuck))
    })
    .as_ref()
}

#[cfg(test)]
fn face() -> Option<&'static Face<'static>> {
    stix_face().map(|f| &f.face)
}
#[cfg(test)]
fn layout_cache() -> &'static Cache {
    &stix_face().expect("pinned STIX face").cache
}

/// Select only an actual named face in the chosen file/TTC index. A family
/// named similarly, an out-of-range face, or a text font without usable MATH
/// tables is not sufficient. Used by the Windows probe and open-font tests.
#[cfg(any(target_os = "windows", test))]
fn validate_named_math_face<'a>(data: &'a [u8], index: u32, expected: &str) -> Option<Face<'a>> {
    let face = Face::parse(data, index).ok()?;
    let matched = face
        .names()
        .into_iter()
        .filter(|n| {
            matches!(n.name_id, ttf_parser::name_id::FAMILY | ttf_parser::name_id::TYPOGRAPHIC_FAMILY | ttf_parser::name_id::FULL_NAME)
        })
        .filter_map(|n| n.to_string())
        .any(|name| name.trim().eq_ignore_ascii_case(expected));
    let math = face.tables().math?;
    let c = math.constants?;
    if !matched
        || math.glyph_info.is_none()
        || math.variants.is_none()
        || face.units_per_em() == 0
        || !(1..=100).contains(&c.script_percent_scale_down())
        || !(1..=100).contains(&c.script_script_percent_scale_down())
        || c.fraction_rule_thickness().value <= 0
        || c.radical_rule_thickness().value <= 0
    {
        return None;
    }
    for ch in ['0', 'x', '𝑥', '+', '=', '∫', '√', 'α'] {
        let id = face.glyph_index(ch)?;
        if id.0 == 0 || face.glyph_hor_advance(id).is_none() || face.glyph_bounding_box(id).is_none() {
            return None;
        }
    }
    Some(face)
}

/// Stable process-local revision, based on the actual installed physical file
/// plus its face index. Never retain/log a font path or publish its bytes.
#[cfg(any(target_os = "windows", test))]
fn font_fingerprint(data: &[u8], index: u32) -> u64 {
    // Fixed FNV-1a rather than a process-random map hasher. This is a cache
    // namespace/revision, not a security signature or a substitute for validation.
    data.iter().chain(index.to_le_bytes().iter()).fold(0xcbf29ce484222325, |hash, b| (hash ^ u64::from(*b)).wrapping_mul(0x100000001b3))
}

#[cfg(target_os = "windows")]
fn cambria_face() -> Option<&'static MathFace> {
    static FACE: OnceLock<Option<MathFace>> = OnceLock::new();
    FACE.get_or_init(|| {
        let (bytes, index) = crate::windows_math::local_cambria()?;
        let parsed = validate_named_math_face(&bytes, index, "Cambria Math")?;
        let version: String = parsed
            .names()
            .into_iter()
            .find(|n| n.name_id == ttf_parser::name_id::VERSION && n.is_unicode())
            .and_then(|n| n.to_string())
            .unwrap_or_default()
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '.')
            .take(32)
            .collect();
        let revision = format!("CambriaMath-local-v1-{version}-f{index}-{:016x}", font_fingerprint(&bytes, index));
        // Single validated font file (size capped in the Windows loader),
        // retained only in process memory. The application does not export,
        // write, embed, sync, or retrieve this font from any external source.
        let tag: &'static str = Box::leak(revision.into_boxed_str());
        let bytes: &'static [u8] = Box::leak(bytes.into_boxed_slice());
        let face = validate_named_math_face(bytes, index, "Cambria Math")?;
        let font = MathFace::new(face, MathFontChoice::CambriaMath, tag, tag, IntegralOptics::FontNative);
        for (source, display) in [(r"\rho=\frac{m}{V},\quad v^2-v_0^2=2as", false), (r"\int_0^1 x^2\,dx", true)] {
            let result = compute(source, display, &font).ok()?;
            if result.fallback.is_some() || result.layout.font_choice() != MathFontChoice::CambriaMath {
                return None;
            }
        }
        Some(font)
    })
    .as_ref()
}

pub(crate) fn revision_for(choice: MathFontChoice) -> Option<&'static str> {
    face_for(choice).map(|f| f.revision)
}

fn face_for(choice: MathFontChoice) -> Option<&'static MathFace> {
    match choice {
        MathFontChoice::Stix => stix_face(),
        #[cfg(target_os = "windows")]
        MathFontChoice::CambriaMath => cambria_face(),
        _ => None,
    }
}

fn face_for_tag(tag: &str) -> Option<&'static MathFace> {
    if tag == STIX_GLYPH_FACE {
        return stix_face();
    }
    #[cfg(target_os = "windows")]
    if tag.starts_with("CambriaMath-local-") {
        let f = cambria_face()?;
        if f.tag == tag {
            return Some(f);
        }
    }
    None
}

pub(crate) fn outline_gid(tag: &str, code: u32) -> Option<Arc<Vec<PathCommand>>> {
    face_for_tag(tag)?.outline_gid(code)
}

/// Strict experimental layout. Existing layout()/layout_tolerant() remain unchanged.
pub fn layout_stix(source: &str, display: bool) -> Result<StixLayout, String> {
    layout_open_type(source, display, MathFontChoice::Stix)
}

pub(crate) fn layout_open_type(source: &str, display: bool, choice: MathFontChoice) -> Result<StixLayout, String> {
    let Some(font) = face_for(choice) else {
        return Ok(StixLayout { layout: crate::layout(source, display)?, fallback: Some("Requested math font unavailable".into()) });
    };
    layout_face(source, display, font)
}

fn layout_face(source: &str, display: bool, font: &MathFace) -> Result<StixLayout, String> {
    let lookup = (source, display);
    if let Some(hit) = lock_unpoisoned(&font.cache).get_cloned(&lookup as &dyn LayoutLookup) {
        return hit;
    }
    // Never evict stable layouts for each malformed typing prefix.
    let result = Ok(compute(source, display, font)?);
    let mut cache = lock_unpoisoned(&font.cache);
    if let Some(hit) = cache.get_cloned(&lookup as &dyn LayoutLookup) {
        return hit;
    }
    cache.insert(LayoutKey { source: source.into(), display }, result.clone());
    result
}

/// Incomplete formulas retain production RaTeX recovery, red fragments and diagnostics.
pub fn layout_stix_tolerant(source: &str, display: bool, error_color: &str) -> Result<StixTolerantLayout, String> {
    layout_open_type_tolerant(source, display, error_color, MathFontChoice::Stix)
}

pub(crate) fn layout_open_type_tolerant(
    source: &str,
    display: bool,
    error_color: &str,
    choice: MathFontChoice,
) -> Result<StixTolerantLayout, String> {
    match layout_open_type(source, display, choice) {
        Ok(StixLayout { layout, fallback: None }) => Ok(StixTolerantLayout {
            result: TolerantLayout { layout, status: ToleranceStatus::Exact, diagnostics: Arc::from([]) },
            fallback: None,
        }),
        other => {
            let reason = match other {
                Ok(v) => v.fallback.unwrap_or_else(|| "Unsupported formula".into()),
                Err(_) => "Strict parsing failed; legacy recovery".into(),
            };
            Ok(StixTolerantLayout { result: crate::layout_tolerant(source, display, error_color)?, fallback: Some(reason) })
        }
    }
}

fn compute(source: &str, display: bool, font: &MathFace) -> Result<StixLayout, String> {
    let nodes = ratex_parser::parse(source).map_err(|e| e.to_string())?;
    let result = (|| -> LResult<MathLayout> {
        let mut engine = Engine::new(font, 4096)?;
        let style = Style { display, level: 0, cramped: false, alphabet: Alphabet::Default, dotless: false };
        let b = engine.row(&nodes, style, 0)?;
        engine.finish(b)
    })();
    match result {
        Ok(layout) => Ok(StixLayout { layout: Arc::new(layout), fallback: None }),
        Err(reason) => Ok(StixLayout { layout: crate::layout(source, display)?, fallback: Some(reason.to_owned()) }),
    }
}
type LResult<T> = Result<T, &'static str>;

#[derive(Clone, Copy)]
enum Alphabet {
    Default,
    Upright,
    Italic,
    Bold,
    Blackboard,
    Script,
    Fraktur,
    Sans,
    Mono,
    BoldItalic,
}
#[derive(Clone, Copy)]
struct Style {
    display: bool,
    level: u8,
    cramped: bool,
    alphabet: Alphabet,
    dotless: bool,
}
impl Style {
    fn script(self, cramped: bool) -> Self {
        Self { display: false, level: (self.level + 1).min(2), cramped, ..self }
    }

    fn fraction(self, cramped: bool) -> Self {
        if self.display {
            Self { display: false, cramped, ..self }
        } else {
            self.script(cramped)
        }
    }
}

#[derive(Clone)]
struct B {
    w: f64,
    h: f64,
    d: f64,
    ic: f64,
    class: Option<Class>,
    gid: Option<(GlyphId, f64)>,
    items: Vec<D>,
}
impl B {
    fn empty() -> Self {
        Self { w: 0., h: 0., d: 0., ic: 0., class: Some(Class::Ord), gid: None, items: Vec::new() }
    }
    fn space(w: f64) -> Self {
        Self { w, class: None, ..Self::empty() }
    }
    fn place(&mut self, child: B, x: f64, y: f64) {
        self.h = self.h.max(child.h - y);
        self.d = self.d.max(child.d + y);
        self.w = self.w.max(x + child.w);
        self.items.extend(child.items.into_iter().map(|mut i| {
            translate(&mut i, x, y);
            i
        }));
    }
    fn line(&mut self, x: f64, y: f64, width: f64, thickness: f64) {
        self.h = self.h.max(-y + thickness / 2.);
        self.d = self.d.max(y + thickness / 2.);
        self.w = self.w.max(x + width);
        self.items.push(D::Line { x, y, width, thickness, dashed: false, color: Color::BLACK });
    }
    fn rect(&mut self, x: f64, y: f64, width: f64, height: f64) {
        self.w = self.w.max(x + width);
        self.h = self.h.max(-y);
        self.d = self.d.max(y + height);
        self.items.push(D::Rect { x, y, width, height, color: Color::BLACK });
    }
}
fn translate(i: &mut D, dx: f64, dy: f64) {
    match i {
        D::GlyphPath { x, y, .. } | D::Line { x, y, .. } | D::Rect { x, y, .. } | D::Path { x, y, .. } => {
            *x += dx;
            *y += dy;
        }
    }
}

struct Engine<'a> {
    font: &'a MathFace,
    face: &'a Face<'static>,
    constants: Constants<'static>,
    units: f64,
    budget: usize,
}
impl<'a> Engine<'a> {
    fn new(font: &'a MathFace, budget: usize) -> LResult<Self> {
        let face = &font.face;
        let constants = face.tables().math.and_then(|m| m.constants).ok_or("Missing MATH constants")?;
        Ok(Self { font, face, constants, units: f64::from(face.units_per_em()), budget })
    }
    fn tick(&mut self) -> LResult<()> {
        self.budget = self.budget.checked_sub(1).ok_or("OpenType MATH resource budget")?;
        Ok(())
    }
    fn scale(&self, s: Style) -> f64 {
        match s.level {
            0 => 1.,
            1 => f64::from(self.constants.script_percent_scale_down()) / 100.,
            _ => f64::from(self.constants.script_script_percent_scale_down()) / 100.,
        }
    }
    fn m(&self, v: ttf_parser::math::MathValue<'_>, s: Style) -> f64 {
        f64::from(v.value) / self.units * self.scale(s)
    }
    fn axis(&self, s: Style) -> f64 {
        self.m(self.constants.axis_height(), s)
    }

    fn finish(&self, mut b: B) -> LResult<MathLayout> {
        let mut left: f64 = 0.;
        let mut right = b.w;
        for item in &b.items {
            match item {
                D::GlyphPath { x, y, scale, char_code, .. } => {
                    if ![x, y, scale].into_iter().all(|v| v.is_finite()) || *scale <= 0. {
                        return Err("Non-finite MATH glyph geometry");
                    }
                    let gid = GlyphId(u16::try_from(*char_code).map_err(|_| "Invalid glyph index")?);
                    let bb = self.font.glyph_metrics(gid).ok_or("No glyph bounds")?.bounds;
                    if self.font.optics != IntegralOptics::StixTuck && self.font.outline_gid(*char_code).is_none() {
                        return Err("Local math face lacks a drawable outline");
                    }
                    let k = scale / self.units;
                    left = left.min(x + f64::from(bb.x_min) * k);
                    right = right.max(x + f64::from(bb.x_max) * k);
                    b.h = b.h.max(-y + f64::from(bb.y_max) * k);
                    b.d = b.d.max(y - f64::from(bb.y_min) * k);
                }
                D::Line { x, y, width, thickness, .. } => {
                    if ![x, y, width, thickness].into_iter().all(|v| v.is_finite()) || *width < 0. || *thickness <= 0. {
                        return Err("Non-finite MATH rule geometry");
                    }
                    left = left.min(*x);
                    right = right.max(x + width);
                }
                D::Rect { x, y, width, height, .. } => {
                    if ![x, y, width, height].into_iter().all(|v| v.is_finite()) || *width < 0. || *height < 0. {
                        return Err("Non-finite MATH rectangle geometry");
                    }
                    left = left.min(*x);
                    right = right.max(x + width);
                }
                D::Path { .. } => return Err("Unexpected prototype path"),
            }
        }
        let width = right - left;
        if ![width, b.h, b.d].into_iter().all(|v| v.is_finite() && (0. ..=1024.).contains(&v)) || b.items.len() > 8192 {
            return Err("OpenType MATH geometry budget");
        }
        for item in &mut b.items {
            translate(item, -left, b.h);
        }
        Ok(MathLayout { width: width as f32, height: b.h as f32, depth: b.d as f32, items: b.items, font_choice: self.font.choice })
    }

    // STIX has ssty alternates for real script/scriptscript glyphs. This small
    // single-glyph implementation only applies that known OpenType feature.
    fn script_gid(&self, gid: GlyphId, s: Style) -> GlyphId {
        if s.level == 0 {
            return gid;
        }
        let cache =
            self.font.script_ids.get_or_init(|| (0..self.face.number_of_glyphs()).map(|_| [OnceLock::new(), OnceLock::new()]).collect());
        cache
            .get(usize::from(gid.0))
            .map_or(gid, |slots| *slots[usize::from(s.level.min(2) - 1)].get_or_init(|| self.lookup_script_gid(gid, s)))
    }

    fn lookup_script_gid(&self, mut gid: GlyphId, s: Style) -> GlyphId {
        let Some(gsub) = self.face.tables().gsub else { return gid };
        let Some(feature) = gsub.features.find(Tag::from_bytes(b"ssty")) else { return gid };
        use ttf_parser::gsub::{SingleSubstitution as Single, SubstitutionSubtable as Sub};
        for index in feature.lookup_indices {
            let Some(lookup) = gsub.lookups.get(index) else { continue };
            for i in 0..lookup.subtables.len() {
                let Some(subtable) = lookup.subtables.get::<Sub>(i) else { continue };
                let next = match subtable {
                    Sub::Alternate(a) => {
                        a.coverage.get(gid).and_then(|k| a.alternate_sets.get(k)).and_then(|set| set.alternates.get(u16::from(s.level - 1)))
                    }
                    Sub::Single(Single::Format1 { coverage, delta }) => {
                        coverage.get(gid).map(|_| GlyphId(gid.0.wrapping_add_signed(delta)))
                    }
                    Sub::Single(Single::Format2 { coverage, substitutes }) => coverage.get(gid).and_then(|k| substitutes.get(k)),
                    _ => None,
                };
                if let Some(next) = next {
                    gid = next;
                    break;
                }
            }
        }
        gid
    }

    fn single_feature_gid(&self, mut gid: GlyphId, tag: &[u8; 4]) -> GlyphId {
        let Some(gsub) = self.face.tables().gsub else {
            return gid;
        };
        let Some(feature) = gsub.features.find(Tag::from_bytes(tag)) else {
            return gid;
        };
        use ttf_parser::gsub::{SingleSubstitution as Single, SubstitutionSubtable as Sub};
        for index in feature.lookup_indices {
            let Some(lookup) = gsub.lookups.get(index) else {
                continue;
            };
            for n in 0..lookup.subtables.len() {
                let next = match lookup.subtables.get::<Sub>(n) {
                    Some(Sub::Single(Single::Format1 { coverage, delta })) => {
                        coverage.get(gid).map(|_| GlyphId(gid.0.wrapping_add_signed(delta)))
                    }
                    Some(Sub::Single(Single::Format2 { coverage, substitutes })) => coverage.get(gid).and_then(|k| substitutes.get(k)),
                    _ => None,
                };
                if let Some(next) = next {
                    gid = next;
                    break;
                }
            }
        }
        gid
    }

    fn glyph_by_id(&mut self, gid: GlyphId, s: Style) -> LResult<B> {
        self.tick()?;
        if gid.0 == 0 {
            return Err("Missing glyph");
        }
        let scale = self.scale(s);
        let k = scale / self.units;
        let metrics = self.font.glyph_metrics(gid).ok_or("Missing glyph metrics")?;
        let w = f64::from(metrics.advance) * k;
        let bb = metrics.bounds;
        let ic = f64::from(metrics.italics) * k;
        Ok(B {
            w,
            h: (f64::from(bb.y_max) * k).max(0.),
            d: (-f64::from(bb.y_min) * k).max(0.),
            ic,
            class: Some(Class::Ord),
            gid: Some((gid, scale)),
            items: vec![D::GlyphPath { x: 0., y: 0., scale, font: self.font.tag.into(), char_code: u32::from(gid.0), color: Color::BLACK }],
        })
    }
    fn glyph(&mut self, ch: char, s: Style) -> LResult<B> {
        let id = self.face.glyph_index(ch).ok_or("Math font cmap lacks symbol")?;
        let id = if s.dotless { self.single_feature_gid(id, b"dtls") } else { id };
        self.glyph_by_id(self.script_gid(id, s), s)
    }
    fn symbol(&mut self, text: &str, s: Style, italic: bool) -> LResult<B> {
        let ch = symbol(text).ok_or("Unsupported symbol mapping")?;
        let ch = alphabet(ch, s.alphabet, italic).ok_or("Unsupported math alphabet mapping")?;
        self.glyph(ch, s)
    }

    fn row(&mut self, nodes: &[N], s: Style, depth: usize) -> LResult<B> {
        if depth > 48 {
            return Err("OpenType MATH nesting limit");
        }
        let mut boxes = Vec::new();
        for n in nodes {
            boxes.push(self.node(n, s, depth + 1)?);
        }
        // Reuse the production RaTeX TeX atom spacing table and normalize unary +/-.
        for i in 0..boxes.len() {
            if boxes[i].class != Some(Class::Bin) {
                continue;
            }
            let prev = boxes[..i].iter().rev().find_map(|b| b.class);
            let next = boxes[i + 1..].iter().find_map(|b| b.class);
            if matches!(prev, None | Some(Class::Bin | Class::Op | Class::Rel | Class::Open | Class::Punct))
                || matches!(next, None | Some(Class::Rel | Class::Close | Class::Punct))
            {
                boxes[i].class = Some(Class::Ord);
            }
        }
        if boxes.len() == 1 {
            return Ok(boxes.pop().unwrap());
        }
        let mut out = B::empty();
        let mut cursor = 0.;
        let mut previous = None;
        for b in boxes {
            if let (Some(a), Some(c)) = (previous, b.class) {
                cursor += atom_spacing(a, c, s.level > 0) * self.scale(s) / 18.;
            }
            if b.class.is_some() {
                previous = b.class;
            }
            let next = cursor + b.w;
            out.place(b, cursor, 0.);
            cursor = next;
        }
        out.w = cursor.max(0.);
        Ok(out)
    }

    fn node(&mut self, n: &N, s: Style, depth: usize) -> LResult<B> {
        self.tick()?;
        if depth > 48 {
            return Err("OpenType MATH nesting limit");
        }
        use N::*;
        match n {
            MathOrd { mode: Mode::Math, text, .. } => self.symbol(text, s, true),
            TextOrd { mode: Mode::Math, text, .. } => self.symbol(text, s, false),
            Atom { mode: Mode::Math, family, text, .. } => {
                let mut b = self.symbol(text, s, false)?;
                b.class = Some(match family {
                    AtomFamily::Bin => Class::Bin,
                    AtomFamily::Close => Class::Close,
                    AtomFamily::Inner => Class::Inner,
                    AtomFamily::Open => Class::Open,
                    AtomFamily::Punct => Class::Punct,
                    AtomFamily::Rel => Class::Rel,
                });
                Ok(b)
            }
            OrdGroup { mode: Mode::Math, body, .. } => {
                let mut b = self.row(body, s, depth)?;
                b.class = Some(Class::Ord);
                Ok(b)
            }
            SpacingNode { text, .. } => {
                let mu = match text.as_str() {
                    r"\," => 3.,
                    r"\:" | r"\>" => 4.,
                    r"\;" => 5.,
                    r"\!" => -3.,
                    r"\quad" => 18.,
                    r"\qquad" => 36.,
                    r"\ " | "~" | " " => 6.,
                    _ => return Err("Unsupported explicit spacing"),
                };
                Ok(B::space(mu * self.scale(s) / 18.))
            }
            Kern { dimension, .. } => {
                let v = match dimension.unit.as_str() {
                    "mu" => dimension.number / 18.,
                    "em" => dimension.number,
                    "pt" => dimension.number / 10.,
                    _ => return Err("Unsupported kern unit"),
                };
                if !v.is_finite() || v.abs() > 8. {
                    return Err("Unsupported kern extent");
                }
                Ok(B::space(v * self.scale(s)))
            }
            Font { font, body, .. } => {
                let alphabet = match font.as_str() {
                    "mathrm" => Alphabet::Upright,
                    "mathit" => Alphabet::Italic,
                    "mathbf" => Alphabet::Bold,
                    "mathbb" => Alphabet::Blackboard,
                    "mathcal" => Alphabet::Script,
                    "mathfrak" => Alphabet::Fraktur,
                    "mathsf" => Alphabet::Sans,
                    "mathtt" => Alphabet::Mono,
                    "boldsymbol" | "mathbold" => Alphabet::BoldItalic,
                    "mathnormal" => Alphabet::Default,
                    _ => return Err("Unsupported font command"),
                };
                self.node(body, Style { alphabet, ..s }, depth + 1)
            }
            Styling { style, body, .. } => {
                let (display, level) = match style {
                    StyleStr::Display => (true, 0),
                    StyleStr::Text => (false, 0),
                    StyleStr::Script => (false, 1),
                    StyleStr::Scriptscript => (false, 2),
                };
                self.row(body, Style { display, level, ..s }, depth)
            }
            SupSub { base, sup, sub, .. } => {
                let base_node = base.as_deref().ok_or("Empty script base")?;
                let base = self.node(base_node, s, depth + 1)?;
                let sup = sup.as_deref().map(|n| self.node(n, s.script(s.cramped), depth + 1)).transpose()?;
                let sub = sub.as_deref().map(|n| self.node(n, s.script(true), depth + 1)).transpose()?;
                let limits = (matches!(base_node, Op { limits: true, .. } | OperatorName { limits: true, .. }) && s.display)
                    || matches!(
                        base_node,
                        Op { limits: true, always_handle_sup_sub: Some(true), .. }
                            | OperatorName { limits: true, always_handle_sup_sub: true, .. }
                    );
                // STIX integral glyph advances already cover the slanted ink.
                // Their side limits need integral-specific OpenType/TeX optics.
                let integral = matches!(base_node, Op { symbol: true, name: Some(name), .. } if symbol(name).is_some_and(is_integral));
                if integral && self.font.optics == IntegralOptics::StixTuck && s.level > 0 && base.ic <= 0. {
                    return Err("Integral script variant has no italic correction");
                }
                self.scripts(base, sup, sub, s, limits, integral)
            }
            GenFrac { continued, numer, denom, has_bar_line, left_delim, right_delim, bar_size, .. } => {
                if *continued || bar_size.is_some() {
                    return Err("Unimplemented custom fraction");
                }
                let num = self.node(numer, s.fraction(false), depth + 1)?;
                let den = self.node(denom, s.fraction(true), depth + 1)?;
                let b = self.fraction(num, den, s, *has_bar_line)?;
                if left_delim.is_some() || right_delim.is_some() {
                    self.fence(b, left_delim.as_deref().unwrap_or("."), right_delim.as_deref().unwrap_or("."), s)
                } else {
                    Ok(b)
                }
            }
            Sqrt { body, index, .. } => {
                let b = self.node(body, Style { cramped: true, ..s }, depth + 1)?;
                let i = index
                    .as_deref()
                    .map(|n| self.node(n, Style { display: false, level: 2, cramped: true, ..s }, depth + 1))
                    .transpose()?;
                self.radical(b, i, s)
            }
            LeftRight { body, left, right, right_color, .. } => {
                if right_color.is_some() {
                    return Err("Colored fence");
                }
                let b = self.row(body, s, depth)?;
                self.fence(b, left, right, s)
            }
            Op { symbol: true, name: Some(name), suppress_base_shift, .. } => {
                let ch = symbol(name).ok_or("Unsupported large operator")?;
                let mut b = if s.display && name != r"\smallint" {
                    let target = f64::from(self.constants.display_operator_min_height()) / self.units * self.scale(s);
                    self.large_operator(ch, target, s)?
                } else {
                    self.glyph(ch, s)?
                };
                let dy = if suppress_base_shift.unwrap_or(false) { 0. } else { (b.h - b.d) / 2. - self.axis(s) };
                // Keep single glyph identity for italic correction and script kerning.
                b.h = (b.h - dy).max(0.);
                b.d = (b.d + dy).max(0.);
                for i in &mut b.items {
                    translate(i, 0., dy);
                }
                b.class = Some(Class::Op);
                Ok(b)
            }
            Op { symbol: false, name: Some(name), body: None, .. } => {
                let name = name.trim_start_matches('\\');
                if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphabetic()) {
                    return Err("Unsupported operator name");
                }
                let mut b = B::empty();
                for ch in name.chars() {
                    let g = self.glyph(ch, s)?;
                    let x = b.w;
                    b.place(g, x, 0.);
                }
                b.class = Some(Class::Op);
                Ok(b)
            }

            Text { body, font, .. } => {
                if font.as_deref().is_some_and(|f| !matches!(f, "text" | "\\text" | "textrm" | "\\textrm" | "textnormal" | "\\textnormal"))
                {
                    return Err("Unsupported styled math text");
                }
                self.simple_upright_text(body, s, depth + 1)
            }
            OperatorName { body, .. } => {
                let mut b = self.simple_upright_text(body, s, depth + 1)?;
                b.class = Some(Class::Op);
                Ok(b)
            }
            MClass { mclass, body, .. } => {
                let mut b = self.row(body, s, depth + 1)?;
                b.class = Some(match mclass.as_str() {
                    "mord" => Class::Ord,
                    "mop" => Class::Op,
                    "mbin" => Class::Bin,
                    "mrel" => Class::Rel,
                    "mopen" => Class::Open,
                    "mclose" => Class::Close,
                    "mpunct" => Class::Punct,
                    "minner" => Class::Inner,
                    _ => return Err("Unsupported math atom class"),
                });
                Ok(b)
            }
            Accent { label, is_stretchy, base, .. } => {
                let b = self.node(base, Style { cramped: true, dotless: single_accent_symbol(base), ..s }, depth + 1)?;
                self.accent(b, label, is_stretchy.unwrap_or(false), s)
            }
            DelimSizing { size, mclass, delim, .. } => {
                if !(1..=4).contains(size) {
                    return Err("Unsupported delimiter size");
                }
                let ch = symbol(delim).ok_or("Unsupported explicit delimiter")?;
                let target = (0.6 + 0.6 * f64::from(*size)) * self.scale(s);
                let mut b = self.stretch(ch, target, s)?;
                let dy = (b.h - b.d) / 2. - self.axis(s);
                b.h = (b.h - dy).max(0.);
                b.d = (b.d + dy).max(0.);
                for item in &mut b.items {
                    translate(item, 0., dy);
                }
                b.class = Some(match mclass.as_str() {
                    "mord" => Class::Ord,
                    "mopen" => Class::Open,
                    "mclose" => Class::Close,
                    "mrel" => Class::Rel,
                    _ => return Err("Unsupported explicit delimiter class"),
                });
                Ok(b)
            }

            Overline { body, .. } | Underline { body, .. } => {
                let b = self.node(body, s, depth + 1)?;
                let over = matches!(n, Overline { .. });
                let c = self.constants;
                let (gap, thick, extra) = if over {
                    (c.overbar_vertical_gap(), c.overbar_rule_thickness(), c.overbar_extra_ascender())
                } else {
                    (c.underbar_vertical_gap(), c.underbar_rule_thickness(), c.underbar_extra_descender())
                };
                let t = self.m(thick, s);
                let y = if over { -b.h - self.m(gap, s) - t / 2. } else { b.d + self.m(gap, s) + t / 2. };
                let w = b.w;
                let mut out = B::empty();
                out.place(b, 0., 0.);
                out.line(0., y, w, t);
                if over {
                    out.h += self.m(extra, s);
                } else {
                    out.d += self.m(extra, s);
                }
                Ok(out)
            }
            Array { body, row_gaps, hlines_before_row, cols, col_separation_type, add_jot, arraystretch, tags, is_cd, .. } => {
                if row_gaps.iter().any(Option::is_some)
                    || hlines_before_row.iter().any(|r| !r.is_empty())
                    || tags.as_ref().is_some_and(|t| !t.is_empty())
                    || is_cd.unwrap_or(false)
                    || add_jot.unwrap_or(false)
                    || col_separation_type.as_deref().is_some_and(|t| t != "matrix" && t != "small")
                    || !arraystretch.is_finite()
                    || !(0.5..=2.).contains(arraystretch)
                {
                    return Err("Unimplemented array configuration");
                }
                if cols.as_ref().is_some_and(|cs| {
                    cs.iter().any(|c| !matches!(c.align_type, AlignType::Align) || c.align.as_deref().is_some_and(|a| a != "c"))
                }) {
                    return Err("Unimplemented array alignment");
                }
                self.matrix(body, s, depth, *arraystretch)
            }
            _ => Err(n.type_name()),
        }
    }
    fn simple_upright_text(&mut self, nodes: &[N], s: Style, depth: usize) -> LResult<B> {
        // Basic Latin prose and units. Complex scripts, styled text and
        // CJK/emoji preserve whole-formula KaTeX until text shaping is supported.
        if depth > 48 || nodes.len() > 1024 {
            return Err("OpenType MATH text budget");
        }
        let mut out = B::empty();
        for n in nodes {
            self.tick()?;
            match n {
                N::OrdGroup { body, .. } => {
                    let b = self.simple_upright_text(body, s, depth + 1)?;
                    let x = out.w;
                    out.place(b, x, 0.);
                }
                N::MathOrd { text, .. } | N::TextOrd { text, .. } | N::Atom { text, .. } | N::SpacingNode { text, .. } => {
                    let text = if text == r"\ " || text == "~" {
                        " ".to_owned()
                    } else if text.chars().all(|c| c.is_ascii() && !c.is_control() && c != '\\') {
                        text.clone()
                    } else if let Some(c) = ratex_font::get_text_symbol(text).and_then(|v| v.codepoint) {
                        if !c.is_ascii() && !matches!(u32::from(c),0xa0..=0xff|0x2013..=0x2014|0x2018..=0x201d) {
                            return Err("Unsupported math text codepoint");
                        }
                        c.to_string()
                    } else {
                        return Err("Unsupported math text codepoint");
                    };
                    for ch in text.chars() {
                        if ch.is_whitespace() {
                            let gid = self.face.glyph_index(' ').ok_or("Missing text space")?;
                            let w = f64::from(self.face.glyph_hor_advance(gid).ok_or("Missing text space advance")?) * self.scale(s)
                                / self.units;
                            out.w += w;
                        } else {
                            let b = self.glyph(ch, s)?;
                            let x = out.w;
                            out.place(b, x, 0.);
                        }
                    }
                }
                _ => return Err("Unsupported math text content"),
            }
        }
        Ok(out)
    }

    fn accent_attach(&self, b: &B, mark: bool) -> f64 {
        if let Some((id, scale)) = b.gid {
            if let Some(value) =
                self.face.tables().math.and_then(|m| m.glyph_info).and_then(|g| g.top_accent_attachments).and_then(|a| a.get(id))
            {
                return f64::from(value.value) * scale / self.units;
            }
            if mark {
                if let Some(m) = self.font.glyph_metrics(id) {
                    return f64::from(m.bounds.x_min as i32 + m.bounds.x_max as i32) * scale / (2. * self.units);
                }
            }
        }
        b.w / 2.
    }
    fn accent(&mut self, base: B, label: &str, stretch: bool, s: Style) -> LResult<B> {
        let (ch, wide) = match label {
            r"\hat" => ('\u{0302}', false),
            r"\widehat" => ('\u{0302}', true),
            r"\bar" => ('\u{0304}', false),
            r"\vec" => ('\u{20d7}', false),
            r"\dot" => ('\u{0307}', false),
            r"\ddot" => ('\u{0308}', false),
            r"\acute" => ('\u{0301}', false),
            r"\grave" => ('\u{0300}', false),
            r"\tilde" => ('\u{0303}', false),
            r"\widetilde" => ('\u{0303}', true),
            r"\breve" => ('\u{0306}', false),
            r"\check" => ('\u{030c}', false),
            r"\widecheck" => ('\u{030c}', true),
            r"\mathring" => ('\u{030a}', false),
            _ => return Err("Unsupported accent"),
        };
        let base_id = self.face.glyph_index(ch).ok_or("Missing accent glyph")?;
        let mark = if wide || stretch {
            let variants = self
                .face
                .tables()
                .math
                .and_then(|m| m.variants)
                .and_then(|v| v.horizontal_constructions.get(base_id))
                .ok_or("Missing horizontal accent variants")?;
            let target = base.w;
            let chosen = variants
                .variants
                .into_iter()
                .find(|v| f64::from(v.advance_measurement) * self.scale(s) / self.units >= target)
                .ok_or("Wide accent needs assembly")?;
            self.glyph_by_id(chosen.variant_glyph, s)?
        } else {
            let id = if base.h > self.m(self.constants.flattened_accent_base_height(), s) {
                self.single_feature_gid(base_id, b"flac")
            } else {
                base_id
            };
            self.glyph_by_id(self.script_gid(id, s), s)?
        };
        let mark_gid = mark.gid.ok_or("Missing accent address")?;
        let mark_bounds = self.font.glyph_metrics(mark_gid.0).ok_or("Missing accent bounds")?.bounds;
        let base_anchor = self.accent_attach(&base, false);
        let mark_anchor = self.accent_attach(&mark, true);
        let x = base_anchor - mark_anchor;
        let cap = self.m(self.constants.accent_base_height(), s);
        // Shift the actual combining mark above tall bases using the font's
        // accent reference height, and check that its ink clears the base.
        let mark_bottom = -f64::from(mark_bounds.y_min) * mark_gid.1 / self.units;
        let dy = -(base.h - cap).max(0.);
        let dy = dy.min(-base.h - mark_bottom - self.m(self.constants.space_after_script(), s) / 2.);
        let class = base.class;
        let mut b = B::empty();
        b.class = class;
        b.place(base, 0., 0.);
        b.place(mark, x, dy);
        Ok(b)
    }

    fn fraction(&self, num: B, den: B, s: Style, bar: bool) -> LResult<B> {
        let c = self.constants;
        let axis = self.axis(s);
        let t = if bar { self.m(c.fraction_rule_thickness(), s) } else { 0. };
        let (mut up, mut down, gapn, gapd) = if bar {
            if s.display {
                (
                    self.m(c.fraction_numerator_display_style_shift_up(), s),
                    self.m(c.fraction_denominator_display_style_shift_down(), s),
                    self.m(c.fraction_num_display_style_gap_min(), s),
                    self.m(c.fraction_denom_display_style_gap_min(), s),
                )
            } else {
                (
                    self.m(c.fraction_numerator_shift_up(), s),
                    self.m(c.fraction_denominator_shift_down(), s),
                    self.m(c.fraction_numerator_gap_min(), s),
                    self.m(c.fraction_denominator_gap_min(), s),
                )
            }
        } else {
            let (u, d, g) = if s.display {
                (c.stack_top_display_style_shift_up(), c.stack_bottom_display_style_shift_down(), c.stack_display_style_gap_min())
            } else {
                (c.stack_top_shift_up(), c.stack_bottom_shift_down(), c.stack_gap_min())
            };
            (self.m(u, s), self.m(d, s), self.m(g, s) / 2., self.m(g, s) / 2.)
        };
        up = up.max(num.d + axis + t / 2. + gapn);
        down = down.max(den.h - axis + t / 2. + gapd);
        let w = num.w.max(den.w) + 0.16 * self.scale(s);
        let nx = (w - num.w) / 2.;
        let dx = (w - den.w) / 2.;
        let mut b = B::empty();
        b.class = Some(Class::Inner);
        b.w = w;
        b.place(num, nx, -up);
        b.place(den, dx, down);
        if bar {
            if t <= 0. {
                return Err("Invalid MATH rule");
            }
            b.line(0., -axis, w, t);
        }
        Ok(b)
    }

    fn kern_at(&self, glyph: Option<(GlyphId, f64)>, corner: u8, height: f64) -> f64 {
        let Some((id, scale)) = glyph else {
            return 0.;
        };
        let info = self.face.tables().math.and_then(|m| m.glyph_info).and_then(|g| g.kern_infos).and_then(|k| k.get(id));
        let k = info.and_then(|i| match corner {
            0 => i.top_right,
            1 => i.top_left,
            2 => i.bottom_right,
            _ => i.bottom_left,
        });
        let Some(k) = k else {
            return 0.;
        };
        kern_value(k, height * self.units / scale) * scale / self.units
    }
    fn scripts(&self, base: B, sup: Option<B>, sub: Option<B>, s: Style, limits: bool, integral: bool) -> LResult<B> {
        let c = self.constants;
        let ic = base.ic;
        let class = base.class;
        let base_gid = base.gid;
        let mut b = B::empty();
        b.class = class;
        if limits {
            let w = base.w.max(sup.as_ref().map_or(0., |g| g.w + ic.abs())).max(sub.as_ref().map_or(0., |g| g.w + ic.abs()));
            let base_h = base.h;
            let base_d = base.d;
            let x = (w - base.w) / 2.;
            b.place(base, x, 0.);
            b.w = w;
            if let Some(g) = sup {
                let up = base_h + self.m(c.upper_limit_baseline_rise_min(), s).max(g.d + self.m(c.upper_limit_gap_min(), s));
                let x = (w - g.w + ic) / 2.;
                b.place(g, x, -up);
            }
            if let Some(g) = sub {
                let down = base_d + self.m(c.lower_limit_baseline_drop_min(), s).max(g.h + self.m(c.lower_limit_gap_min(), s));
                let x = (w - g.w - ic) / 2.;
                b.place(g, x, down);
            }
            return Ok(b);
        }
        let mut up = 0.;
        let mut down = 0.;
        if let Some(g) = &sup {
            let shift = if s.cramped { c.superscript_shift_up_cramped() } else { c.superscript_shift_up() };
            up = self
                .m(shift, s)
                .max(base.h - self.m(c.superscript_baseline_drop_max(), s))
                .max(g.d + self.m(c.superscript_bottom_min(), s));
        }
        if let Some(g) = &sub {
            down = self
                .m(c.subscript_shift_down(), s)
                .max(base.d + self.m(c.subscript_baseline_drop_min(), s))
                .max(g.h - self.m(c.subscript_top_max(), s));
        }
        if let (Some(sup), Some(sub)) = (&sup, &sub) {
            let min_gap = self.m(c.sub_superscript_gap_min(), s);
            down = down.max(min_gap + sup.d + sub.h - up);
            let raise = (self.m(c.superscript_bottom_max_with_subscript(), s) - (up - sup.d)).max(0.);
            // Preserve the gap; do not shift sub upward beyond its independent minimum.
            up += raise;
        }
        let bw = base.w;
        let bh = base.h;
        let bd = base.d;
        let mut side_items = Vec::new();
        if let Some(g) = sup {
            // Evaluate the two same-height MATH kern pairs, using the smaller sum.
            let k1 = self.kern_at(base_gid, 0, up - g.d) + self.kern_at(g.gid, 3, -g.d);
            let k2 = self.kern_at(base_gid, 0, bh) + self.kern_at(g.gid, 3, bh - up);
            let kern = k1.min(k2);
            // Ordinary characters: the upper script receives italic correction.
            // Integral side limits: the STIX advance already covers the highest
            // slant. Compensate once by tucking the lower script in, like
            // TeX/XeTeX/LuaTeX. Do not shift all other operators or variables.
            let tuck = integral && self.font.optics == IntegralOptics::StixTuck;
            let proposed = (bw + if tuck { 0. } else { ic } + kern).max(0.);
            let x = if integral { self.integral_clear_x(&base, &g, -up, proposed, s) } else { proposed };
            side_items.push((g, x, -up));
        }
        if let Some(g) = sub {
            let k1 = self.kern_at(base_gid, 2, g.h - down) + self.kern_at(g.gid, 1, g.h);
            let k2 = self.kern_at(base_gid, 2, -bd) + self.kern_at(g.gid, 1, down - bd);
            let kern = k1.min(k2);
            let tuck = integral && self.font.optics == IntegralOptics::StixTuck;
            let proposed = (bw + kern - if tuck { ic } else { 0. }).max(0.);
            let x = if integral { self.integral_clear_x(&base, &g, down, proposed, s) } else { proposed };
            side_items.push((g, x, down));
        }
        b.place(base, 0., 0.);
        for (g, x, y) in side_items {
            b.place(g, x, y);
        }
        b.w += self.m(c.space_after_script(), s);
        Ok(b)
    }

    /// Collision safeguard for wide/tall integral bounds. The proposed optical
    /// correction is clamped only when actual integral ink crosses the
    /// script's vertical band, not against the full glyph bounding box.
    /// The minimum gap is the font's MATH spaceAfterScript, not a pixel nudge.
    fn integral_clear_x(&self, base: &B, script: &B, dy: f64, proposed: f64, s: Style) -> f64 {
        let lo = dy - script.h;
        let hi = dy + script.d;
        let mut right: Option<f64> = None;
        for item in &base.items {
            if let D::GlyphPath { x, y, scale, char_code, .. } = item {
                if let Some(path) = self.font.outline_gid(*char_code) {
                    if let Some(extent) = outline_band_right(&path, *x, *y, *scale, lo, hi) {
                        right = Some(right.map_or(extent, |r| r.max(extent)));
                    }
                }
            }
        }
        let mut left: Option<f64> = None;
        for item in &script.items {
            let bound = match item {
                D::GlyphPath { x, scale, char_code, .. } => u16::try_from(*char_code)
                    .ok()
                    .and_then(|i| self.font.glyph_metrics(GlyphId(i)).map(|m| m.bounds))
                    .map(|b| x + f64::from(b.x_min) * scale / self.units),
                D::Line { x, .. } | D::Rect { x, .. } => Some(*x),
                D::Path { .. } => None,
            };
            if let Some(bound) = bound {
                left = Some(left.map_or(bound, |l| l.min(bound)));
            }
        }
        match (right, left) {
            (Some(r), Some(l)) => proposed.max(r + self.m(self.constants.space_after_script(), s) - l),
            _ => proposed,
        }
    }

    fn large_operator(&mut self, ch: char, target: f64, s: Style) -> LResult<B> {
        let base = self.face.glyph_index(ch).ok_or("Missing operator glyph")?;
        let mut chosen = base;
        if let Some(construction) = self.face.tables().math.and_then(|m| m.variants).and_then(|v| v.vertical_constructions.get(base)) {
            // For an n-ary operator the minimum display height is aspirational:
            // a font may have only a smaller display variant (e.g. STIX sum).
            // Choose the first large-enough variant, otherwise the largest one.
            for variant in construction.variants {
                chosen = variant.variant_glyph;
                if f64::from(variant.advance_measurement) / self.units * self.scale(s) >= target {
                    break;
                }
            }
        }
        self.glyph_by_id(chosen, s)
    }

    // Actual MATH variant measured advances and connector recipes; no glyph scaling
    // in one axis and no KaTeX/Unicode mapping for unencoded glyph IDs.
    fn stretch(&mut self, ch: char, target: f64, s: Style) -> LResult<B> {
        let base = self.face.glyph_index(ch).ok_or("Missing stretchy symbol")?;
        let orig = self.glyph_by_id(base, s)?;
        if orig.h + orig.d >= target {
            return Ok(orig);
        }
        let variants = self.face.tables().math.and_then(|m| m.variants).ok_or("Missing MATH variants")?;
        let mapping = variants.vertical_constructions.get(base).ok_or("No vertical construction")?;
        for variant in mapping.variants {
            let advance = f64::from(variant.advance_measurement) / self.units * self.scale(s);
            if advance >= target {
                let b = self.glyph_by_id(variant.variant_glyph, s)?;
                if b.h + b.d >= target - self.scale(s) * 0.04 {
                    return Ok(b);
                }
            }
        }
        let assembly = mapping.assembly.ok_or("No MATH glyph assembly for requested height")?;
        let recipe: Vec<GlyphPart> = assembly.parts.into_iter().collect();
        if recipe.is_empty() || recipe.len() > 32 {
            return Err("Invalid MATH assembly");
        }
        let min = f64::from(variants.min_connector_overlap);
        let target_units = target / self.scale(s) * self.units;
        // For a vertical assembly, parts proceed from bottom to top.
        let mut selected = Vec::new();
        for repeat in 1..=64 {
            selected.clear();
            for p in &recipe {
                let count = if p.part_flags.extender() { repeat } else { 1 };
                for _ in 0..count {
                    selected.push(*p);
                }
            }
            if selected.len() > 192 {
                return Err("OpenType MATH assembly part limit");
            }
            let full: f64 =
                selected.iter().map(|p| f64::from(p.full_advance)).sum::<f64>() - min * (selected.len().saturating_sub(1) as f64);
            if full >= target_units {
                break;
            }
        }
        if selected.is_empty() {
            return Err("Empty MATH assembly");
        }
        for pair in selected.windows(2) {
            if f64::from(pair[0].end_connector_length.min(pair[1].start_connector_length)) < min {
                return Err("Invalid MATH connectors");
            }
        }
        let k = self.scale(s) / self.units;
        let mut cursor = 0.;
        let mut out = B::empty();
        for p in &selected {
            let glyph = self.glyph_by_id(p.glyph_id, s)?;
            let bb = self.font.glyph_metrics(p.glyph_id).ok_or("Missing assembly bounds")?.bounds;
            // Position each part's lower ink edge at the connector advance.
            let baseline = -cursor + f64::from(bb.y_min) * k;
            out.place(glyph, 0., baseline);
            cursor += (f64::from(p.full_advance) - min) * k;
        }
        if out.h + out.d < target - self.scale(s) * 0.08 {
            return Err("MATH assembly too short");
        }
        out.ic = self.m(assembly.italics_correction, s);
        Ok(out)
    }
    fn fence(&mut self, body: B, left: &str, right: &str, s: Style) -> LResult<B> {
        let axis = self.axis(s);
        let target = (body.h - axis).max(body.d + axis) * 2. + 0.12 * self.scale(s);
        let mut out = B::empty();
        out.class = Some(Class::Inner);
        if left != "." {
            let b = self.stretch(symbol(left).ok_or("Unsupported delimiter")?, target, s)?;
            let dy = (b.h - b.d) / 2. - axis;
            out.place(b, 0., dy);
        }
        let x = out.w;
        out.place(body, x, 0.);
        if right != "." {
            let b = self.stretch(symbol(right).ok_or("Unsupported delimiter")?, target, s)?;
            let dy = (b.h - b.d) / 2. - axis;
            let x = out.w;
            out.place(b, x, dy);
        }
        Ok(out)
    }
    fn radical(&mut self, body: B, index: Option<B>, s: Style) -> LResult<B> {
        let c = self.constants;
        let t = self.m(c.radical_rule_thickness(), s);
        let gap = self.m(if s.display { c.radical_display_style_vertical_gap() } else { c.radical_vertical_gap() }, s);
        if t <= 0. || gap < 0. {
            return Err("Invalid radical metrics");
        }
        let target = body.h + body.d + gap + t;
        let radical = self.stretch('√', target, s)?;
        let dy = body.d - radical.d;
        let top = dy - radical.h;
        if top + t > -body.h - gap + 0.06 * self.scale(s) {
            return Err("Insufficient radical clearance");
        }
        let mut out = B::empty();
        let rw = radical.w;
        let cap_right = if self.font.optics == IntegralOptics::StixTuck {
            None
        } else {
            let mut right: Option<f64> = None;
            for item in &radical.items {
                if let D::GlyphPath { x, y, scale, char_code, .. } = item {
                    if let Some(path) = self.font.outline_gid(*char_code) {
                        if let Some(r) = outline_band_right(&path, *x, *y + dy, *scale, top + t * 0.2, top + t * 0.8) {
                            right = Some(right.map_or(r, |previous| previous.max(r)));
                        }
                    }
                }
            }
            let r = right.ok_or("Missing radical top connector")?;
            if r <= t || (r - rw).abs() > self.scale(s) * 0.35 {
                return Err("Unsupported radical connector geometry");
            }
            Some(r)
        };
        let mut x = 0.;
        if let Some(index) = index {
            let pre = self.m(c.radical_kern_before_degree(), s);
            let post = self.m(c.radical_kern_after_degree(), s);
            let y = body.d - (radical.h + radical.d) * (f64::from(c.radical_degree_bottom_raise_percent()) / 100.) - index.d;
            x = (pre + index.w + post).max(0.);
            out.place(index, pre.max(0.), y);
        }
        out.place(radical, x, dy);
        let bx = x + rw.max(cap_right.unwrap_or(rw)) + 0.03 * self.scale(s);
        let end = bx + body.w + 0.05 * self.scale(s);
        out.place(body, bx, 0.);
        // Radical bar must join its glyph: use unsnapped rectangle per #78.
        let start = x + cap_right.map_or(rw - 0.055 * self.scale(s), |r| r - t * 0.5);
        out.rect(start, top, end - start, t);
        out.h += self.m(c.radical_extra_ascender(), s).max(0.);
        Ok(out)
    }
    fn matrix(&mut self, rows: &[Vec<N>], s: Style, depth: usize, stretch: f64) -> LResult<B> {
        if rows.is_empty() || rows.len() > 32 {
            return Err("Unsupported matrix row count");
        }
        let cols = rows[0].len();
        if cols == 0 || cols > 32 || rows.iter().any(|r| r.len() != cols) {
            return Err("Unsupported ragged matrix");
        }
        let mut cells = Vec::new();
        let mut widths = vec![0.0_f64; cols];
        let mut hs = Vec::new();
        let mut ds = Vec::new();
        let cell_style = Style { display: false, ..s };
        for row in rows {
            let mut out = Vec::new();
            let mut h = 0.52 * self.scale(s) * stretch;
            let mut d = 0.19 * self.scale(s) * stretch;
            for (j, n) in row.iter().enumerate() {
                let b = self.node(n, cell_style, depth + 1)?;
                widths[j] = widths[j].max(b.w);
                h = h.max(b.h);
                d = d.max(b.d);
                out.push(b);
            }
            hs.push(h);
            ds.push(d);
            cells.push(out);
        }
        let gap_x = 0.55 * self.scale(s);
        let gap_y = self.m(self.constants.math_leading(), s).max(0.18 * self.scale(s));
        let total: f64 = hs.iter().sum::<f64>() + ds.iter().sum::<f64>() + gap_y * ((rows.len() - 1) as f64);
        let top = -self.axis(s) - total / 2.;
        let mut y = top;
        let mut b = B::empty();
        b.class = Some(Class::Inner);
        for (i, row) in cells.into_iter().enumerate() {
            let baseline = y + hs[i];
            let mut x = 0.;
            for (j, cell) in row.into_iter().enumerate() {
                let cx = x + (widths[j] - cell.w) / 2.;
                b.place(cell, cx, baseline);
                x += widths[j] + gap_x;
            }
            y += hs[i] + ds[i] + gap_y;
        }
        b.w = widths.iter().sum::<f64>() + gap_x * ((cols - 1) as f64);
        Ok(b)
    }
}
fn single_accent_symbol(n: &N) -> bool {
    match n {
        N::MathOrd { .. } | N::TextOrd { .. } => true,
        N::OrdGroup { body, .. } if body.len() == 1 => single_accent_symbol(&body[0]),
        N::Font { body, .. } => single_accent_symbol(body),
        _ => false,
    }
}

fn is_integral(ch: char) -> bool {
    matches!(u32::from(ch), 0x222b..=0x2233)
}

/// Rightmost conservative ink x of the integral outline in a vertical band.
/// A segment's Bézier convex hull bounds its curve. Subdivision limits that
/// hull to the overlapping y band and avoids treating the entire slanted
/// glyph as a rectangle. Coordinates are em, y down, relative to the base.
fn outline_band_right(commands: &[PathCommand], ox: f64, oy: f64, scale: f64, lo: f64, hi: f64) -> Option<f64> {
    let map = |x: f64, y: f64| (ox + x * scale, oy + y * scale);
    let mut cursor = (0., 0.);
    let mut start = cursor;
    let mut right: Option<f64> = None;
    let mut push = |points: &[(f64, f64)]| {
        if let Some(r) = curve_band_right(points, lo, hi, 0) {
            right = Some(right.map_or(r, |old| old.max(r)));
        }
    };
    for cmd in commands {
        match *cmd {
            PathCommand::MoveTo { x, y } => {
                cursor = map(x, y);
                start = cursor;
            }
            PathCommand::LineTo { x, y } => {
                let end = map(x, y);
                push(&[cursor, end]);
                cursor = end;
            }
            PathCommand::QuadTo { x1, y1, x, y } => {
                let end = map(x, y);
                push(&[cursor, map(x1, y1), end]);
                cursor = end;
            }
            PathCommand::CubicTo { x1, y1, x2, y2, x, y } => {
                let end = map(x, y);
                push(&[cursor, map(x1, y1), map(x2, y2), end]);
                cursor = end;
            }
            PathCommand::Close => {
                push(&[cursor, start]);
                cursor = start;
            }
        }
    }
    right
}
fn curve_band_right(points: &[(f64, f64)], lo: f64, hi: f64, depth: u8) -> Option<f64> {
    let top = points.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
    let bottom = points.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max);
    if top > hi || bottom < lo {
        return None;
    }
    if (top >= lo && bottom <= hi) || depth >= 9 || bottom - top < 0.002 {
        return Some(points.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max));
    }
    let n = points.len();
    let mut work = [(0., 0.); 4];
    work[..n].copy_from_slice(points);
    let mut left = [(0., 0.); 4];
    let mut right = [(0., 0.); 4];
    left[0] = work[0];
    right[n - 1] = work[n - 1];
    for level in 1..n {
        for i in 0..n - level {
            work[i] = ((work[i].0 + work[i + 1].0) / 2., (work[i].1 + work[i + 1].1) / 2.);
        }
        left[level] = work[0];
        right[n - 1 - level] = work[n - 1 - level];
    }
    match (curve_band_right(&left[..n], lo, hi, depth + 1), curve_band_right(&right[..n], lo, hi, depth + 1)) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, None) | (None, a) => a,
    }
}

fn kern_value(k: Kern<'_>, height: f64) -> f64 {
    let mut i = 0;
    while i < k.count() {
        if k.height(i).is_some_and(|h| height < f64::from(h.value)) {
            break;
        }
        i += 1;
    }
    k.kern(i).map_or(0., |v| f64::from(v.value))
}
fn symbol(text: &str) -> Option<char> {
    if let Some(c) = ratex_font::get_math_symbol(text).and_then(|s| s.codepoint) {
        // KaTeX's private-use glyph addresses are not Unicode semantics.
        if matches!(u32::from(c),0xe000..=0xf8ff|0xf0000..=0xffffd|0x100000..=0x10fffd) {
            return None;
        }
        return Some(c);
    }
    let mut chars = text.chars();
    let c = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    if matches!(u32::from(c),0xe000..=0xf8ff|0xf0000..=0xffffd|0x100000..=0x10fffd) {
        return None;
    }
    Some(if c == '-' { '−' } else { c })
}
fn alphabet(ch: char, style: Alphabet, italic: bool) -> Option<char> {
    use Alphabet::*;
    let cp = u32::from(ch);
    if !(ch.is_ascii_alphabetic() || ch.is_ascii_digit() || matches!(cp,0x391..=0x3a9|0x3b1..=0x3c9|0x3d1|0x3d5|0x3d6|0x3f0|0x3f1|0x3f5)) {
        return Some(ch);
    }
    let style = match style {
        Default => {
            if italic {
                Italic
            } else {
                Upright
            }
        }
        s => s,
    };
    if matches!(style, Upright) {
        return Some(ch);
    }
    let mut n = if ch.is_ascii_uppercase() {
        let base = match style {
            Italic => 0x1d434,
            Bold => 0x1d400,
            Blackboard => 0x1d538,
            Script => 0x1d49c,
            Fraktur => 0x1d504,
            Sans => 0x1d5a0,
            Mono => 0x1d670,
            BoldItalic => 0x1d468,
            _ => return None,
        };
        base + cp - u32::from('A')
    } else if ch.is_ascii_lowercase() {
        let base = match style {
            Italic => 0x1d44e,
            Bold => 0x1d41a,
            Blackboard => 0x1d552,
            Script => 0x1d4b6,
            Fraktur => 0x1d51e,
            Sans => 0x1d5ba,
            Mono => 0x1d68a,
            BoldItalic => 0x1d482,
            _ => return None,
        };
        base + cp - u32::from('a')
    } else if ch.is_ascii_digit() {
        let base = match style {
            Bold => 0x1d7ce,
            Blackboard => 0x1d7d8,
            Sans => 0x1d7e2,
            Mono => 0x1d7f6,
            Italic | BoldItalic | Script | Fraktur => return Some(ch),
            _ => return None,
        };
        base + cp - u32::from('0')
    } else {
        let (upper, lower, last) = match style {
            Italic => (0x1d6e2, 0x1d6fc, 0x1d716),
            Bold => (0x1d6a8, 0x1d6c2, 0x1d6dc),
            BoldItalic => (0x1d71c, 0x1d736, 0x1d750),
            _ => return None,
        };
        match cp {
            0x391..=0x3a9 => upper + cp - 0x391,
            0x3b1..=0x3c9 => lower + cp - 0x3b1,
            0x3f5 => last,
            0x3d1 => last + 1,
            0x3f0 => last + 2,
            0x3d5 => last + 3,
            0x3f1 => last + 4,
            0x3d6 => last + 5,
            _ => return None,
        }
    };
    // Unicode Letterlike Symbols occupy the missing alphanumeric slots.
    n = match n {
        0x1d455 => 0x210e,
        0x1d53a => 0x2102,
        0x1d53f => 0x210d,
        0x1d545 => 0x2115,
        0x1d547 => 0x2119,
        0x1d548 => 0x211a,
        0x1d549 => 0x211d,
        0x1d551 => 0x2124,
        0x1d49d => 0x212c,
        0x1d4a0 => 0x2130,
        0x1d4a1 => 0x2131,
        0x1d4a3 => 0x210b,
        0x1d4a4 => 0x2110,
        0x1d4a7 => 0x2112,
        0x1d4a8 => 0x2133,
        0x1d4ad => 0x211b,
        0x1d4ba => 0x212f,
        0x1d4bc => 0x210a,
        0x1d4c4 => 0x2134,
        0x1d506 => 0x212d,
        0x1d50b => 0x210c,
        0x1d50c => 0x2111,
        0x1d515 => 0x211c,
        0x1d51d => 0x2128,
        n => n,
    };
    char::from_u32(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLES: &[(&str, bool)] = &[
        (r"x_i,l,1,I,O,0,\alpha,\beta,\rho,\nu", false),
        (r"v^2-v_0^2=2as,\quad E=\frac{1}{2}mv^2", false),
        (r"\frac{\partial^2u}{\partial t^2}=c^2\frac{\partial^2u}{\partial x^2}", true),
        (r"\sum_{n=1}^{\infty}\frac{1}{n^2}=\frac{\pi^2}{6}", true),
        (r"\left(\frac{1+\sqrt{a^2+b^2}}{x_i^{n+1}}\right)^2", true),
        (r"\mathbb{R},\ \mathcal{L},\ \mathbf{F}", false),
        (r"\int_0^1 x^2\,dx", true),
        (r"\sqrt[3]{x^2+y^2}", false),
        (r"\left(\begin{matrix}a&b\\c&d\end{matrix}\right)", true),
        (r"\left(\begin{matrix}a\\b\\c\\d\\e\\f\\g\\h\\i\\j\end{matrix}\right)", true),
        (r"\frac{a}{\frac{b}{\frac{c}{\frac{d}{e}}}}", true),
        (r"\overline{AB}+\underline{x}", false),
    ];

    /// Build an in-memory TTC solely from the existing OFL/KaTeX fonts.
    /// Offset table entries in a TTC are file-relative. No proprietary
    /// fixture, file copy or platform font is involved.
    fn test_collection(fonts: &[&[u8]]) -> Vec<u8> {
        let mut out = vec![0; 12 + fonts.len() * 4];
        out[..4].copy_from_slice(b"ttcf");
        out[4..8].copy_from_slice(&0x00010000_u32.to_be_bytes());
        out[8..12].copy_from_slice(&(fonts.len() as u32).to_be_bytes());
        for (index, font) in fonts.iter().enumerate() {
            while !out.len().is_multiple_of(4) {
                out.push(0);
            }
            let base = out.len();
            out[12 + 4 * index..16 + 4 * index].copy_from_slice(&(base as u32).to_be_bytes());
            out.extend_from_slice(font);
            let tables = usize::from(u16::from_be_bytes([font[4], font[5]]));
            for table in 0..tables {
                let pos = base + 12 + table * 16 + 8;
                let offset = u32::from_be_bytes(out[pos..pos + 4].try_into().unwrap());
                out[pos..pos + 4].copy_from_slice(&(offset + base as u32).to_be_bytes());
            }
        }
        out
    }

    #[test]
    fn local_face_validation_requires_exact_family_math_and_real_ttc_index() {
        assert!(validate_named_math_face(STIX_FONT_BYTES, 0, "STIX Two Math").is_some());
        assert!(validate_named_math_face(STIX_FONT_BYTES, 0, "Cambria Math").is_none());
        assert!(validate_named_math_face(STIX_FONT_BYTES, 1, "STIX Two Math").is_none());
        assert!(validate_named_math_face(b"invalid font", 0, "STIX Two Math").is_none());
        let classic = crate::font_bytes("KaTeX_Main-Regular.ttf").unwrap();
        let collection = test_collection(&[classic.as_ref(), STIX_FONT_BYTES]);
        assert_eq!(ttf_parser::fonts_in_collection(&collection), Some(2));
        assert!(validate_named_math_face(&collection, 0, "STIX Two Math").is_none());
        let f = validate_named_math_face(&collection, 1, "STIX Two Math").unwrap();
        assert_eq!(f.glyph_index('∫'), face().unwrap().glyph_index('∫'));
        assert!(validate_named_math_face(&collection, 2, "STIX Two Math").is_none());
        assert_ne!(font_fingerprint(&collection, 0), font_fingerprint(&collection, 1));
        assert_ne!(font_fingerprint(&collection, 1), font_fingerprint(STIX_FONT_BYTES, 1));
    }

    #[test]
    fn second_math_face_uses_its_own_metrics_gids_cache_and_integral_optics() {
        // Test-only in-memory mutation of the pinned open font. A different
        // script percent proves the generalized engine does not silently use
        // STIX's static constants or caches. No fake Cambria font is shipped.
        let mut bytes = STIX_FONT_BYTES.to_vec();
        let tables = usize::from(u16::from_be_bytes([bytes[4], bytes[5]]));
        let math_table = (0..tables).map(|n| 12 + n * 16).find(|&p| &bytes[p..p + 4] == b"MATH").unwrap();
        let offset = u32::from_be_bytes(bytes[math_table + 8..math_table + 12].try_into().unwrap()) as usize;
        let constants = offset + usize::from(u16::from_be_bytes([bytes[offset + 4], bytes[offset + 5]]));
        bytes[constants..constants + 2].copy_from_slice(&50_i16.to_be_bytes());
        let f = Face::parse(Box::leak(bytes.into_boxed_slice()), 0).unwrap();
        let second = MathFace::new(f, MathFontChoice::CambriaMath, "Test-local-font-gid", "synthetic-v1", IntegralOptics::FontNative);
        let src = r"x^2+\int_0^1 x\,dx";
        let a = layout_stix(src, true).unwrap();
        let b = layout_face(src, true, &second).unwrap();
        assert!(a.fallback.is_none() && b.fallback.is_none());
        assert_eq!(b.layout.font_choice(), MathFontChoice::CambriaMath);
        assert!(b.layout.items().iter().all(|item| match item {
            D::GlyphPath { font, char_code, .. } => font == second.tag && second.outline_gid(*char_code).is_some(),
            _ => true,
        }));
        assert!(b.layout.items().iter().any(|item| matches!(item, D::GlyphPath { scale, .. } if (*scale-0.5).abs()<1e-6)));
        assert_ne!(a.layout.width, b.layout.width);
        assert!(!Arc::ptr_eq(&a.layout, &b.layout));
        assert!(Arc::ptr_eq(&b.layout, &layout_face(src, true, &second).unwrap().layout));
        assert_eq!(second.face.tables().math.unwrap().constants.unwrap().script_percent_scale_down(), 50);

        // Native-font integral policy applies MATH italic correction rather
        // than borrowing the explicitly STIX-only tuck. Same test OTF makes
        // the contrast measurable, without a proprietary Cambria fixture.
        let a = layout_stix(r"\int_0^1", true).unwrap();
        let b = layout_face(r"\int_0^1", true, &second).unwrap();
        let upper_x = |layout: &MathLayout| {
            layout.items().iter().filter_map(|item| if let D::GlyphPath { x, .. } = item { Some(*x) } else { None }).nth(1).unwrap()
        };
        assert!(upper_x(&b.layout) > upper_x(&a.layout) + 0.2);
    }

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_installed_cambria_capability_probe_or_safe_fallback() {
        let choice = MathFontChoice::CambriaMath;
        let sample = r"\rho=\frac{m}{V},\quad v^2-v_0^2=2as";
        if !choice.available() {
            let classic = crate::layout(sample, false).unwrap();
            let unavailable = crate::layout_with_font(sample, false, choice).unwrap();
            assert_eq!(unavailable.font_choice(), MathFontChoice::Classic);
            assert_eq!(unavailable.width, classic.width);
            println!("CAMBRIA_LOCAL unavailable or unsupported; Classic fallback verified");
            return;
        }

        let cases = [
            (sample, false, true),
            (r"\int_0^1 x^2\,dx", true, true),
            (r"\frac{x_i}{y^2}", false, true),
            (r"\sqrt{a^2+b^2}+\sqrt[3]{x+1}", false, false),
            (r"\left(\begin{matrix}a&b\\c&d\end{matrix}\right)", true, false),
            (r"\hat{\theta}=\bar{x},\quad \alpha+\beta=\gamma", false, false),
        ];
        let mut actual = 0;
        for (source, display, required) in cases {
            let result = layout_open_type(source, display, choice).unwrap();
            assert!(result.layout.width.is_finite() && result.layout.total_height().is_finite());
            if result.fallback.is_some() {
                assert!(!required, "installed math font did not render required common formula");
                let classic = crate::layout(source, display).unwrap();
                assert_eq!(result.layout.font_choice(), MathFontChoice::Classic);
                assert_eq!(result.layout.width, classic.width);
                assert_eq!(result.layout.total_height(), classic.total_height());
            } else {
                actual += 1;
                assert_eq!(result.layout.font_choice(), choice);
                assert!(result.layout.items().iter().all(|item| match item {
                    D::GlyphPath { font, char_code, .. } =>
                        font == choice.revision_id() && crate::glyph_outline(font, *char_code).is_some(),
                    _ => true,
                }));
            }
        }
        println!("CAMBRIA_LOCAL representative layouts: {actual}/{} actual face, rest whole Classic", cases.len());
        let incompatible = crate::layout_tolerant_with_font(r"x+\text{中文}", false, "#dc2626", choice).unwrap();
        assert_eq!(incompatible.layout.font_choice(), MathFontChoice::Classic);
        println!("CAMBRIA_LOCAL installed exact family and common render capability verified");
        // Never write or print the font bytes, font file path, glyph contours,
        // rendered screenshot, or derived identity from the installed font.
    }

    #[test]
    fn common_accents_and_latin_units_really_use_stix_layout() {
        for src in
            [r"\vec{x}", r"\hat{i}", r"\widehat{AB}", r"\ddot{x}", r"v=5\text{ m/s}", r"\operatorname{argmax}_{x} f(x)", r"\bigl( x \bigr)"]
        {
            let out = layout_stix(src, false).unwrap();
            assert!(out.fallback.is_none(), "{src}: {:?}", out.fallback);
            assert_scene(&out.layout);
        }
        let f = face().unwrap();
        let a = layout_stix(r"\hat{i}", false).unwrap();
        let normal = f.glyph_index('𝑖').unwrap();
        let D::GlyphPath { char_code, .. } = a.layout.items()[0] else { panic!() };
        assert_ne!(GlyphId(char_code as u16), normal, "dotless GSUB glyph required under the accent");
        let mut e = Engine::new(stix_face().unwrap(), 100).unwrap();
        let s = Style { display: false, level: 0, cramped: false, alphabet: Alphabet::Default, dotless: false };
        let base = e.glyph('𝑥', s).unwrap();
        let expected = e.accent_attach(&base, false);
        let b = e.accent(base, r"\vec", false, s).unwrap();
        let D::GlyphPath { x, char_code, .. } = b.items[1] else { panic!() };
        let mark = e.glyph_by_id(GlyphId(char_code as u16), s).unwrap();
        assert!((x + e.accent_attach(&mark, true) - expected).abs() < 1e-6, "actual MATH attachment points must align");
    }

    #[test]
    fn pinned_font_metrics_and_real_glyph_ids() {
        let f = face().unwrap();
        assert_eq!(f.number_of_glyphs(), 6760);
        assert_eq!(f.units_per_em(), 1000);
        let c = f.tables().math.unwrap().constants.unwrap();
        assert_eq!(c.fraction_rule_thickness().value, 68);
        assert_eq!(c.script_percent_scale_down(), 70);
        assert_eq!(c.script_script_percent_scale_down(), 55);
        let one = layout_stix("x", false).unwrap();
        assert!(one.fallback.is_none());
        let actual = f.glyph_index('𝑥').unwrap();
        assert!(
            matches!(&one.layout.items()[0],D::GlyphPath{font,char_code,..} if font==STIX_GLYPH_FACE && *char_code==u32::from(actual.0))
        );
        let outline = crate::glyph_outline(STIX_GLYPH_FACE, u32::from(actual.0)).unwrap();
        assert!(!outline.is_empty());
        assert!(Arc::ptr_eq(&outline, &crate::glyph_outline(STIX_GLYPH_FACE, u32::from(actual.0)).unwrap()));
        assert!(crate::glyph_outline(STIX_GLYPH_FACE, 0).is_none());
        assert!(crate::glyph_outline(STIX_GLYPH_FACE, u32::MAX).is_none());
        assert!(crate::katex_glyph_outline(STIX_GLYPH_FACE, u32::from(actual.0)).is_none());
    }

    #[test]
    fn supported_sample_ink_fits_scene_and_all_items_are_real_stix_or_rules() {
        for (src, display) in SAMPLES {
            let a = layout_stix(src, *display).unwrap();
            assert!(a.fallback.is_none(), "{src}: {:?}", a.fallback);
            assert_scene(&a.layout);
        }
    }
    fn assert_scene(layout: &MathLayout) {
        assert!(layout.width > 0. && layout.total_height() > 0.);
        let f = face().unwrap();
        let u = f64::from(f.units_per_em());
        let w = f64::from(layout.width);
        let h = f64::from(layout.total_height());
        let eps = 1e-5;
        let mut glyphs = 0;
        for item in layout.items() {
            let (x0, y0, x1, y1) = match item {
                D::GlyphPath { x, y, scale, font, char_code, .. } => {
                    glyphs += 1;
                    assert_eq!(font, STIX_GLYPH_FACE);
                    let bb = f.glyph_bounding_box(GlyphId(*char_code as u16)).unwrap();
                    assert!(crate::glyph_outline(font, *char_code).is_some());
                    let k = scale / u;
                    (x + f64::from(bb.x_min) * k, y - f64::from(bb.y_max) * k, x + f64::from(bb.x_max) * k, y - f64::from(bb.y_min) * k)
                }
                D::Line { x, y, width, thickness, .. } => (*x, y - thickness / 2., x + width, y + thickness / 2.),
                D::Rect { x, y, width, height, .. } => (*x, *y, x + width, y + height),
                D::Path { .. } => panic!("STIX prototype emits index-addressed glyphs and rules"),
            };
            assert!(x0 >= -eps && y0 >= -eps && x1 <= w + eps && y1 <= h + eps, "ink ({x0},{y0},{x1},{y1}), layout ({w},{h})");
        }
        assert!(glyphs > 0);
    }
    #[test]
    fn fractions_use_font_rule_and_script_styles_use_font_percentages() {
        let a = layout_stix(r"\frac{x}{y}", false).unwrap();
        assert!(a.fallback.is_none());
        let rule = a.layout.items().iter().find_map(|i| if let D::Line { thickness, .. } = i { Some(*thickness) } else { None }).unwrap();
        assert!((rule - 0.068).abs() < 1e-9);
        let b = layout_stix("x^{x^x}", false).unwrap();
        assert!(b.fallback.is_none());
        let glyphs: Vec<_> = b
            .layout
            .items()
            .iter()
            .filter_map(|i| if let D::GlyphPath { scale, char_code, .. } = i { Some((*scale, *char_code)) } else { None })
            .collect();
        assert_eq!(glyphs.iter().map(|g| g.0).collect::<Vec<_>>(), vec![1., 0.7, 0.55]);
        assert_ne!(glyphs[0].1, glyphs[1].1, "the real ssty script glyph must be selected");
        assert_ne!(glyphs[1].1, glyphs[2].1, "the real ssty scriptscript glyph must be selected");
        let inline = layout_stix(r"\frac{x}{y}", false).unwrap();
        let display = layout_stix(r"\frac{x}{y}", true).unwrap();
        assert!(display.layout.total_height() > inline.layout.total_height());
    }

    #[test]
    fn forced_fraction_style_and_operator_variants_are_respected() {
        let d = layout_stix(r"\dfrac{x}{y}", false).unwrap();
        let dd = layout_stix(r"\frac{x}{y}", true).unwrap();
        let t = layout_stix(r"\tfrac{x}{y}", true).unwrap();
        let tt = layout_stix(r"\frac{x}{y}", false).unwrap();
        for o in [&d, &dd, &t, &tt] {
            assert!(o.fallback.is_none());
        }
        assert_eq!(d.layout.total_height(), dd.layout.total_height());
        assert_eq!(t.layout.total_height(), tt.layout.total_height());
        assert!(d.layout.total_height() > t.layout.total_height());
        for src in [r"\sum", r"\prod", r"\int"] {
            let a = layout_stix(src, false).unwrap();
            let b = layout_stix(src, true).unwrap();
            assert!(a.fallback.is_none() && b.fallback.is_none(), "{src}");
            assert!(b.layout.total_height() > a.layout.total_height(), "{src}");
        }
    }
    #[test]
    fn script_kerning_uses_same_height_sums_and_font_italic_correction() {
        let f = face().unwrap();
        let mut e = Engine::new(stix_face().unwrap(), 100).unwrap();
        let s = Style { display: false, level: 0, cramped: false, alphabet: Alphabet::Default, dotless: false };
        let base = e.glyph('𝑉', s).unwrap();
        let script = e.glyph('𝑓', s.script(false)).unwrap();
        assert!(base.gid.is_some() && script.gid.is_some());
        let mut checks = 0;
        for (g, _) in [base.gid.unwrap(), script.gid.unwrap()] {
            if f.tables().math.unwrap().glyph_info.unwrap().kern_infos.unwrap().get(g).is_some() {
                checks += 1;
            }
        }
        assert!(checks > 0, "STIX test needs actual MATH kerning info");
        let b = e.scripts(base.clone(), Some(script.clone()), None, s, false, false).unwrap();
        let D::GlyphPath { x, y, .. } = &b.items[1] else { panic!() };
        let up = -y;
        let k1 = e.kern_at(base.gid, 0, up - script.d) + e.kern_at(script.gid, 3, -script.d);
        let k2 = e.kern_at(base.gid, 0, base.h) + e.kern_at(script.gid, 3, base.h - up);
        let expected = (base.w + base.ic + k1.min(k2)).max(0.);
        assert!((x - expected).abs() < 1e-9);
    }
    #[test]
    fn integral_side_limits_tuck_once_and_keep_the_font_vertical_geometry() {
        for display in [false, true] {
            for src in
                [r"\int_0^1", r"\iint_a^b", r"\iiint_a^b", r"\oint_a^b", r"\oiint_a^b", r"\oiiint_a^b", r"∫_0^1", r"\int\nolimits_0^1"]
            {
                let stix = layout_stix(src, display).unwrap();
                assert!(stix.fallback.is_none(), "{src}: {:?}", stix.fallback);
                assert_scene(&stix.layout);
                let glyphs: Vec<_> = stix
                    .layout
                    .items()
                    .iter()
                    .filter_map(|i| {
                        if let D::GlyphPath { x, y, scale, char_code, .. } = i {
                            Some((*x, *y, *scale, GlyphId(*char_code as u16)))
                        } else {
                            None
                        }
                    })
                    .collect();
                assert_eq!(glyphs.len(), 3, "{src}");
                let op = glyphs[0];
                let upper = glyphs[1];
                let lower = glyphs[2];
                let f = face().unwrap();
                let units = f64::from(f.units_per_em());
                let advance = f64::from(f.glyph_hor_advance(op.3).unwrap()) * op.2 / units;
                let correction = f
                    .tables()
                    .math
                    .unwrap()
                    .glyph_info
                    .unwrap()
                    .italic_corrections
                    .unwrap()
                    .get(op.3)
                    .map_or(0., |v| f64::from(v.value) * op.2 / units);
                assert!(correction > 0.);
                assert!((upper.0 - op.0 - advance).abs() < 0.09, "{src} upper side must use full width, not width plus correction");
                assert!((lower.0 - op.0 - (advance - correction)).abs() < 0.12, "{src} lower side must tuck into the integral");
                // The actual operator curve and script ink must be separated at
                // the script's overlapping y band (not a rectangular glyph bbox).
                let outline = crate::glyph_outline(STIX_GLYPH_FACE, u32::from(op.3 .0)).unwrap();
                for script in [upper, lower] {
                    let bb = f.glyph_bounding_box(script.3).unwrap();
                    let scale = script.2 / units;
                    let top = script.1 - f64::from(bb.y_max) * scale;
                    let bottom = script.1 - f64::from(bb.y_min) * scale;
                    if let Some(right) = outline_band_right(&outline, op.0, op.1, op.2, top, bottom) {
                        let left = script.0 + f64::from(bb.x_min) * scale;
                        assert!(left - right >= 0.039, "{src} real ink clearance {}", left - right);
                    }
                }
            }
        }
    }

    #[test]
    fn explicit_integral_limits_stay_stacked_and_use_math_baseline_gaps() {
        let f = face().unwrap();
        let c = f.tables().math.unwrap().constants.unwrap();
        for display in [false, true] {
            let a = layout_stix(r"\int\limits_0^1", display).unwrap();
            let side = layout_stix(r"\int\nolimits_0^1", display).unwrap();
            assert!(a.fallback.is_none() && side.fallback.is_none());
            let gs: Vec<_> = a
                .layout
                .items()
                .iter()
                .filter_map(|i| {
                    if let D::GlyphPath { x, y, scale, char_code, .. } = i {
                        Some((*x, *y, *scale, GlyphId(*char_code as u16)))
                    } else {
                        None
                    }
                })
                .collect();
            let (x, y, k, id) = gs[0];
            let bb = f.glyph_bounding_box(id).unwrap();
            let unit = f64::from(f.units_per_em());
            let top = y - f64::from(bb.y_max) * k / unit;
            let bottom = y - f64::from(bb.y_min) * k / unit;
            assert!(top - gs[1].1 >= f64::from(c.upper_limit_baseline_rise_min().value) / unit - 1e-7);
            assert!(gs[2].1 - bottom >= f64::from(c.lower_limit_baseline_drop_min().value) / unit - 1e-7);
            assert!(gs[1].0 < x + f64::from(f.glyph_hor_advance(id).unwrap()) / unit);
            assert!(a.layout.total_height() > side.layout.total_height());
            assert_scene(&a.layout);
        }
        let small = layout_stix(r"\smallint", true).unwrap();
        let inline = layout_stix(r"\int", false).unwrap();
        let large = layout_stix(r"\int", true).unwrap();
        assert!(small.fallback.is_none());
        assert_eq!(small.layout.total_height(), inline.layout.total_height());
        assert!(small.layout.total_height() < large.layout.total_height());
    }

    #[test]
    fn compound_integral_bound_guard_uses_outline_band() {
        let mut e = Engine::new(stix_face().unwrap(), 1000).unwrap();
        let s = Style { display: true, level: 0, cramped: false, alphabet: Alphabet::Default, dotless: false };
        let base = e.large_operator('∫', 1.8, s).unwrap();
        let a = ratex_parser::parse(r"\frac{a}{b}").unwrap();
        let mut bound = e.row(&a, s.script(true), 0).unwrap();
        // A deliberately tall bound: the detached old layout was safe but
        // unnecessarily wide. With the tucked offset, guard must widen only
        // when its actual vertical band meets the integral's ink.
        bound.h = 1.05;
        let proposed = base.w - base.ic;
        let x = e.integral_clear_x(&base, &bound, 0.72, proposed, s);
        assert!(x > proposed + 0.02, "expected contour-sensitive correction for tall lower bound");
        for src in [r"\int_{\frac{a}{b}}^{\frac{c}{d}}", r"\int_{x=-\infty}^{x=+\infty}", r"\oiint_{a+b}^{c+d}"] {
            let a = layout_stix(src, true).unwrap();
            assert!(a.fallback.is_none(), "{src}: {:?}", a.fallback);
            assert_scene(&a.layout);
        }
    }

    #[test]
    fn malformed_live_input_does_not_enter_stable_stix_cache() {
        let src = r"\frac{123456789}{";
        assert!(layout_stix(src, false).is_err());
        let lookup = (src, false);
        assert!(lock_unpoisoned(layout_cache()).get_cloned(&lookup as &dyn LayoutLookup).is_none());
    }

    #[test]
    fn tall_matrix_uses_unencoded_connector_glyphs_and_displays_larger_operators() {
        let tall = layout_stix(SAMPLES[9].0, true).unwrap();
        assert!(tall.fallback.is_none());
        let f = face().unwrap();
        let base = f.glyph_index('(').unwrap();
        let construction = f.tables().math.unwrap().variants.unwrap().vertical_constructions.get(base).unwrap();
        let recipe = construction.assembly.unwrap();
        let extender = recipe.parts.into_iter().find(|p| p.part_flags.extender()).unwrap().glyph_id;
        let count = tall
            .layout
            .items()
            .iter()
            .filter(|item| matches!(item,D::GlyphPath{char_code,..} if *char_code==u32::from(extender.0)))
            .count();
        assert!(count >= 2, "expected repeated extender, got {count}");
        let a = layout_stix(r"\sum", false).unwrap();
        let b = layout_stix(r"\sum", true).unwrap();
        assert!(a.fallback.is_none() && b.fallback.is_none());
        assert!(b.layout.total_height() > a.layout.total_height());
        let (D::GlyphPath { char_code: ga, .. }, D::GlyphPath { char_code: gb, .. }) = (&a.layout.items()[0], &b.layout.items()[0]) else {
            panic!()
        };
        assert_ne!(ga, gb);
    }

    #[test]
    fn unsupported_uses_whole_katex_arc_and_tolerant_keeps_repairs() {
        let src = r"x+\text{测试}";
        let stix = layout_stix(src, false).unwrap();
        assert!(stix.fallback.is_some());
        let katex = crate::layout(src, false).unwrap();
        assert!(Arc::ptr_eq(&stix.layout, &katex));
        assert!(!stix.layout.items().iter().any(|i| matches!(i,D::GlyphPath{font,..} if font==STIX_GLYPH_FACE)));
        let broken = r"\frac{1}{";
        assert!(layout_stix(broken, false).is_err());
        let tolerant = layout_stix_tolerant(broken, false, "#dc2626").unwrap();
        let legacy = crate::layout_tolerant(broken, false, "#dc2626").unwrap();
        assert!(tolerant.fallback.is_some() && tolerant.result.has_repairs());
        assert_eq!(tolerant.result.diagnostics.as_ref(), legacy.diagnostics.as_ref());
        assert!(Arc::ptr_eq(&tolerant.result.layout, &legacy.layout));
    }
    #[test]
    fn experimental_cache_is_separate_from_default_and_thread_safe() {
        let src = r"x^{13}+\sqrt{y}";
        let a = layout_stix(src, false).unwrap();
        let legacy = crate::layout(src, false).unwrap();
        assert!(a.fallback.is_none());
        assert!(!Arc::ptr_eq(&a.layout, &legacy));
        assert!(!Arc::ptr_eq(&a.layout, &layout_stix(src, true).unwrap().layout));
        std::thread::scope(|scope| {
            for _ in 0..8 {
                let reference = Arc::clone(&a.layout);
                scope.spawn(move || assert!(Arc::ptr_eq(&reference, &layout_stix(src, false).unwrap().layout)));
            }
        });
        assert!(Arc::ptr_eq(&legacy, &crate::layout(src, false).unwrap()));
    }
}
