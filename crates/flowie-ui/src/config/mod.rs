//! Pure UI appearance, typography, and layout configuration value types
//! (`ThemeMode`, `FontConfig`, `FontRole`, `ContentWidth`, `LineSpacing`, `MathAlign`,
//! and sidebar sizing helpers). Application persistence schema (`AppConfig`,
//! `SyncConfig`, `AgentMode`, `Author`, `CloseAction`, `ParagraphEnter`) lives in
//! `flowie-app`.

use serde::{Deserialize, Serialize};

use crate::i18n::t;

/// Base line height for normal outline rows (reused by `LineSpacing`).
pub const BASE_LINE_H: f32 = 24.0;
/// Default outline sidebar width in logical pixels (at 1.0 UI scale).
pub const DEFAULT_SIDEBAR_WIDTH: u16 = 240;
/// Minimum outline sidebar width in logical pixels (at 1.0 UI scale).
pub const MIN_SIDEBAR_WIDTH: f32 = 180.0;
/// Maximum outline sidebar width in logical pixels (at 1.0 UI scale).
pub const MAX_SIDEBAR_WIDTH: f32 = 380.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeMode {
    /// `Some(dark)` when the setting overrides the window's appearance, `None` to follow it.
    pub fn forced_dark(self) -> Option<bool> {
        match self {
            Self::System => None,
            Self::Light => Some(false),
            Self::Dark => Some(true),
        }
    }
}

/// Font families (empty = the theme's or the platform's) and base sizes (0 = default).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FontConfig {
    pub ui: String,
    pub content: String,
    /// Empty follows the theme's heading font, then `content`.
    pub heading: String,
    pub mono: String,
    pub ui_size: u8,
    pub content_size: u8,
}

/// Which of the font slots a setting refers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FontRole {
    /// Menus, sidebars, settings and other chrome.
    Ui,
    /// Outline text and notes.
    Content,
    /// Page titles and outline headings.
    Heading,
    /// Code blocks and inline code.
    Mono,
}

impl FontRole {
    pub const ALL: [FontRole; 4] = [FontRole::Ui, FontRole::Content, FontRole::Heading, FontRole::Mono];

    pub fn key(self) -> &'static str {
        match self {
            FontRole::Ui => "ui",
            FontRole::Content => "content",
            FontRole::Heading => "heading",
            FontRole::Mono => "mono",
        }
    }
}

impl FontConfig {
    pub fn family(&self, role: FontRole) -> &str {
        match role {
            FontRole::Ui => &self.ui,
            FontRole::Content => &self.content,
            FontRole::Heading => &self.heading,
            FontRole::Mono => &self.mono,
        }
    }

    pub fn set_family(&mut self, role: FontRole, family: String) {
        match role {
            FontRole::Ui => self.ui = family,
            FontRole::Content => self.content = family,
            FontRole::Heading => self.heading = family,
            FontRole::Mono => self.mono = family,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ContentWidth {
    Narrow,
    #[default]
    Medium,
    Full,
}

impl ContentWidth {
    pub const ALL: [ContentWidth; 3] = [ContentWidth::Narrow, ContentWidth::Medium, ContentWidth::Full];

    pub fn max_px(self) -> Option<f32> {
        match self {
            ContentWidth::Narrow => Some(crate::ui::theme::NARROW_CONTENT_WIDTH),
            ContentWidth::Medium => Some(crate::ui::theme::DEFAULT_CONTENT_WIDTH),
            ContentWidth::Full => None,
        }
    }

    pub fn max_px_for_theme(self, theme: &crate::ui::theme::Theme) -> Option<f32> {
        match self {
            ContentWidth::Narrow => Some(crate::ui::theme::NARROW_CONTENT_WIDTH),
            ContentWidth::Medium => Some(theme.content_width),
            ContentWidth::Full => None,
        }
    }

    pub fn next(self) -> ContentWidth {
        match self {
            ContentWidth::Narrow => ContentWidth::Medium,
            ContentWidth::Medium => ContentWidth::Full,
            ContentWidth::Full => ContentWidth::Narrow,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            ContentWidth::Narrow => "narrow",
            ContentWidth::Medium => "medium",
            ContentWidth::Full => "full",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ContentWidth::Narrow => t!("settings.editor.width.narrow"),
            ContentWidth::Medium => t!("settings.editor.width.medium"),
            ContentWidth::Full => t!("settings.editor.width.full"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LineSpacing {
    #[default]
    Normal,
    Wide,
    Relaxed,
}

impl LineSpacing {
    pub const ALL: [LineSpacing; 3] = [LineSpacing::Normal, LineSpacing::Wide, LineSpacing::Relaxed];

    pub fn scale(self) -> f32 {
        match self {
            LineSpacing::Normal => 1.0,
            LineSpacing::Wide => 1.17,
            LineSpacing::Relaxed => 1.35,
        }
    }

    pub fn extra_row_pad(self) -> f32 {
        match self {
            LineSpacing::Normal => 0.0,
            LineSpacing::Wide => 1.0,
            LineSpacing::Relaxed => 2.0,
        }
    }

    pub fn line_h(self) -> f32 {
        self.scale_line_h(BASE_LINE_H)
    }

    pub fn scale_line_h(self, base: f32) -> f32 {
        (base * self.scale()).round()
    }

    pub fn id(self) -> &'static str {
        match self {
            LineSpacing::Normal => "normal",
            LineSpacing::Wide => "wide",
            LineSpacing::Relaxed => "relaxed",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            LineSpacing::Normal => t!("settings.editor.line_spacing.normal"),
            LineSpacing::Wide => t!("settings.editor.line_spacing.wide"),
            LineSpacing::Relaxed => t!("settings.editor.line_spacing.relaxed"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MathAlign {
    #[default]
    Center,
    Left,
}

impl MathAlign {
    pub const ALL: [MathAlign; 2] = [MathAlign::Center, MathAlign::Left];

    pub fn id(self) -> &'static str {
        match self {
            MathAlign::Center => "center",
            MathAlign::Left => "left",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            MathAlign::Center => t!("settings.editor.math_align.center"),
            MathAlign::Left => t!("settings.editor.math_align.left"),
        }
    }
}

/// Formula typography is a rendering preference, independent from content fonts.
pub use mathglyph::MathFontChoice;
pub const MATH_FONT_CHOICES: [MathFontChoice; 3] = MathFontChoice::ALL;

pub fn math_font_label(choice: MathFontChoice) -> &'static str {
    match choice {
        MathFontChoice::Classic => t!("settings.editor.math_font.classic"),
        MathFontChoice::Stix => t!("settings.editor.math_font.stix"),
        MathFontChoice::CambriaMath => t!("settings.editor.math_font.cambria"),
    }
}

/// Below this point the usual 40% sidebar budget leaves less than a
/// 360-unit reading column. Overlay the sidebar instead of reflowing the page.
pub fn sidebar_drawer_width(ui_scale: f32, window_width: f32) -> Option<f32> {
    let k = ui_scale.max(0.75);
    (window_width > 0. && window_width < 600. * k).then(|| (280. * k).min((window_width - 48.).max(0.)))
}

/// Clamp a scaled sidebar pixel width to `[180*k, 380*k]` and `<= 40%` of `window_width`.
pub fn clamp_sidebar_width(scaled_px: f32, ui_scale: f32, window_width: f32) -> f32 {
    let k = ui_scale.max(0.5);
    let clamped = scaled_px.clamp(MIN_SIDEBAR_WIDTH * k, MAX_SIDEBAR_WIDTH * k);
    if window_width > 0.0 {
        clamped.min((window_width * 0.4).floor())
    } else {
        clamped
    }
}

/// Configured sidebar width (`0` = [`DEFAULT_SIDEBAR_WIDTH`]), scaled and clamped to window width.
pub fn effective_sidebar_width(sidebar_width: u16, ui_scale: f32, window_width: f32) -> f32 {
    let base = if sidebar_width == 0 { DEFAULT_SIDEBAR_WIDTH as f32 } else { sidebar_width as f32 };
    clamp_sidebar_width(base * ui_scale, ui_scale, window_width)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typography_and_layout_enums_round_trip() {
        assert_eq!(ThemeMode::default(), ThemeMode::System);
        assert_eq!(ContentWidth::default(), ContentWidth::Medium);
        assert_eq!(LineSpacing::default(), LineSpacing::Normal);
        assert_eq!(MathAlign::default(), MathAlign::Center);
        for (raw, expected) in [("\"center\"", MathAlign::Center), ("\"left\"", MathAlign::Left)] {
            let parsed: MathAlign = serde_json::from_str(raw).unwrap();
            assert_eq!(parsed, expected);
            assert_eq!(serde_json::to_string(&parsed).unwrap(), raw);
        }
        assert_eq!(LineSpacing::Normal.line_h(), BASE_LINE_H);
        assert!(LineSpacing::Wide.line_h() > LineSpacing::Normal.line_h());
        assert!(LineSpacing::Relaxed.line_h() > LineSpacing::Wide.line_h());
        assert_eq!(effective_sidebar_width(0, 1.0, 1200.0), 240.0);
        assert_eq!(effective_sidebar_width(0, 1.0, 500.0), 200.0);
        assert_eq!(effective_sidebar_width(500, 1.0, 1200.0), 380.0);
        assert_eq!(effective_sidebar_width(500, 1.5, 2000.0), 570.0);
        assert_eq!(clamp_sidebar_width(100.0, 1.0, 1200.0), 180.0);
    }

    #[test]
    fn compact_sidebar_reserves_a_dismiss_target_without_changing_desktop_width() {
        for scale in [0.8, 1., 1.5, 2.] {
            for width in [320., 390.] {
                let panel = sidebar_drawer_width(scale, width).unwrap();
                assert!(panel <= width - 48. && panel >= 220.);
            }
            assert_eq!(sidebar_drawer_width(scale, 600. * scale), None);
        }
        assert_eq!(sidebar_drawer_width(1., 0.), None);
        assert_eq!(sidebar_drawer_width(1., 1280.), None);
    }
}
