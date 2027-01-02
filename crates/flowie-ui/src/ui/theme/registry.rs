//! Theme files, the built-in themes and the registry that resolves a user's
//! choices into a `Theme`.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use gpui::{px, App, Global, Hsla};
use serde::{Deserialize, Serialize};

use super::color::{hex, ColorOverrides, Colors, COLOR_TOKENS};
use super::metrics::{ControlMetrics, Radii, DEFAULT_CONTENT_GUTTER, DEFAULT_CONTENT_WIDTH};
use super::typography::{intern, ContentMetrics, FontSizes, Fonts, CONTENT_SIZES, DEFAULT_CONTENT_SIZE, DEFAULT_UI_SIZE, UI_SIZES};
use super::Theme;

/// Light or dark: decides the defaults a theme file's missing tokens derive from, and
/// which slot (light theme / dark theme) the theme is offered in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Appearance {
    Light,
    Dark,
}

/// A theme file (`themes/*.json`, or an entry of `themes` in settings.json).
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ThemeSpec {
    pub id: String,
    #[serde(default)]
    pub name: String,
    /// Required unless `extends` names a theme to inherit it from.
    #[serde(default)]
    pub appearance: Option<Appearance>,
    /// Another theme's id: its colors, radii and fonts apply first.
    #[serde(default)]
    pub extends: Option<String>,
    /// Marked as a low-glare / eye-care theme.
    #[serde(default)]
    pub eye_care: bool,
    /// Token name → `#rrggbb`, `#rrggbbaa`, `token` or `token / alpha`.
    #[serde(default)]
    pub colors: BTreeMap<String, String>,
    #[serde(default)]
    pub radius: RadiusSpec,
    #[serde(default)]
    pub fonts: FontSpec,
    /// Optional default reading-column width (`ContentWidth::Medium`), in logical px.
    #[serde(default)]
    pub content_width: Option<f32>,
    /// Optional minimum desktop side gutter on each side of the reading column, in logical px at 13px UI.
    #[serde(default)]
    pub content_gutter: Option<f32>,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct RadiusSpec {
    pub sm: Option<f32>,
    pub md: Option<f32>,
    pub lg: Option<f32>,
    pub xl: Option<f32>,
}

/// Fonts a theme suggests; the user's own font settings win over them.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct FontSpec {
    #[serde(default)]
    pub ui: String,
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub heading: String,
    #[serde(default)]
    pub mono: String,
}

/// A parsed theme, ready to resolve.
#[derive(Clone, Debug)]
pub struct ThemeEntry {
    pub id: &'static str,
    pub name: &'static str,
    pub dark: bool,
    pub builtin: bool,
    pub eye_care: bool,
    overrides: ColorOverrides,
    radius: Radii,
    fonts: FontSpec,
    content_width: f32,
    content_gutter: f32,
    /// A few colors for theme pickers, resolved with the theme's own accent.
    pub swatch: ThemeSwatch,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThemeSwatch {
    pub bg: Hsla,
    pub elevated: Hsla,
    pub text: Hsla,
    pub muted: Hsla,
    pub accent: Hsla,
    pub border: Hsla,
}

/// Catppuccin, Gruvbox, Rosé Pine, Everforest and Tokyo Night use their projects'
/// published palettes (MIT; see `themes/LICENSE-themes`). The high-contrast pair
/// keeps every text color at WCAG AAA contrast (7:1) against its background.
const BUILTIN: &[&str] = &[
    include_str!("../../../themes/flowie-light.json"),
    include_str!("../../../themes/celadon-light.json"),
    include_str!("../../../themes/daylight.json"),
    include_str!("../../../themes/gruvbox-light.json"),
    include_str!("../../../themes/rose-pine-dawn.json"),
    include_str!("../../../themes/high-contrast-light.json"),
    include_str!("../../../themes/flowie-dark.json"),
    include_str!("../../../themes/amber-night.json"),
    include_str!("../../../themes/everforest-dark.json"),
    include_str!("../../../themes/catppuccin-mocha.json"),
    include_str!("../../../themes/tokyonight.json"),
    include_str!("../../../themes/high-contrast-dark.json"),
];

pub const DEFAULT_LIGHT: &str = "flowie-light";
pub const DEFAULT_DARK: &str = "flowie-dark";

/// Accent choices, the macOS accent colors: (name, light hex, dark hex). An empty
/// accent setting keeps the theme's own accent.
pub const ACCENTS: [(&str, u32, u32); 6] = [
    ("Blue", 0x007aff, 0x0a84ff),
    ("Purple", 0xaf52de, 0xbf5af2),
    ("Green", 0x34c759, 0x30d158),
    ("Orange", 0xff9500, 0xff9f0a),
    ("Pink", 0xff2d55, 0xff375f),
    ("Graphite", 0x8e8e93, 0x98989d),
];

/// Everything the user chose that shapes the theme, as plain data (the config layer
/// fills it in).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ThemeOptions<'a> {
    /// Theme id; empty or unknown falls back to the default for `dark`.
    pub theme: &'a str,
    /// The window's (or forced) appearance, used only for that fallback.
    pub dark: bool,
    /// An `ACCENTS` name; empty keeps the theme's accent.
    pub accent: &'a str,
    pub ui_font: &'a str,
    pub content_font: &'a str,
    /// Empty follows the theme's heading font, then the content font.
    pub heading_font: &'a str,
    pub mono_font: &'a str,
    /// Interface and content sizes in px; 0 means the default.
    pub ui_size: u8,
    pub content_size: u8,
    pub math_font: mathglyph::MathFontChoice,
}

/// The themes on offer: the built-ins plus the user's own.
#[derive(Clone, Debug)]
pub struct ThemeRegistry {
    themes: Vec<ThemeEntry>,
    /// Problems found in user themes (shown in Settings).
    pub errors: Vec<String>,
}

struct GlobalRegistry(ThemeRegistry);
impl Global for GlobalRegistry {}

impl ThemeRegistry {
    /// The built-in themes only.
    pub fn builtin() -> &'static ThemeRegistry {
        static REG: OnceLock<ThemeRegistry> = OnceLock::new();
        REG.get_or_init(|| {
            let mut reg = ThemeRegistry { themes: Vec::new(), errors: Vec::new() };
            for raw in BUILTIN {
                let spec: ThemeSpec = serde_json::from_str(raw).expect("built-in theme parses");
                reg.add(spec, true);
            }
            debug_assert!(reg.errors.is_empty(), "built-in theme errors: {:?}", reg.errors);
            reg
        })
    }

    /// The built-ins plus user themes from settings.json; invalid entries are skipped
    /// and reported in `errors`.
    pub fn with_custom(custom: &[serde_json::Value]) -> ThemeRegistry {
        let mut reg = Self::builtin().clone();
        for value in custom {
            match serde_json::from_value::<ThemeSpec>(value.clone()) {
                Ok(spec) => reg.add(spec, false),
                Err(e) => reg.errors.push(format!("theme: {e}")),
            }
        }
        reg
    }

    pub fn install(self, cx: &mut App) {
        Fonts::find_installed(cx);
        cx.set_global(GlobalRegistry(self));
    }

    /// The installed registry, or the built-ins before one is installed.
    pub fn global(cx: &App) -> &ThemeRegistry {
        match cx.try_global::<GlobalRegistry>() {
            Some(g) => &g.0,
            None => Self::builtin(),
        }
    }

    pub fn themes(&self) -> &[ThemeEntry] {
        &self.themes
    }

    pub fn find(&self, id: &str) -> Option<&ThemeEntry> {
        self.themes.iter().find(|t| t.id == id)
    }

    fn fallback(&self, dark: bool) -> &ThemeEntry {
        self.find(if dark { DEFAULT_DARK } else { DEFAULT_LIGHT }).unwrap_or(&self.themes[0])
    }

    fn add(&mut self, spec: ThemeSpec, builtin: bool) {
        let id = spec.id.trim();
        if id.is_empty() {
            self.errors.push("theme: missing `id`".into());
            return;
        }
        let base = match spec.extends.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            Some(base_id) => match self.find(base_id) {
                Some(b) => Some(b.clone()),
                None => {
                    self.errors.push(format!("{id}: extends unknown theme `{base_id}`"));
                    return;
                }
            },
            None => None,
        };
        let dark = match (spec.appearance, &base) {
            (Some(a), _) => a == Appearance::Dark,
            (None, Some(b)) => b.dark,
            (None, None) => {
                self.errors.push(format!("{id}: missing `appearance` (light or dark)"));
                return;
            }
        };
        let (own, errors) = ColorOverrides::parse(spec.colors.iter().map(|(k, v)| (k.as_str(), v.as_str())));
        self.errors.extend(errors.into_iter().map(|e| format!("{id}: {e}")));

        let mut overrides = base.as_ref().map(|b| b.overrides.clone()).unwrap_or_default();
        overrides.extend(&own);
        let r = base.as_ref().map(|b| b.radius).unwrap_or_default();
        let pick = |v: Option<f32>, d| v.filter(|v| v.is_finite() && *v >= 0.).map_or(d, px);
        let radius = Radii {
            sm: pick(spec.radius.sm, r.sm),
            md: pick(spec.radius.md, r.md),
            lg: pick(spec.radius.lg, r.lg),
            xl: pick(spec.radius.xl, r.xl),
        };
        let inherit =
            |own: &str, base: Option<&str>| if own.trim().is_empty() { base.unwrap_or_default().to_string() } else { own.to_string() };
        let fonts = FontSpec {
            ui: inherit(&spec.fonts.ui, base.as_ref().map(|b| b.fonts.ui.as_str())),
            content: inherit(&spec.fonts.content, base.as_ref().map(|b| b.fonts.content.as_str())),
            heading: inherit(&spec.fonts.heading, base.as_ref().map(|b| b.fonts.heading.as_str())),
            mono: inherit(&spec.fonts.mono, base.as_ref().map(|b| b.fonts.mono.as_str())),
        };
        let content_width = spec
            .content_width
            .filter(|w| w.is_finite() && *w > 0.)
            .unwrap_or_else(|| base.as_ref().map_or(DEFAULT_CONTENT_WIDTH, |b| b.content_width));
        let content_gutter = spec
            .content_gutter
            .filter(|g| g.is_finite() && *g >= 0.)
            .unwrap_or_else(|| base.as_ref().map_or(DEFAULT_CONTENT_GUTTER, |b| b.content_gutter));

        let c = Colors::derive(dark, &overrides);
        let swatch = ThemeSwatch { bg: c.bg, elevated: c.elevated, text: c.text, muted: c.muted, accent: c.accent, border: c.border };
        let eye_care = spec.eye_care || base.as_ref().is_some_and(|b| b.eye_care);
        let name = if spec.name.trim().is_empty() { id } else { spec.name.trim() };
        let entry = ThemeEntry {
            id: intern(id),
            name: intern(name),
            dark,
            builtin,
            eye_care,
            overrides,
            radius,
            fonts,
            content_width,
            content_gutter,
            swatch,
        };
        match self.themes.iter_mut().find(|t| t.id == entry.id) {
            // A user theme with a built-in's id replaces it.
            Some(slot) => *slot = entry,
            None => self.themes.push(entry),
        }
    }

    /// A new theme entry for `settings.json` that spells out every field a theme
    /// takes — appearance, every color token, every radius and every font — filled
    /// with `base`'s own values (before the accent setting), so each one can be edited
    /// in place. `None` when there is no theme `base`.
    pub fn template(&self, base: &str, id: &str, name: &str) -> Option<serde_json::Value> {
        let entry = self.find(base)?;
        let colors = Colors::derive(entry.dark, &entry.overrides);
        let tokens: serde_json::Map<String, serde_json::Value> = COLOR_TOKENS
            .iter()
            .filter_map(|(token, _)| Some((token.to_string(), serde_json::Value::from(hex_string(colors.get(token)?)))))
            .collect();
        let r = entry.radius;
        Some(serde_json::json!({
            "id": id,
            "name": name,
            "appearance": if entry.dark { "dark" } else { "light" },
            "extends": entry.id,
            "eye_care": entry.eye_care,
            "colors": tokens,
            "radius": { "sm": f32::from(r.sm), "md": f32::from(r.md), "lg": f32::from(r.lg), "xl": f32::from(r.xl) },
            "fonts": { "ui": entry.fonts.ui, "content": entry.fonts.content, "heading": entry.fonts.heading, "mono": entry.fonts.mono },
            "content_width": entry.content_width,
            "content_gutter": entry.content_gutter,
        }))
    }

    /// Resolve the user's choices into a theme.
    pub fn resolve(&self, opts: &ThemeOptions) -> Theme {
        let entry = self.find(opts.theme).filter(|t| t.dark == opts.dark).unwrap_or_else(|| self.fallback(opts.dark));
        let dark = entry.dark;
        let mut colors = Colors::derive(dark, &entry.overrides);
        if let Some((_, l, d)) = ACCENTS.iter().find(|(n, _, _)| *n == opts.accent) {
            colors.retint(hex(if dark { *d } else { *l }), dark, &entry.overrides);
        }

        let ui_size = size_or(opts.ui_size, UI_SIZES, DEFAULT_UI_SIZE);
        let content_size = size_or(opts.content_size, CONTENT_SIZES, DEFAULT_CONTENT_SIZE);
        let fonts = Fonts::system()
            .with(&entry.fonts.ui, &entry.fonts.content, &entry.fonts.mono)
            .with(opts.ui_font, opts.content_font, opts.mono_font)
            .with_heading(&entry.fonts.heading)
            .with_heading(opts.heading_font);
        let ui_scale = ui_size / DEFAULT_UI_SIZE;
        Theme {
            id: entry.id,
            name: entry.name,
            dark,
            colors,
            fonts,
            math_font: opts.math_font,
            font_size: FontSizes::from_base(ui_size),
            content: ContentMetrics::from_base(content_size),
            radius: entry.radius,
            control: ControlMetrics::from_ui_size(ui_size),
            content_width: entry.content_width,
            content_gutter: (entry.content_gutter * ui_scale).round(),
            ui_scale,
        }
    }
}

/// `#rrggbb`, or `#rrggbbaa` when the color isn't opaque.
fn hex_string(color: Hsla) -> String {
    let c = gpui::Rgba::from(color);
    let byte = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    let (r, g, b, a) = (byte(c.r), byte(c.g), byte(c.b), byte(c.a));
    if a == 255 {
        format!("#{r:02x}{g:02x}{b:02x}")
    } else {
        format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
    }
}

fn size_or(v: u8, range: std::ops::RangeInclusive<u8>, default: f32) -> f32 {
    if v == 0 {
        default
    } else {
        v.clamp(*range.start(), *range.end()) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::theme::color::COLOR_TOKENS;

    fn opts(theme: &str, dark: bool) -> ThemeOptions<'_> {
        ThemeOptions { theme, dark, ..Default::default() }
    }

    #[test]
    fn builtins_load_cleanly_and_cover_both_appearances() {
        let reg = ThemeRegistry::builtin();
        assert!(reg.errors.is_empty(), "{:?}", reg.errors);
        assert_eq!(reg.themes().iter().filter(|t| t.dark).count(), 6);
        assert_eq!(reg.themes().iter().filter(|t| !t.dark).count(), 6);
        assert!(reg.find("celadon-light").unwrap().eye_care);
        assert!(reg.find("amber-night").unwrap().eye_care);
        assert!(reg.find("everforest-dark").unwrap().eye_care);
        assert!(!reg.find("flowie-light").unwrap().eye_care);
        assert!(!reg.find("flowie-dark").unwrap().eye_care);
        for t in reg.themes() {
            let theme = reg.resolve(&opts(t.id, t.dark));
            assert_eq!(theme.id, t.id);
            for (name, _) in COLOR_TOKENS {
                assert!(theme.colors.get(name).is_some_and(|c| c.a > 0.), "{}: {name}", t.id);
            }
        }
    }

    #[test]
    fn default_themes_match_paper_palette_and_meet_aa_contrast() {
        let reg = ThemeRegistry::builtin();
        let light = reg.resolve(&opts("", false));
        assert_eq!(light.id, DEFAULT_LIGHT);
        assert_eq!(light.colors.bg, hex(0xfcfaf5));
        assert_eq!(light.colors.sidebar_bg, hex(0xf2efe6));
        assert_eq!(light.colors.text, hex(0x34382f));
        assert_eq!(light.colors.accent, hex(0x32634f));
        assert_eq!(light.colors.date, hex(0x94491e));
        assert_eq!(light.colors.danger, hex(0xab302a));
        assert_eq!(light.colors.guide, hex(0xd8dcd3));
        assert_eq!(light.colors.elevated, hex(0xfffdf8));
        assert_eq!(light.content_width, DEFAULT_CONTENT_WIDTH);
        assert_eq!(light.content_gutter, DEFAULT_CONTENT_GUTTER);
        let scaled = reg.resolve(&ThemeOptions { ui_size: 18, ..opts("", false) });
        assert!(scaled.content_gutter > light.content_gutter);

        let dark = reg.resolve(&opts("", true));
        assert_eq!(dark.id, DEFAULT_DARK);
        assert_eq!(dark.colors.bg, hex(0x22251f));
        assert_eq!(dark.colors.sidebar_bg, hex(0x1c1f19));
        assert_eq!(dark.colors.text, hex(0xede9db));
        assert_eq!(dark.colors.accent, hex(0x96ccb0));
        assert_eq!(dark.colors.date, hex(0xebb280));
        assert_eq!(dark.colors.danger, hex(0xffaaa1));
        assert_eq!(dark.colors.guide, hex(0x434c41));
        assert_eq!(dark.colors.elevated, hex(0x2e322a));
        assert_eq!(dark.content_width, DEFAULT_CONTENT_WIDTH);

        // Text and capsule pairs in the default Paper themes must clear WCAG AA (>= 4.5:1).
        for (id, theme) in [("flowie-light", light), ("flowie-dark", dark)] {
            let c = theme.colors;
            for token in [
                "text", "muted", "link", "mention", "danger", "tag", "date", "warm", "red", "orange", "yellow", "green", "blue", "purple",
                "gray",
            ] {
                for bg in [c.bg, c.sidebar_bg, c.elevated, c.input_bg, c.code_bg] {
                    let ratio = contrast(c.get(token).unwrap(), bg);
                    assert!(ratio >= 4.5, "{id}: {token} on surface is {ratio:.2}:1 (< 4.5:1)");
                }
            }
            assert!(contrast(c.on_accent, c.accent) >= 4.5, "{id}: on_accent");
            for (label, fg, pill_bg) in [
                ("tag/tag_bg", c.tag, c.tag_bg),
                ("mention/mention_bg", c.mention, c.mention_bg),
                ("link/link_bg", c.link, c.link_bg),
                ("date/date_bg", c.date, c.date_bg),
                ("danger/date_overdue_bg", c.danger, c.date_overdue_bg),
                ("text/mark", c.text, c.mark),
            ] {
                let bg = super::super::color::over(c.bg, pill_bg);
                let ratio = contrast(fg, bg);
                assert!(ratio >= 4.5, "{id}: {label} is {ratio:.2}:1 (< 4.5:1)");
            }
        }
    }

    #[test]
    fn all_builtin_themes_keep_primary_text_legible() {
        let reg = ThemeRegistry::builtin();
        for entry in reg.themes() {
            let c = reg.resolve(&opts(entry.id, entry.dark)).colors;
            for bg in [c.bg, c.sidebar_bg, c.elevated, c.input_bg, c.code_bg, super::super::color::over(c.bg, c.mark)] {
                let text_ratio = contrast(c.text, bg);
                assert!(text_ratio >= 4.5, "{}: text is {text_ratio:.2}:1", entry.id);
            }
            assert!(contrast(c.on_accent, c.accent) >= 4.5, "{}: on_accent", entry.id);
        }
    }

    /// WCAG contrast ratio of `fg` (flattened onto `bg`) against `bg`.
    fn contrast(fg: Hsla, bg: Hsla) -> f32 {
        let lum = |c: Hsla| {
            let c = gpui::Rgba::from(c);
            let f = |v: f32| if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) };
            0.2126 * f(c.r) + 0.7152 * f(c.g) + 0.0722 * f(c.b)
        };
        let (a, b) = (lum(super::super::color::over(bg, fg)), lum(bg));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    #[test]
    fn high_contrast_themes_meet_wcag_aaa() {
        let reg = ThemeRegistry::builtin();
        let ids: Vec<_> = reg.themes().iter().filter(|t| t.id.starts_with("high-contrast")).map(|t| (t.id, t.dark)).collect();
        assert_eq!(ids.len(), 2, "one light and one dark: {ids:?}");
        for (id, dark) in ids {
            let c = reg.resolve(&opts(id, dark)).colors;
            let text = [
                "text", "muted", "faint", "link", "marker", "danger", "tag", "date", "red", "orange", "yellow", "green", "blue", "purple",
                "gray",
            ];
            for token in text {
                for bg in [c.bg, c.elevated, c.input_bg, c.code_bg] {
                    let ratio = contrast(c.get(token).unwrap(), bg);
                    assert!(ratio >= 7., "{id}: {token} is {ratio:.2}:1");
                }
            }
            assert!(contrast(c.on_accent, c.accent) >= 7., "{id}: on_accent");
            for (label, fg, pill_bg) in [
                ("tag/tag_bg", c.tag, c.tag_bg),
                ("date/date_bg", c.date, c.date_bg),
                ("danger/date_overdue_bg", c.danger, c.date_overdue_bg),
            ] {
                let bg = super::super::color::over(c.bg, pill_bg);
                let ratio = contrast(fg, bg);
                assert!(ratio >= 7., "{id}: {label} is {ratio:.2}:1");
            }
        }
    }

    #[test]
    fn a_theme_for_the_other_appearance_falls_back() {
        let reg = ThemeRegistry::builtin();
        assert_eq!(reg.resolve(&opts("tokyonight", false)).id, DEFAULT_LIGHT);
        assert_eq!(reg.resolve(&opts("tokyonight", true)).id, "tokyonight");
        // Removed built-ins fall back to the default too.
        assert_eq!(reg.resolve(&opts("midnight", true)).id, DEFAULT_DARK);
        assert_eq!(reg.resolve(&opts("paper", false)).id, DEFAULT_LIGHT);
        assert_eq!(reg.resolve(&opts("no-such-theme", true)).id, DEFAULT_DARK);
    }

    #[test]
    fn accent_setting_retints_the_theme() {
        let reg = ThemeRegistry::builtin();
        let t = reg.resolve(&ThemeOptions { theme: "gruvbox-light", accent: "Green", ..Default::default() });
        assert_eq!(t.colors.accent, hex(0x34c759));
        assert_eq!(t.colors.link, hex(0x34c759));
        let own = reg.resolve(&opts("gruvbox-light", false));
        assert_eq!(own.colors.accent, hex(0xaf3a03));
    }

    #[test]
    fn a_template_lists_every_field_and_reproduces_its_base() {
        let reg = ThemeRegistry::builtin();
        for base in reg.themes() {
            let template = reg.template(base.id, "copy", "Copy").unwrap();
            assert_eq!(template["colors"].as_object().unwrap().len(), COLOR_TOKENS.len());
            for key in ["appearance", "extends", "eye_care", "radius", "fonts"] {
                assert!(template.get(key).is_some(), "{}: {key}", base.id);
            }
            let copy = ThemeRegistry::with_custom(&[template]);
            assert!(copy.errors.is_empty(), "{}: {:?}", base.id, copy.errors);
            assert_eq!(copy.find("copy").unwrap().eye_care, base.eye_care);
            let (a, b) = (reg.resolve(&opts(base.id, base.dark)), copy.resolve(&opts("copy", base.dark)));
            assert_eq!(b.radius, a.radius);
            for (token, _) in COLOR_TOKENS {
                let (x, y) = (a.colors.get(token).unwrap(), b.colors.get(token).unwrap());
                assert_eq!(hex_string(x), hex_string(y), "{}: {token}", base.id);
            }
        }
        assert!(reg.template("no-such-theme", "x", "X").is_none());
    }

    #[test]
    fn user_themes_extend_and_report_errors() {
        let custom = vec![
            serde_json::json!({ "id": "rose", "name": "Rose", "extends": "flowie-light", "colors": { "accent": "#e11d48", "nope": "#000000" }, "radius": { "md": 0 } }),
            serde_json::json!({ "id": "orphan", "extends": "missing" }),
            serde_json::json!({ "name": "no id", "appearance": "dark" }),
        ];
        let reg = ThemeRegistry::with_custom(&custom);
        assert_eq!(reg.errors.len(), 3, "{:?}", reg.errors);
        let rose = reg.resolve(&opts("rose", false));
        assert_eq!(rose.name, "Rose");
        assert_eq!(rose.colors.accent, hex(0xe11d48));
        // Inherited from the base.
        assert_eq!(rose.colors.input_bg, hex(0xf2efe6));
        assert_eq!(rose.radius.md, px(0.));
        assert_eq!(rose.radius.lg, px(10.));
        assert!(reg.find("orphan").is_none());

        let eyecare_custom = vec![
            serde_json::json!({ "id": "celadon-copy", "extends": "celadon-light" }),
            serde_json::json!({ "id": "soft-flowie", "extends": "flowie-light", "eye_care": true }),
        ];
        let ec_reg = ThemeRegistry::with_custom(&eyecare_custom);
        assert!(ec_reg.errors.is_empty(), "{:?}", ec_reg.errors);
        assert!(ec_reg.find("celadon-copy").unwrap().eye_care);
        assert!(ec_reg.find("soft-flowie").unwrap().eye_care);
    }

    #[test]
    fn sizes_and_fonts_follow_options() {
        let reg = ThemeRegistry::builtin();
        let t = reg.resolve(&ThemeOptions { ui_size: 16, content_size: 30, content_font: "Georgia", ..Default::default() });
        assert_eq!(t.font_size.body, px(16.));
        // Clamped to the offered range.
        assert_eq!(t.content.body.size, *CONTENT_SIZES.end() as f32);
        assert_eq!(t.fonts.content, "Georgia");
        assert_eq!(t.fonts.heading, "Georgia");
        assert_eq!(t.fonts.ui, Fonts::system().ui);
    }

    #[test]
    fn heading_font_prefers_the_user_then_the_theme_then_the_content_font() {
        let reg = ThemeRegistry::with_custom(&[serde_json::json!({
            "id": "serif", "extends": DEFAULT_LIGHT, "fonts": { "heading": "Georgia" }
        })]);
        let heading = |theme, heading_font| {
            reg.resolve(&ThemeOptions { theme, content_font: "Body", heading_font, ..Default::default() }).fonts.heading
        };
        assert_eq!(heading("", ""), "Body");
        assert_eq!(heading("serif", ""), "Georgia");
        assert_eq!(heading("serif", "Picked"), "Picked");
    }
}
