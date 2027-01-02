//! RaTeX math layout serialized into a platform-independent vector drawing scene for UIKit /
//! CoreGraphics. Coordinates are in `em` units (multiply by font size for points), with origin at
//! top-left and baseline at `height`.

use mathglyph::{Color, DisplayItem, PathCommand, RecoveryCode};

/// A color on a math item. When `uses_foreground` is true (`r == 0 && g == 0 && b == 0`), the
/// host renders with its current text color scaled by `a`; otherwise it uses `(r, g, b, a)`.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct MathColor {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
    pub uses_foreground: bool,
}

/// One vector contour segment in `em` units.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Enum)]
pub enum MathPathCmd {
    MoveTo { x: f32, y: f32 },
    LineTo { x: f32, y: f32 },
    QuadTo { x1: f32, y1: f32, x: f32, y: f32 },
    CubicTo { x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32 },
    Close,
}

/// One drawing instruction in a [`MathScene`].
#[derive(Debug, Clone, PartialEq, uniffi::Enum)]
pub enum MathDrawItem {
    /// Vector path (KaTeX glyph outlines as well as radical signs and delimiters).
    Path { commands: Vec<MathPathCmd>, fill: bool, color: MathColor },
    /// Horizontal rule centered vertically on `y` (fraction bars, overlines, `\hdashline`).
    Rule { x: f32, y: f32, width: f32, thickness: f32, dashed: bool, color: MathColor },
    /// Filled box (`\colorbox` backgrounds).
    Rect { x: f32, y: f32, width: f32, height: f32, color: MathColor },
    /// Fallback text run at baseline `(x, y)` for characters outside embedded KaTeX faces
    /// (such as CJK or Emoji inside `\text{…}`).
    Text { x: f32, y: f32, scale: f32, text: String, bold: bool, italic: bool, color: MathColor },
}

/// A laid-out formula ready to draw at any font size (`em` units; baseline at `height`).
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct MathScene {
    pub width: f32,
    pub height: f32,
    pub depth: f32,
    pub items: Vec<MathDrawItem>,
}

fn math_color(c: &Color) -> MathColor {
    MathColor { r: c.r, g: c.g, b: c.b, a: c.a, uses_foreground: c.r == 0.0 && c.g == 0.0 && c.b == 0.0 }
}

fn transform_cmds(commands: &[PathCommand], ox: f64, oy: f64, scale: f64) -> Vec<MathPathCmd> {
    let map = |px: f64, py: f64| ((ox + px * scale) as f32, (oy + py * scale) as f32);
    commands
        .iter()
        .map(|cmd| match *cmd {
            PathCommand::MoveTo { x, y } => {
                let (x, y) = map(x, y);
                MathPathCmd::MoveTo { x, y }
            }
            PathCommand::LineTo { x, y } => {
                let (x, y) = map(x, y);
                MathPathCmd::LineTo { x, y }
            }
            PathCommand::QuadTo { x1, y1, x, y } => {
                let (x1, y1) = map(x1, y1);
                let (x, y) = map(x, y);
                MathPathCmd::QuadTo { x1, y1, x, y }
            }
            PathCommand::CubicTo { x1, y1, x2, y2, x, y } => {
                let (x1, y1) = map(x1, y1);
                let (x2, y2) = map(x2, y2);
                let (x, y) = map(x, y);
                MathPathCmd::CubicTo { x1, y1, x2, y2, x, y }
            }
            PathCommand::Close => MathPathCmd::Close,
        })
        .collect()
}

/// Paint-only rule geometry in logical points of the current raster target.
#[derive(Debug, Clone, Copy, PartialEq, uniffi::Record)]
pub struct MathRuleRasterSpan {
    pub top: f64,
    pub height: f64,
}

/// The same horizontal-rule pixel policy used by native and web GPUI.
#[uniffi::export]
pub fn math_rule_raster_span(center: f64, thickness: f64, scale: f64) -> Option<MathRuleRasterSpan> {
    mathglyph::rule_raster_span(center, thickness, scale).map(|span| MathRuleRasterSpan { top: span.top, height: span.height })
}

const MATH_ERROR_COLOR: &str = "#dc2626";

/// Device-local math typography preference; Classic remains the default.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, uniffi::Enum)]
pub enum MathFontChoice {
    #[default]
    Classic,
    Stix,
}

impl From<MathFontChoice> for mathglyph::MathFontChoice {
    fn from(choice: MathFontChoice) -> Self {
        match choice {
            MathFontChoice::Classic => Self::Classic,
            MathFontChoice::Stix => Self::Stix,
        }
    }
}

impl From<mathglyph::MathFontChoice> for MathFontChoice {
    fn from(choice: mathglyph::MathFontChoice) -> Self {
        match choice {
            mathglyph::MathFontChoice::Classic => Self::Classic,
            mathglyph::MathFontChoice::Stix => Self::Stix,
            // Cambria Math is a locally installed Windows GPUI option, never an Apple FFI font.
            mathglyph::MathFontChoice::CambriaMath => Self::Classic,
        }
    }
}

/// Stable, non-localized preference ID shared by all platforms.
#[uniffi::export]
pub fn math_font_choice_id(choice: MathFontChoice) -> String {
    mathglyph::MathFontChoice::from(choice).id().to_owned()
}

/// Missing, unknown, or Windows-only preference values use Classic on the Apple bridge.
#[uniffi::export]
pub fn math_font_choice_from_id(id: String) -> MathFontChoice {
    mathglyph::MathFontChoice::from_id(&id).into()
}

/// Cache identity of a rendering backend, including its font/layout revision.
#[uniffi::export]
pub fn math_font_revision_id(choice: MathFontChoice) -> String {
    mathglyph::MathFontChoice::from(choice).revision_id().to_owned()
}

/// The font license for the app's open-source notices (the font is embedded in Rust).
#[uniffi::export]
pub fn math_font_stix_license() -> String {
    mathglyph::STIX_FONT_LICENSE.to_owned()
}

/// The vector scene and the actual backend that produced it. Unsupported STIX formulas
/// use the complete Classic scene, including source recovery and diagnostics.
#[derive(Debug, Clone, PartialEq, uniffi::Record)]
pub struct MathFontScene {
    pub scene: MathScene,
    pub resolved_font: MathFontChoice,
    pub render_revision: String,
}

/// Parse and lay out LaTeX `source` (without `$` delimiters), repairing incomplete or malformed
/// fragments in red (`#dc2626`) and returning `None` only when hard parser resource limits fail.
/// This original API remains Classic for callers which don't choose a font.
#[uniffi::export]
pub fn layout_math(source: String, display: bool) -> Option<MathScene> {
    let laid = mathglyph::layout_tolerant(&source, display, MATH_ERROR_COLOR).ok()?.layout;
    serialize_scene(&laid)
}

/// Lay out a formula using the chosen font. Fall back to Classic as a whole if the experimental
/// path cannot produce a complete vector scene (never reinterpret a STIX GID as Unicode).
#[uniffi::export]
pub fn layout_math_with_font(source: String, display: bool, font: MathFontChoice) -> Option<MathFontScene> {
    let mut laid = mathglyph::layout_tolerant_with_font(&source, display, MATH_ERROR_COLOR, font.into()).ok()?.layout;
    let scene = match serialize_scene(&laid) {
        Some(scene) => scene,
        None if laid.font_choice() != mathglyph::MathFontChoice::Classic => {
            laid = mathglyph::layout_tolerant(&source, display, MATH_ERROR_COLOR).ok()?.layout;
            serialize_scene(&laid)?
        }
        None => return None,
    };
    let resolved_font = laid.font_choice().into();
    Some(MathFontScene { scene, resolved_font, render_revision: math_font_revision_id(resolved_font) })
}

fn allows_vector_scene(choice: mathglyph::MathFontChoice) -> bool {
    matches!(choice, mathglyph::MathFontChoice::Classic | mathglyph::MathFontChoice::Stix)
}

fn allows_vector_glyph_face(font: &str) -> bool {
    // Only the bundled OFL STIX face may supply indexed outlines to the public FFI.
    // A local Cambria GID (or future indexed-only font) must not become a vector or
    // be reinterpreted as Unicode, even if layout metadata were inconsistent.
    !mathglyph::glyph_address_is_index(font) || font == mathglyph::STIX_GLYPH_FACE
}

fn serialize_scene(laid: &mathglyph::MathLayout) -> Option<MathScene> {
    if !allows_vector_scene(laid.font_choice()) {
        return None;
    }
    let mut items = Vec::with_capacity(laid.items().len());
    for item in laid.items() {
        match item {
            DisplayItem::GlyphPath { x, y, scale, font, char_code, color } => {
                if !allows_vector_glyph_face(font) {
                    return None;
                }
                if let Some(cmds) = mathglyph::glyph_outline(font, *char_code) {
                    items.push(MathDrawItem::Path {
                        commands: transform_cmds(&cmds, *x, *y, *scale),
                        fill: true,
                        color: math_color(color),
                    });
                } else if mathglyph::glyph_address_is_index(font) {
                    // A partial STIX scene is worse than a complete Classic fallback.
                    return None;
                } else if let Some(ch) = char::from_u32(*char_code).filter(|c| !c.is_whitespace()) {
                    let (_, style) = font.split_once('-').unwrap_or((font.as_str(), "Regular"));
                    items.push(MathDrawItem::Text {
                        x: *x as f32,
                        y: *y as f32,
                        scale: *scale as f32,
                        text: ch.to_string(),
                        bold: style.contains("Bold"),
                        italic: style.contains("Italic"),
                        color: math_color(color),
                    });
                }
            }
            DisplayItem::Line { x, y, width, thickness, color, dashed } => {
                items.push(MathDrawItem::Rule {
                    x: *x as f32,
                    y: *y as f32,
                    width: *width as f32,
                    thickness: *thickness as f32,
                    dashed: *dashed,
                    color: math_color(color),
                });
            }
            DisplayItem::Rect { x, y, width, height, color } => {
                items.push(MathDrawItem::Rect {
                    x: *x as f32,
                    y: *y as f32,
                    width: *width as f32,
                    height: *height as f32,
                    color: math_color(color),
                });
            }
            DisplayItem::Path { x, y, commands, fill, color } => {
                items.push(MathDrawItem::Path { commands: transform_cmds(commands, *x, *y, 1.0), fill: *fill, color: math_color(color) });
            }
        }
    }
    Some(MathScene { width: laid.width, height: laid.height, depth: laid.depth, items })
}

/// Validate LaTeX `source` (without `$` delimiters): `None` when valid, or the parse/layout error
/// message when invalid.
#[uniffi::export]
pub fn validate_math(source: String, display: bool) -> Option<String> {
    mathglyph::layout(&source, display).err()
}

/// What is wrong with part of a formula (`mathglyph::RecoveryCode`), for the app to put in words.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum MathFaultKind {
    UnclosedBrace,
    UnmatchedCloseBrace,
    MissingArgument,
    UnknownCommand,
    WrongMode,
    InvalidScript,
    UnclosedDelimiter,
    UnmatchedDelimiter,
    UnclosedEnvironment,
    TableStructure,
    MisplacedModifier,
    Unreadable,
}

/// A part of a formula's source (UTF-16 offsets) that can't be read as typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct MathFault {
    pub start: u32,
    pub end: u32,
    pub kind: MathFaultKind,
}

/// What can't be read in a formula being typed; `layout_math` shows it in red.
#[uniffi::export]
pub fn math_faults(source: String, display: bool) -> Vec<MathFault> {
    let len = source.encode_utf16().count() as u32;
    let Ok(laid) = mathglyph::layout_tolerant(&source, display, MATH_ERROR_COLOR) else {
        return vec![MathFault { start: 0, end: len, kind: MathFaultKind::Unreadable }];
    };
    let units = |byte: usize| source[..source.floor_char_boundary(byte)].encode_utf16().count() as u32;
    laid.diagnostics
        .iter()
        .map(|d| (fault_span(&source, d.span.start, d.span.end), d))
        .map(|(span, d)| MathFault {
            start: units(span.start),
            end: units(span.end),
            kind: match d.code {
                RecoveryCode::UnclosedBrace => MathFaultKind::UnclosedBrace,
                RecoveryCode::UnmatchedCloseBrace => MathFaultKind::UnmatchedCloseBrace,
                RecoveryCode::MissingCommandArg => MathFaultKind::MissingArgument,
                RecoveryCode::UnknownCommand => MathFaultKind::UnknownCommand,
                RecoveryCode::ModeIncompatible => MathFaultKind::WrongMode,
                RecoveryCode::InvalidScript => MathFaultKind::InvalidScript,
                RecoveryCode::UnclosedLeftDelim => MathFaultKind::UnclosedDelimiter,
                RecoveryCode::UnmatchedRightDelim => MathFaultKind::UnmatchedDelimiter,
                RecoveryCode::UnclosedEnvironment => MathFaultKind::UnclosedEnvironment,
                RecoveryCode::TableStructure => MathFaultKind::TableStructure,
                RecoveryCode::MisplacedModifier => MathFaultKind::MisplacedModifier,
                RecoveryCode::SurgicalFallback => MathFaultKind::Unreadable,
            },
        })
        .collect()
}

/// A missing piece has no text of its own: it is marked on the character before the gap.
fn fault_span(source: &str, start: usize, end: usize) -> std::ops::Range<usize> {
    if start < end {
        return start..end;
    }
    let before = source[..source.floor_char_boundary(start)].trim_end();
    before.char_indices().next_back().map_or(start..start, |(i, c)| i..i + c.len_utf8())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_rule_raster_matches_shared_geometry() {
        let scene = layout_math(r"\frac{a}{b} + \sqrt{x} + \colorbox{red}{x}".into(), false).unwrap();
        let before = scene.clone();
        let mut rules = 0;
        for item in &scene.items {
            if let MathDrawItem::Rule { y, thickness, .. } = item {
                rules += 1;
                for scale in [1.0, 1.25, 2.0, 3.0] {
                    let center = f64::from(*y) * 12.0;
                    let thickness = f64::from(*thickness) * 12.0;
                    let expected = mathglyph::rule_raster_span(center, thickness, scale).unwrap();
                    let span = math_rule_raster_span(center, thickness, scale).unwrap();
                    assert_eq!((span.top, span.height), (expected.top, expected.height));
                }
            }
        }
        assert!(rules > 0);
        assert!(scene.items.iter().any(|item| matches!(item, MathDrawItem::Rect { .. })));
        assert_eq!(scene, before); // The raster policy cannot change baseline or other scene items.
        assert_eq!(math_rule_raster_span(0.0, 0.0, 1.0), None);
    }

    #[test]
    fn selectable_math_font_keeps_legacy_scene_and_falls_back_as_a_whole() {
        let source = r"\int_0^1 x^2\,dx + \frac{a}{b}";
        let classic = layout_math_with_font(source.into(), true, MathFontChoice::Classic).unwrap();
        let stix = layout_math_with_font(source.into(), true, MathFontChoice::Stix).unwrap();
        assert_eq!(classic.scene, layout_math(source.into(), true).unwrap());
        assert_eq!(classic.resolved_font, MathFontChoice::Classic);
        assert_eq!(stix.resolved_font, MathFontChoice::Stix);
        assert_ne!(classic.scene, stix.scene);
        assert_ne!(classic.render_revision, stix.render_revision);
        assert!(stix.scene.items.iter().any(|item| matches!(item, MathDrawItem::Rule { .. })));
        assert!(stix.scene.items.iter().any(|item| matches!(item, MathDrawItem::Path { commands, .. } if !commands.is_empty())));
        assert!(!stix.scene.items.iter().any(|item| matches!(item, MathDrawItem::Text { .. })));
        for source in [r"\frac{x}{y} + \text{中文}", r"\sqrt{x + \foo"] {
            let fallback = layout_math_with_font(source.into(), false, MathFontChoice::Stix).unwrap();
            let classic = layout_math_with_font(source.into(), false, MathFontChoice::Classic).unwrap();
            assert_eq!(fallback, classic);
        }
    }

    #[test]
    fn math_font_preference_ids_and_license_are_stable() {
        assert_eq!(math_font_choice_id(MathFontChoice::Classic), "katex_classic");
        assert_eq!(math_font_choice_id(MathFontChoice::Stix), "stix_two_math");
        assert_eq!(math_font_choice_from_id("stix_two_math".into()), MathFontChoice::Stix);
        assert_eq!(math_font_choice_from_id("future-font".into()), MathFontChoice::Classic);
        assert_eq!(math_font_choice_from_id("cambria_math".into()), MathFontChoice::Classic);
        assert_eq!(MathFontChoice::from(mathglyph::MathFontChoice::CambriaMath), MathFontChoice::Classic);
        assert_eq!(math_font_choice_from_id(String::new()), MathFontChoice::Classic);
        assert!(math_font_stix_license().contains("SIL OPEN FONT LICENSE"));
        assert!(math_font_stix_license().contains("STIX Fonts Project Authors"));
    }

    #[test]
    fn local_windows_font_is_not_serializable_over_ffi() {
        use mathglyph::MathFontChoice as CoreChoice;
        assert!(allows_vector_scene(CoreChoice::Classic));
        assert!(allows_vector_scene(CoreChoice::Stix));
        assert!(!allows_vector_scene(CoreChoice::CambriaMath));
        assert!(allows_vector_glyph_face("Math-Italic"));
        assert!(allows_vector_glyph_face(mathglyph::STIX_GLYPH_FACE));
        assert!(!allows_vector_glyph_face("CambriaMath-local-stale-invalid"));

        // On a Windows runner with usable local Cambria, exercise the actual
        // layout refusal. Other platforms can only produce a complete Classic
        // fallback for this request, which remains safe to serialize.
        let source = "x^2";
        let laid = mathglyph::layout_with_font(source, false, CoreChoice::CambriaMath).unwrap();
        if laid.font_choice() == CoreChoice::CambriaMath {
            assert!(serialize_scene(&laid).is_none());
        } else {
            assert_eq!(laid.font_choice(), CoreChoice::Classic);
            assert_eq!(serialize_scene(&laid), layout_math(source.into(), false));
        }
    }

    #[test]
    fn faults_point_at_the_source_in_utf16() {
        assert_eq!(math_faults("x^2".into(), false), []);
        let faults = math_faults("\\text{中😀} \\foo".into(), false);
        assert_eq!(faults, [MathFault { start: 11, end: 15, kind: MathFaultKind::UnknownCommand }]);
        let missing = math_faults("\\frac{a}{b ".into(), false);
        assert_eq!(missing, [MathFault { start: 9, end: 10, kind: MathFaultKind::UnclosedBrace }]);
    }
}
