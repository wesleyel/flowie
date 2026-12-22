//! Shared semantic colours. Navigation sits a single step behind the reading surface.
use crate::Prefs;
use rune::{Color, El, TextStyle};
include!(concat!(env!("OUT_DIR"), "/icons.rs"));

pub(crate) fn icon(name: &str, size: f32, ink: Color) -> El {
    rune::icon(glyph(name), size).color(ink)
}

pub(crate) const ACCENTS: [u32; 5] = [0x2964ce, 0x316f58, 0x7852b8, 0xc14e67, 0xad5c23];
pub(crate) const CONTROL_RADIUS: f32 = 5.;
pub(crate) const MENU_RADIUS: f32 = 8.;
pub(crate) const DIALOG_RADIUS: f32 = 11.;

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
        let dark = p.is_dark();
        let colors = if dark { [0x8db9ff, 0x98d8b5, 0xc7adff, 0xffa5bf, 0xfeb983] } else { ACCENTS };
        let accent = c(colors[p.accent.min(4)]);
        let tone = |light, night| c(if dark { night } else { light });
        Self {
            rail: tone(0xf0ede6, 0x21242b),
            paper: tone(0xf8f6f1, 0x181a1f),
            text: tone(0x1f2328, 0xe6e4df),
            muted: tone(0x595e64, 0xb1b5be),
            faint: tone(0x71767d, 0x9aa0aa),
            line: tone(0xe5e4e0, 0x35383f),
            hover: tone(0xe9e7e1, 0x2d3038),
            selected: tone(0xe0dfdb, 0x383c46),
            danger: tone(0xb83140, 0xff9195),
            success: tone(0x0d8168, 0x6bdabe),
            accent,
            tint: accent.alpha(if dark { 0.17 } else { 0.09 }),
            dark,
        }
    }

    pub(crate) fn floating(self, base: El, dialog: bool) -> El {
        let (radius, offset, blur) = if dialog { (DIALOG_RADIUS, 6., 24.) } else { (MENU_RADIUS, 4., 16.) };
        base.radius(radius).fill(self.paper).border(1., self.line).shadow(
            offset,
            blur,
            Color::BLACK.alpha(if self.dark { 0.32 } else { 0.11 }),
        )
    }

    pub(crate) fn scrim(self) -> Color {
        Color::BLACK.alpha(if self.dark { 0.36 } else { 0.12 })
    }
}

pub(crate) fn font(size: f32, weight: f32) -> TextStyle {
    TextStyle::new(size, weight).lh((size * 1.5).round())
}
