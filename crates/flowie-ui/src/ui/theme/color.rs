//! Color tokens: the one list of named colors every theme answers for.
//!
//! A theme names only the colors it cares about; every other token is derived,
//! in the order listed below, from the ones before it. The list is layered:
//!
//! 1. **Primitives** (`bg`, `text`, `accent`, the palette hues): what a theme
//!    must pick to look like itself. Even these have defaults per appearance.
//! 2. **Semantic** tokens (surfaces, text tiers, lines, interaction states):
//!    how the primitives are used, derived as overlays of `text` on `bg` so a
//!    theme with new primitives gets coherent hover, border and selection
//!    colors for free.
//! 3. **Outline** tokens (bullets, guides, tags, dates, highlights): Flowie's
//!    own content, derived from the two layers above.
//!
//! Any token can be overridden by a theme file with a hex value (`#rrggbb`,
//! `#rrggbbaa`) or a reference to an earlier token, optionally faded
//! (`"text / 0.5"`). See `docs/dev/ui-framework.md`.

use std::collections::HashMap;
use std::fmt;

use gpui::{hsla, Hsla, Rgba};

/// Which layer a token belongs to (documentation, previews and validation).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenGroup {
    Primitive,
    Surface,
    Text,
    Line,
    State,
    Outline,
}

/// Declares the token struct, its name table and its derivation in one place, so a
/// token can't be added to one and forgotten in the others.
macro_rules! color_tokens {
    ($( $(#[doc = $doc:expr])* $group:ident $name:ident = |$c:ident, $dark:ident| $derive:expr; )*) => {
        /// Every color a theme provides. `Copy`, so render code reads it by value.
        #[derive(Clone, Copy, Debug, PartialEq)]
        pub struct Colors {
            $( $(#[doc = $doc])* pub $name: Hsla, )*
        }

        /// Every token, in derivation order, with its layer.
        pub const COLOR_TOKENS: &[(&str, TokenGroup)] = &[$((stringify!($name), TokenGroup::$group)),*];

        impl Colors {
            fn transparent() -> Self {
                Self { $($name: gpui::transparent_black(),)* }
            }

            /// A token by name (theme files, previews, tests).
            pub fn get(&self, name: &str) -> Option<Hsla> {
                match name {
                    $(stringify!($name) => Some(self.$name),)*
                    _ => None,
                }
            }

            /// Resolve every token: an override wins, otherwise the token's derivation runs
            /// against the tokens resolved before it.
            pub fn derive(dark: bool, overrides: &ColorOverrides) -> Self {
                let mut colors = Self::transparent();
                $(
                    colors.$name = match overrides.get(stringify!($name)) {
                        Some(value) => value.resolve(&colors),
                        None => {
                            #[allow(unused_variables)]
                            let ($c, $dark) = (&colors, dark);
                            $derive
                        }
                    };
                )*
                colors
            }
        }
    };
}

pub fn hex(rgb: u32) -> Hsla {
    gpui::rgb(rgb).into()
}

pub fn black(a: f32) -> Hsla {
    hsla(0., 0., 0., a)
}

pub fn white(a: f32) -> Hsla {
    hsla(0., 0., 1., a)
}

/// `fg` painted over `base`, flattened to an opaque color.
pub fn over(base: Hsla, fg: Hsla) -> Hsla {
    base.blend(fg)
}

color_tokens! {
    // ── Primitives ─────────────────────────────────────────────────────────
    /// Window and page background.
    Primitive bg = |c, dark| if dark { hex(0x1e1e1e) } else { hex(0xffffff) };
    /// Primary text and icons.
    Primitive text = |c, dark| if dark { white(216. / 255.) } else { black(216. / 255.) };
    /// Brand color: primary buttons, focus, links, caret, selection.
    Primitive accent = |c, dark| if dark { hex(0x0a84ff) } else { hex(0x007aff) };
    /// Text and icons drawn on an accent (or danger) fill.
    Primitive on_accent = |c, dark| white(1.);
    /// Warm accent: dates, stars.
    Primitive warm = |c, dark| if dark { hex(0xebb280) } else { hex(0x94491e) };
    /// The seven markup colors (`{red}…{/}`), also used for status.
    Primitive red = |c, dark| if dark { hex(0xff453a) } else { hex(0xff3b30) };
    Primitive orange = |c, dark| if dark { hex(0xff9f0a) } else { hex(0xdc6f00) };
    Primitive yellow = |c, dark| if dark { hex(0xffd60a) } else { hex(0xc28f00) };
    Primitive green = |c, dark| if dark { hex(0x30d158) } else { hex(0x248a3d) };
    Primitive blue = |c, dark| if dark { hex(0x0a84ff) } else { hex(0x007aff) };
    Primitive purple = |c, dark| if dark { hex(0xbf5af2) } else { hex(0xaf52de) };
    Primitive gray = |c, dark| if dark { hex(0x98989d) } else { hex(0x8e8e93) };

    // ── Surfaces ───────────────────────────────────────────────────────────
    /// Floating panels: menus, popovers, sheets, toasts.
    Surface elevated = |c, dark| c.bg;
    /// Inset fields (search), key caps and cards.
    Surface input_bg = |c, dark| over(c.bg, c.text.opacity(if dark { 0.04 } else { 0.035 }));
    /// Sidebar surface, slightly recessed relative to `bg`.
    Surface sidebar_bg = |c, _dark| c.input_bg;
    /// Code spans, code blocks and status chips.
    Surface code_bg = |c, dark| over(c.bg, c.text.opacity(0.06));
    /// Track of segmented controls.
    Surface control_fill = |c, dark| over(c.bg, c.text.opacity(0.13));
    /// The selected segment of a segmented control and the fill of push buttons.
    Surface control_selected = |c, dark| if dark { over(c.bg, c.text.opacity(0.32)) } else { c.bg };
    /// Dims the window behind a sheet.
    Surface scrim = |c, dark| black(if dark { 0.4 } else { 0.18 });

    // ── Text tiers ─────────────────────────────────────────────────────────
    /// Secondary text: hints, labels, inactive icons.
    Text muted = |c, dark| c.text.opacity(if dark { 0.65 } else { 0.59 });
    /// Tertiary text: placeholders, disabled controls, completed items.
    Text faint = |c, dark| c.text.opacity(0.3);
    Text link = |c, dark| c.accent;
    Text caret = |c, dark| c.accent;
    /// List markers (`1.`, `-`) and markup punctuation.
    Text marker = |c, dark| c.faint;
    Text danger = |c, dark| c.red;

    // ── Lines ──────────────────────────────────────────────────────────────
    Line border = |c, dark| c.text.opacity(if dark { 0.15 } else { 0.14 });
    Line divider = |c, dark| c.text.opacity(0.115);

    // ── Interaction states ─────────────────────────────────────────────────
    State hover = |c, dark| c.text.opacity(0.08);
    State pressed = |c, dark| c.text.opacity(0.14);
    /// Selected text.
    State selection = |c, dark| c.accent.opacity(if dark { 0.45 } else { 0.3 });
    /// Selected rows and list items.
    State row_selected = |c, dark| c.accent.opacity(if dark { 0.25 } else { 0.12 });
    /// Full-width gentle wash behind the bullet currently being edited.
    State editing_bg = |c, dark| c.text.opacity(if dark { 0.05 } else { 0.04 });
    /// Keyboard focus ring around fields.
    State focus = |c, dark| c.accent.opacity(0.35);

    // ── Outline content ────────────────────────────────────────────────────
    Outline bullet = |c, dark| c.text.opacity(if dark { 0.82 } else { 0.73 });
    /// The ring around a folded bullet, and bullet hover.
    Outline bullet_ring = |c, dark| c.text.opacity(0.13);
    /// Indent guides.
    Outline guide = |c, dark| c.text.opacity(if dark { 0.095 } else { 0.08 });
    Outline tag = |c, dark| c.muted;
    Outline tag_bg = |c, dark| c.text.opacity(if dark { 0.095 } else { 0.07 });
    Outline link_bg = |c, dark| c.link.opacity(if dark { 0.15 } else { 0.11 });
    Outline mention = |c, _dark| c.link;
    Outline mention_bg = |c, dark| c.mention.opacity(if dark { 0.15 } else { 0.11 });
    Outline quote_bar = |c, dark| c.text.opacity(if dark { 0.24 } else { 0.18 });
    Outline date = |c, _dark| c.warm;
    Outline date_bg = |c, dark| over(c.bg, c.date.opacity(if dark { 0.14 } else { 0.10 }));
    Outline date_overdue_bg = |c, dark| over(c.bg, c.danger.opacity(if dark { 0.14 } else { 0.10 }));
    Outline star = |c, dark| if dark { c.yellow } else { hex(0xf4b400) };
    /// Highlighted text (`==mark==`).
    Outline mark = |c, dark| if dark { hsla(50. / 360., 0.9, 0.5, 0.35) } else { hsla(50. / 360., 1.0, 0.6, 0.45) };
    /// Search matches.
    Outline search_hit = |c, dark| if dark { hsla(48. / 360., 0.9, 0.5, 0.35) } else { hsla(48. / 360., 1.0, 0.55, 0.45) };
}

/// WCAG 2.x relative luminance (0 = black, 1 = white).
pub(crate) fn relative_luminance(color: Hsla) -> f32 {
    let c = Rgba::from(color);
    let lin = |v: f32| if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
    0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
}

/// WCAG 2.x contrast ratio of `fg` composited onto opaque `bg`.
pub(crate) fn contrast_ratio(fg: Hsla, bg: Hsla) -> f32 {
    let (a, b) = (relative_luminance(over(bg, fg)), relative_luminance(bg));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

impl Colors {
    /// Text colors for `{red}…{/}` etc., in `markup::COLORS` order.
    pub fn palette(&self) -> [Hsla; 7] {
        [self.red, self.orange, self.yellow, self.green, self.blue, self.purple, self.gray]
    }

    /// Point the accent-derived tokens at a new accent (the user's accent setting), unless
    /// the theme pinned them itself.
    pub(crate) fn retint(&mut self, accent: Hsla, dark: bool, pinned: &ColorOverrides) {
        self.accent = accent;
        let derived = |name: &str| !pinned.contains(name);
        if derived("on_accent") {
            self.on_accent = if relative_luminance(accent) > 0.42 { black(0.88) } else { white(1.0) };
        }
        if derived("link") {
            self.link = accent;
        }
        if derived("link_bg") {
            self.link_bg = self.link.opacity(if dark { 0.15 } else { 0.11 });
        }
        if derived("mention") {
            self.mention = self.link;
        }
        if derived("mention_bg") {
            self.mention_bg = self.mention.opacity(if dark { 0.15 } else { 0.11 });
        }
        if derived("caret") {
            self.caret = accent;
        }
        if derived("selection") {
            self.selection = accent.opacity(if dark { 0.45 } else { 0.3 });
        }
        if derived("row_selected") {
            self.row_selected = accent.opacity(if dark { 0.25 } else { 0.12 });
        }
        if derived("focus") {
            self.focus = accent.opacity(0.35);
        }
    }
}

/// A color as a theme file writes it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ColorValue {
    /// `#rrggbb` or `#rrggbbaa`.
    Literal(Hsla),
    /// Another token, optionally faded: `"text"`, `"text / 0.5"`.
    Ref { token: &'static str, alpha: f32 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ColorError {
    UnknownToken(String),
    BadHex(String),
    BadAlpha(String),
}

impl fmt::Display for ColorError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ColorError::UnknownToken(t) => write!(f, "unknown color token `{t}`"),
            ColorError::BadHex(v) => write!(f, "`{v}` is not a #rrggbb or #rrggbbaa color"),
            ColorError::BadAlpha(v) => write!(f, "`{v}` is not an opacity between 0 and 1"),
        }
    }
}

pub(crate) fn token_name(name: &str) -> Option<&'static str> {
    COLOR_TOKENS.iter().find(|(n, _)| *n == name).map(|(n, _)| *n)
}

impl ColorValue {
    pub fn parse(raw: &str) -> Result<ColorValue, ColorError> {
        let raw = raw.trim();
        if let Some(digits) = raw.strip_prefix('#') {
            return parse_hex(digits).map(ColorValue::Literal).ok_or_else(|| ColorError::BadHex(raw.to_string()));
        }
        let (name, alpha) = match raw.split_once('/') {
            Some((name, alpha)) => {
                let a: f32 = alpha.trim().parse().map_err(|_| ColorError::BadAlpha(alpha.trim().to_string()))?;
                if !(0.0..=1.0).contains(&a) {
                    return Err(ColorError::BadAlpha(alpha.trim().to_string()));
                }
                (name.trim(), a)
            }
            None => (raw, 1.0),
        };
        let token = token_name(name).ok_or_else(|| ColorError::UnknownToken(name.to_string()))?;
        Ok(ColorValue::Ref { token, alpha })
    }

    /// The color, reading references from the tokens resolved so far. A reference to a
    /// token later in the list reads it before it is resolved (transparent): theme files
    /// should refer back, never forward.
    fn resolve(&self, so_far: &Colors) -> Hsla {
        match *self {
            ColorValue::Literal(c) => c,
            ColorValue::Ref { token, alpha } => so_far.get(token).unwrap_or_default().opacity(alpha),
        }
    }
}

fn parse_hex(digits: &str) -> Option<Hsla> {
    if !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&digits[i..i + 2], 16).ok().map(|b| b as f32 / 255.);
    let (r, g, b, a) = match digits.len() {
        6 => (byte(0)?, byte(2)?, byte(4)?, 1.0),
        8 => (byte(0)?, byte(2)?, byte(4)?, byte(6)?),
        _ => return None,
    };
    Some(Rgba { r, g, b, a }.into())
}

/// The colors a theme names, keyed by token. Later layers (a theme over the one it
/// extends, the user's accent) are merged in with `extend`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ColorOverrides(HashMap<&'static str, ColorValue>);

impl ColorOverrides {
    pub fn get(&self, token: &str) -> Option<&ColorValue> {
        self.0.get(token)
    }

    pub fn contains(&self, token: &str) -> bool {
        self.0.contains_key(token)
    }

    pub fn set(&mut self, token: &'static str, value: ColorValue) {
        self.0.insert(token, value);
    }

    pub fn extend(&mut self, other: &ColorOverrides) {
        self.0.extend(other.0.iter().map(|(k, v)| (*k, *v)));
    }

    /// Parse a theme file's `colors` table, collecting every bad entry rather than
    /// stopping at the first.
    pub fn parse<'a>(entries: impl IntoIterator<Item = (&'a str, &'a str)>) -> (ColorOverrides, Vec<String>) {
        let mut out = ColorOverrides::default();
        let mut errors = Vec::new();
        for (key, raw) in entries {
            let Some(token) = token_name(key) else {
                errors.push(ColorError::UnknownToken(key.to_string()).to_string());
                continue;
            };
            match ColorValue::parse(raw) {
                Ok(value) => out.set(token, value),
                Err(e) => errors.push(format!("{key}: {e}")),
            }
        }
        (out, errors)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_and_references_parse() {
        assert_eq!(ColorValue::parse("#ffffff"), Ok(ColorValue::Literal(white(1.))));
        let ColorValue::Literal(c) = ColorValue::parse("#00000080").unwrap() else { panic!() };
        assert!((c.a - 128. / 255.).abs() < 1e-3);
        assert_eq!(ColorValue::parse("text / 0.5"), Ok(ColorValue::Ref { token: "text", alpha: 0.5 }));
        assert_eq!(ColorValue::parse(" accent "), Ok(ColorValue::Ref { token: "accent", alpha: 1.0 }));
        assert!(matches!(ColorValue::parse("#fff"), Err(ColorError::BadHex(_))));
        assert!(matches!(ColorValue::parse("#gggggg"), Err(ColorError::BadHex(_))));
        assert!(matches!(ColorValue::parse("nope"), Err(ColorError::UnknownToken(_))));
        assert!(matches!(ColorValue::parse("text / 2"), Err(ColorError::BadAlpha(_))));
    }

    #[test]
    fn overrides_flow_into_derived_tokens() {
        let (ov, errors) = ColorOverrides::parse([("bg", "#101010"), ("text", "#eeeeee"), ("accent", "#ff0000")]);
        assert!(errors.is_empty());
        let c = Colors::derive(true, &ov);
        assert_eq!(c.bg, hex(0x101010));
        // Derived from the overridden primitives, not the defaults.
        assert_eq!(c.link, hex(0xff0000));
        assert_eq!(c.hover, hex(0xeeeeee).opacity(0.08));
        assert_eq!(c.elevated, c.bg);
    }

    #[test]
    fn references_read_earlier_tokens() {
        let (ov, _) = ColorOverrides::parse([("text", "#123456"), ("muted", "text / 0.5")]);
        let c = Colors::derive(false, &ov);
        assert_eq!(c.muted, hex(0x123456).opacity(0.5));
        // `tag` derives from `muted`, so it follows the override.
        assert_eq!(c.tag, c.muted);
    }

    #[test]
    fn bad_entries_are_reported_not_fatal() {
        let (ov, errors) = ColorOverrides::parse([("bg", "#000000"), ("bgg", "#000000"), ("text", "#12")]);
        assert_eq!(errors.len(), 2);
        assert!(ov.contains("bg"));
    }

    #[test]
    fn every_token_is_opaque_or_deliberately_translucent() {
        for dark in [false, true] {
            let c = Colors::derive(dark, &ColorOverrides::default());
            for (name, _) in COLOR_TOKENS {
                let v = c.get(name).unwrap();
                assert!(v.a > 0., "{name} resolved to transparent (dark: {dark})");
            }
        }
    }

    #[test]
    fn retint_keeps_pinned_tokens() {
        let (pinned, _) = ColorOverrides::parse([("link", "#00ff00")]);
        let mut c = Colors::derive(false, &pinned);
        c.retint(hex(0xff0000), false, &pinned);
        assert_eq!(c.accent, hex(0xff0000));
        assert_eq!(c.caret, hex(0xff0000));
        assert_eq!(c.link, hex(0x00ff00));
    }

    #[test]
    fn retint_adapts_on_accent_luminance_unless_pinned() {
        let empty = ColorOverrides::default();
        let mut c = Colors::derive(false, &empty);
        c.retint(hex(0xffd60a), false, &empty);
        assert_eq!(c.on_accent, black(0.88));
        c.retint(hex(0x007aff), false, &empty);
        assert_eq!(c.on_accent, white(1.0));

        let (pinned, _) = ColorOverrides::parse([("on_accent", "#123456")]);
        let mut c = Colors::derive(false, &pinned);
        c.retint(hex(0xffd60a), false, &pinned);
        assert_eq!(c.on_accent, hex(0x123456));
    }
}
