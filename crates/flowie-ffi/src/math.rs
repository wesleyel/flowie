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

/// Parse and lay out LaTeX `source` (without `$` delimiters), repairing incomplete or malformed
/// fragments in red (`#dc2626`) and returning `None` only when hard parser resource limits fail.
#[uniffi::export]
pub fn layout_math(source: String, display: bool) -> Option<MathScene> {
    let laid = mathglyph::layout_tolerant(&source, display, MATH_ERROR_COLOR).ok()?.layout;
    let mut items = Vec::with_capacity(laid.items().len());
    for item in laid.items() {
        match item {
            DisplayItem::GlyphPath { x, y, scale, font, char_code, color } => {
                if let Some(cmds) = mathglyph::katex_glyph_outline(font, *char_code) {
                    items.push(MathDrawItem::Path {
                        commands: transform_cmds(&cmds, *x, *y, *scale),
                        fill: true,
                        color: math_color(color),
                    });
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
    fn faults_point_at_the_source_in_utf16() {
        assert_eq!(math_faults("x^2".into(), false), []);
        let faults = math_faults("\\text{中😀} \\foo".into(), false);
        assert_eq!(faults, [MathFault { start: 11, end: 15, kind: MathFaultKind::UnknownCommand }]);
        let missing = math_faults("\\frac{a}{b ".into(), false);
        assert_eq!(missing, [MathFault { start: 9, end: 10, kind: MathFaultKind::UnclosedBrace }]);
    }
}
