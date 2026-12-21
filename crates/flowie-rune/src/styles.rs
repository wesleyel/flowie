//! Shared semantic colours. Navigation sits a single step behind the reading surface.
use crate::Prefs;
use rune::{Color, El, TextStyle};
include!(concat!(env!("OUT_DIR"), "/icons.rs"));

pub(crate) fn icon(name: &str, size: f32, ink: Color) -> El {
    rune::icon(glyph(name), size).color(ink)
}

pub(crate) const ACCENTS: [u32; 5] = [0x2964ce, 0x316f58, 0x7852b8, 0xc14e67, 0xad5c23];

#[derive(Copy, Clone)]
pub(crate) struct Palette {
    pub rail: Color,
    pub paper: Color,
    pub text: Color,
    pub muted: Color,
    pub faint: Color,
    pub line: Color,
    pub hover: Color,
    pub selected: Color,
    pub accent: Color,
    pub tint: Color,
    pub danger: Color,
    pub success: Color,
    pub dark: bool,
}

impl Palette {
    pub fn new(p: &Prefs) -> Self {
        let c = Color::srgb;
        let dark = p.dark;
        let colors = if dark { [0x8db9ff, 0x98d8b5, 0xc7adff, 0xffa5bf, 0xfeb983] } else { ACCENTS };
        let accent = c(colors[p.accent.min(4)]);
        let tone = |light, night| c(if dark { night } else { light });
        Self {
            rail: tone(0xf4f5ef, 0x1b201f),
            paper: tone(0xfffefa, 0x222826),
            text: tone(0x242e29, 0xf2f1e9),
            muted: tone(0x59645e, 0xb7c2bb),
            faint: tone(0x737e76, 0x94a49b),
            line: tone(0xe3e6dd, 0x38413d),
            hover: tone(0xecefe8, 0x2e3833),
            selected: tone(0xdfe6dd, 0x384840),
            danger: tone(0xb83140, 0xff9195),
            success: tone(0x0d8168, 0x6bdabe),
            accent,
            tint: accent.alpha(if dark { 0.17 } else { 0.09 }),
            dark,
        }
    }
}

pub(crate) fn font(size: f32, weight: f32) -> TextStyle {
    TextStyle::new(size, weight).lh((size * 1.5).round())
}
