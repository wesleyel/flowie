//! Font families and the type scale.
//!
//! Two base sizes drive every size in the app: the **interface** size (controls,
//! menus, settings; 13px by default) and the **content** size (the outline;
//! 15px by default). Every other size is a fixed ratio of one of them, so a
//! user who picks 15px for the interface gets a coherent 15px interface, not
//! 15px labels next to 13px buttons.

use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};

use gpui::{px, App, Pixels};

use crate::platform::{Os, MONO_FONT, OS};

/// GPUI's name for the platform UI font (San Francisco, Segoe UI, …).
pub const SYSTEM_UI_FONT: &str = ".SystemUIFont";

pub const DEFAULT_UI_SIZE: f32 = 13.;
pub const DEFAULT_CONTENT_SIZE: f32 = 15.;
/// The sizes the settings offer; config values outside them are clamped.
pub const UI_SIZES: std::ops::RangeInclusive<u8> = 11..=18;
pub const CONTENT_SIZES: std::ops::RangeInclusive<u8> = 12..=24;

/// A font family name with a `'static` lifetime, so `Theme` stays `Copy`.
///
/// Family names come from a small set (the platform defaults plus the few fonts a
/// user picks), so each distinct name is leaked once and reused.
pub fn intern(name: &str) -> &'static str {
    static NAMES: OnceLock<Mutex<HashSet<&'static str>>> = OnceLock::new();
    let mut names = NAMES.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    if let Some(found) = names.get(name) {
        return found;
    }
    let leaked: &'static str = Box::leak(name.to_string().into_boxed_str());
    names.insert(leaked);
    leaked
}

/// The font roles. Each is a family name GPUI can resolve.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fonts {
    /// Interface: controls, menus, settings, headers.
    pub ui: &'static str,
    /// Outline body text and notes.
    pub content: &'static str,
    /// Page titles and outline headings; the content font unless a theme or the user picks one.
    pub heading: &'static str,
    /// Code spans and blocks, ids, key caps.
    pub mono: &'static str,
}

impl Fonts {
    /// Only fonts the machine already has: its own interface font for all text, and its
    /// monospace font for code.
    pub fn system() -> Fonts {
        let (ui, mono) = LINUX_FONTS.get().copied().unwrap_or((SYSTEM_UI_FONT, MONO_FONT));
        Fonts { ui, content: ui, heading: ui, mono }
    }

    /// Settle on Linux's fonts by what is installed. GPUI finds a family there by its exact
    /// name, so the system alias and generic names like `monospace` match nothing and end up
    /// as one regular face: no bold, and code that isn't monospaced.
    pub(super) fn find_installed(cx: &App) {
        if OS == Os::Linux {
            LINUX_FONTS.get_or_init(|| linux_fonts(&cx.text_system().all_font_names()));
        }
    }

    /// `name` for a role, or the role's default when `name` is empty. Headings follow the
    /// content font, so call [`Fonts::with_heading`] last.
    pub fn with(self, ui: &str, content: &str, mono: &str) -> Fonts {
        let pick = |name: &str, default: &'static str| if name.trim().is_empty() { default } else { intern(name.trim()) };
        Fonts {
            ui: pick(ui, self.ui),
            content: pick(content, self.content),
            heading: pick(content, self.content),
            mono: pick(mono, self.mono),
        }
    }

    /// Override `heading`, keeping the current one when `heading` is empty.
    pub fn with_heading(mut self, heading: &str) -> Fonts {
        if !heading.trim().is_empty() {
            self.heading = intern(heading.trim());
        }
        self
    }
}

static LINUX_FONTS: OnceLock<(&'static str, &'static str)> = OnceLock::new();

/// The interface and monospace fonts for a Linux desktop with `installed` families: those the
/// big distributions ship, their own ones first.
fn linux_fonts(installed: &[String]) -> (&'static str, &'static str) {
    const UI: &[&str] = &["Ubuntu Sans", "Ubuntu", "Adwaita Sans", "Cantarell", "Noto Sans", "DejaVu Sans", "Liberation Sans"];
    const MONO: &[&str] = &["Ubuntu Sans Mono", "Adwaita Mono", "Noto Sans Mono", "DejaVu Sans Mono", "Liberation Mono", "Ubuntu Mono"];
    let first = |known: &[&'static str], default| known.iter().copied().find(|k| installed.iter().any(|n| n == k)).unwrap_or(default);
    (first(UI, SYSTEM_UI_FONT), first(MONO, MONO_FONT))
}

/// Interface text sizes, from small print to page headings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FontSizes {
    /// Badges, swatch labels, key caps (11 at 13).
    pub xs: Pixels,
    /// Hints and secondary lines (12 at 13).
    pub caption: Pixels,
    /// Dense list rows (12.5 at 13).
    pub sub: Pixels,
    /// Controls and body copy (the base size).
    pub body: Pixels,
    /// Dialog messages (15 at 13).
    pub heading: Pixels,
    /// Settings and sheet titles (16 at 13).
    pub title: Pixels,
    /// Large titles such as About's (22 at 13).
    pub display: Pixels,
}

impl FontSizes {
    pub fn from_base(base: f32) -> FontSizes {
        let s = |at13: f32| px((at13 * base / DEFAULT_UI_SIZE * 2.).round() / 2.);
        FontSizes { xs: s(11.), caption: s(12.), sub: s(12.5), body: px(base), heading: s(15.), title: s(16.), display: s(22.) }
    }
}

/// A text size with the line box it sits in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextMetric {
    pub size: f32,
    pub line_height: f32,
    /// Space above the line in an outline row.
    pub top_pad: f32,
}

/// Outline text metrics, all scaled from the content size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContentMetrics {
    /// `content size / 15`: also scales outline bullets and their marker column.
    pub scale: f32,
    pub body: TextMetric,
    pub note: TextMetric,
    pub h1: TextMetric,
    pub h2: TextMetric,
    pub h3: TextMetric,
    pub code: TextMetric,
    /// The zoomed node's title above the outline.
    pub title: TextMetric,
}

impl ContentMetrics {
    pub fn from_base(base: f32) -> ContentMetrics {
        let k = base / DEFAULT_CONTENT_SIZE;
        // Sizes keep half-pixel steps; line heights and pads land on whole pixels so
        // rows stay crisp and the height map stays exact.
        let m = |size: f32, line: f32, top: f32| TextMetric {
            size: (size * k * 2.).round() / 2.,
            line_height: (line * k).round(),
            top_pad: (top * k).round(),
        };
        ContentMetrics {
            scale: k,
            body: m(15., 24., 3.),
            note: m(13., 20., 0.),
            h1: m(22., 32., 8.),
            h2: m(18.5, 28., 6.),
            h3: m(16.5, 26., 4.),
            code: m(13., 21., 3.),
            title: m(26., 34., 0.),
        }
    }

    /// A length in the outline (marker column, bullet, or checkbox) scaled with the content size.
    pub fn len(&self, at_default: f32) -> f32 {
        (at_default * self.scale).round()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_reproduce_the_original_scale() {
        let ui = FontSizes::from_base(DEFAULT_UI_SIZE);
        assert_eq!((ui.xs, ui.caption, ui.sub, ui.body, ui.title), (px(11.), px(12.), px(12.5), px(13.), px(16.)));
        let c = ContentMetrics::from_base(DEFAULT_CONTENT_SIZE);
        assert_eq!((c.body.size, c.body.line_height, c.body.top_pad), (15., 24., 3.));
        assert_eq!((c.h2.size, c.h2.line_height), (18.5, 28.));
        assert_eq!(c.len(24.), 24.);
    }

    #[test]
    fn sizes_scale_together() {
        let big = ContentMetrics::from_base(20.);
        assert!(big.h1.size > big.h2.size && big.h2.size > big.h3.size && big.h3.size > big.body.size);
        assert_eq!(big.body.line_height, 32.);
        let small = FontSizes::from_base(11.);
        assert!(small.xs < small.caption && small.caption < small.body && small.body < small.title);
    }

    #[test]
    fn headings_follow_the_content_font_until_one_is_picked() {
        let body = Fonts::system().with("New UI", "Body", "Code");
        assert_eq!(body.with_heading("  ").heading, "Body");
        let picked = body.with_heading("  Paper Serif  ");
        assert_eq!((picked.heading, picked.content), ("Paper Serif", "Body"));
    }

    #[test]
    fn linux_uses_fonts_that_are_installed() {
        let names = |list: &[&str]| list.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        assert_eq!(linux_fonts(&names(&["DejaVu Sans", "Cantarell", "DejaVu Sans Mono"])), ("Cantarell", "DejaVu Sans Mono"));
        assert_eq!(linux_fonts(&[]), (SYSTEM_UI_FONT, MONO_FONT));
    }

    #[test]
    fn interning_reuses_one_allocation() {
        let a = intern("Some Font");
        let b = intern(&String::from("Some Font"));
        assert!(std::ptr::eq(a, b));
        let f = Fonts::system().with("", " Serif ", "");
        assert_eq!(f.ui, Fonts::system().ui);
        assert_eq!(f.content, "Serif");
    }
}
