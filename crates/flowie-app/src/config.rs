//! Typed, serializable application configuration schema (`AppConfig`) and app-level
//! settings types (`SyncConfig`, `AgentMode`, `AgentFolder`, `Author`, `CloseAction`,
//! `CloseDecision`, `ParagraphEnter`).

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::command_schema::{BindingTarget, KeybindingRule, TriggerChord};
use flowie_ui::config::{
    effective_sidebar_width as ui_effective_sidebar_width, ContentWidth, FontConfig, LineSpacing, MathAlign, MathFontChoice, ThemeMode,
};
use flowie_ui::i18n::t;
use flowie_ui::platform::{Os, PlatformHost};
use flowie_ui::ui::theme::ThemeOptions;

/// How much of the outline the local agent socket (MCP) may touch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AgentMode {
    Off,
    #[default]
    ReadOnly,
    ReadWrite,
}

impl AgentMode {
    pub const ALL: [AgentMode; 3] = [AgentMode::Off, AgentMode::ReadOnly, AgentMode::ReadWrite];

    pub fn id(self) -> &'static str {
        match self {
            AgentMode::Off => "off",
            AgentMode::ReadOnly => "read-only",
            AgentMode::ReadWrite => "read-write",
        }
    }

    pub fn parse_id(value: &str) -> Option<Self> {
        match value {
            "off" => Some(Self::Off),
            "read-only" => Some(Self::ReadOnly),
            "read-write" => Some(Self::ReadWrite),
            _ => None,
        }
    }
}

/// Maximum character length of user-written MCP agent instructions.
pub const MAX_AGENT_INSTRUCTIONS_CHARS: usize = 4000;

/// Default TCP port for the built-in MCP HTTP transport (`127.0.0.1:38123`).
pub const DEFAULT_MCP_HTTP_PORT: u16 = 38123;
/// Minimum user-configurable non-privileged TCP port for the MCP HTTP transport.
pub const MIN_MCP_HTTP_PORT: u16 = 1024;

/// Generate a 256-bit cryptographically random hex Bearer token (64 lowercase hex chars).
pub fn generate_mcp_http_token() -> String {
    let a = uuid::Uuid::new_v4();
    let b = uuid::Uuid::new_v4();
    format!("{}{}", a.simple(), b.simple())
}

/// Normalize a user-supplied TCP port string into a safe non-privileged port (`1024..=65535`).
pub fn parse_mcp_http_port(raw: &str) -> Option<u16> {
    let port: u16 = raw.trim().parse().ok()?;
    (port >= MIN_MCP_HTTP_PORT).then_some(port)
}

/// Built-in MCP HTTP server settings (Streamable HTTP + legacy HTTP+SSE).
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct McpHttpConfig {
    /// Whether the built-in HTTP server is enabled. Off by default.
    pub enabled: bool,
    /// Listen port (`1024..=65535`, default `38123`).
    pub port: u16,
    /// Bind `0.0.0.0` instead of `127.0.0.1` when explicitly enabled (requires a non-empty `token`).
    pub allow_remote: bool,
    /// Bearer token required on requests (mandatory when `allow_remote` is true). Never logged.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub token: String,
    /// Additional browser `Origin` values allowed beyond loopback origins (e.g. `https://claude.ai`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub allowed_origins: Vec<String>,
}

impl Default for McpHttpConfig {
    fn default() -> Self {
        Self { enabled: false, port: DEFAULT_MCP_HTTP_PORT, allow_remote: false, token: String::new(), allowed_origins: Vec::new() }
    }
}

impl McpHttpConfig {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn effective_port(&self) -> u16 {
        if self.port >= MIN_MCP_HTTP_PORT {
            self.port
        } else {
            DEFAULT_MCP_HTTP_PORT
        }
    }

    pub fn bind_host(&self) -> &'static str {
        if self.allow_remote {
            "0.0.0.0"
        } else {
            "127.0.0.1"
        }
    }

    pub fn endpoint_url(&self) -> String {
        format!("http://127.0.0.1:{}/mcp", self.effective_port())
    }
}

impl std::fmt::Debug for McpHttpConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpHttpConfig")
            .field("enabled", &self.enabled)
            .field("port", &self.port)
            .field("allow_remote", &self.allow_remote)
            .field("token", if self.token.is_empty() { &"" } else { &"<redacted>" })
            .field("allowed_origins", &self.allowed_origins)
            .finish()
    }
}

/// User-configured remote MCP HTTP/SSE server endpoint (explicit allowlist for client SSRF safety).
#[derive(Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct McpRemoteEndpoint {
    pub name: String,
    pub url: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub bearer_token: String,
    #[serde(default)]
    pub enabled: bool,
}

impl std::fmt::Debug for McpRemoteEndpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("McpRemoteEndpoint")
            .field("name", &self.name)
            .field("url", &self.url)
            .field("bearer_token", if self.bearer_token.is_empty() { &"" } else { &"<redacted>" })
            .field("enabled", &self.enabled)
            .finish()
    }
}

/// Truncate `raw` to at most [`MAX_AGENT_INSTRUCTIONS_CHARS`] Unicode scalar values.
pub fn clamp_agent_instructions(raw: &str) -> String {
    raw.chars().take(MAX_AGENT_INSTRUCTIONS_CHARS).collect()
}

/// Normalized user instructions for MCP delivery: trimmed, length-capped, and `None` when blank.
pub fn normalized_agent_instructions(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    Some(clamp_agent_instructions(trimmed))
}

/// The folder agents may attach images from (Settings → Agent): `attach_image` reads
/// files inside it and nowhere else.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentFolder {
    pub path: String,
    /// The App Store build's security-scoped bookmark for the folder, in hex; empty elsewhere.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub bookmark: String,
}

impl AgentFolder {
    pub fn new(path: String, bookmark: &[u8]) -> Self {
        Self { path, bookmark: bookmark.iter().map(|b| format!("{b:02x}")).collect() }
    }

    pub fn bookmark_bytes(&self) -> Vec<u8> {
        (0..self.bookmark.len() / 2).filter_map(|i| u8::from_str_radix(self.bookmark.get(2 * i..2 * i + 2)?, 16).ok()).collect()
    }
}

/// How pressing Return behaves inside a paragraph block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ParagraphEnter {
    #[default]
    Newline,
    Split,
}

impl ParagraphEnter {
    pub const ALL: [ParagraphEnter; 2] = [ParagraphEnter::Split, ParagraphEnter::Newline];

    pub fn id(self) -> &'static str {
        match self {
            ParagraphEnter::Split => "split",
            ParagraphEnter::Newline => "newline",
        }
    }

    pub fn parse_id(value: &str) -> Self {
        if value == "newline" {
            Self::Newline
        } else {
            Self::Split
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            ParagraphEnter::Split => t!("settings.editor.paragraph_enter.split"),
            ParagraphEnter::Newline => t!("settings.editor.paragraph_enter.newline"),
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            ParagraphEnter::Newline => t!("settings.editor.paragraph_enter.desc.newline"),
            ParagraphEnter::Split => t!("settings.editor.paragraph_enter.desc.split"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CloseAction {
    #[default]
    Ask,
    Tray,
    Quit,
}

impl CloseAction {
    pub const ALL: [CloseAction; 3] = [CloseAction::Ask, CloseAction::Tray, CloseAction::Quit];

    pub fn id(self) -> &'static str {
        match self {
            CloseAction::Ask => "ask",
            CloseAction::Tray => "tray",
            CloseAction::Quit => "quit",
        }
    }

    pub fn parse_id(value: &str) -> Option<Self> {
        match value {
            "ask" => Some(Self::Ask),
            "tray" => Some(Self::Tray),
            "quit" => Some(Self::Quit),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            CloseAction::Ask => t!("settings.general.close_action.ask"),
            CloseAction::Tray => t!("settings.general.close_action.tray"),
            CloseAction::Quit => t!("settings.general.close_action.quit"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(target_family = "wasm", allow(dead_code))]
pub enum CloseDecision {
    Ask,
    HideToTray,
    Quit,
}

#[cfg_attr(target_family = "wasm", allow(dead_code))]
pub fn decide_close(os: Os, action: CloseAction, tray_available: bool) -> CloseDecision {
    if os == Os::Mac || !tray_available {
        return CloseDecision::Quit;
    }
    match action {
        CloseAction::Ask => CloseDecision::Ask,
        CloseAction::Tray => CloseDecision::HideToTray,
        CloseAction::Quit => CloseDecision::Quit,
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Author {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
}

impl Author {
    pub fn new_id() -> String {
        uuid::Uuid::new_v4().hyphenated().to_string()
    }

    pub fn parse_id(s: &str) -> Option<String> {
        uuid::Uuid::parse_str(s.trim()).ok().map(|u| u.hyphenated().to_string())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub icloud: bool,
    #[serde(default)]
    pub server: String,
    #[serde(default)]
    pub token: String,
}

const ZONE: &str = "outline";

impl SyncConfig {
    pub fn ready(&self) -> bool {
        self.enabled && (self.icloud || !self.server.trim().is_empty() && !self.token.trim().is_empty())
    }

    pub fn remote(&self) -> String {
        if self.icloud {
            return "icloud".to_string();
        }
        format!("{}#{ZONE}", self.server.trim().trim_end_matches('/'))
    }

    pub fn through(&self) -> String {
        if self.enabled && self.icloud {
            t!("settings.sync.icloud.hint").to_string()
        } else {
            self.server.trim().to_string()
        }
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StartupPage {
    #[default]
    Resume,
    Home,
    Today,
    Pinned(String),
}

/// Unknown future font IDs (or malformed values) fall back to Classic without
/// discarding otherwise valid desktop/localStorage settings.
fn deserialize_math_font<'de, D: serde::Deserializer<'de>>(deserializer: D) -> Result<MathFontChoice, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(value.as_str().map(MathFontChoice::from_id).unwrap_or_default())
}

fn is_classic_math_font(font: &MathFontChoice) -> bool {
    *font == MathFontChoice::Classic
}

fn is_false(value: &bool) -> bool {
    !*value
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub startup_page: StartupPage,
    pub theme: ThemeMode,
    /// Theme ids used in light and dark appearance (empty = the built-in default).
    pub light_theme: String,
    pub dark_theme: String,
    /// Empty keeps the theme's own accent.
    pub accent: String,
    pub fonts: FontConfig,
    /// User theme files (see docs/dev/ui-framework.md); kept as JSON so an entry the
    /// registry rejects is still saved untouched.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub themes: Vec<serde_json::Value>,
    /// Unified rule list for keybindings, unbinds, macros, and script bindings.
    pub bindings: Vec<KeybindingRule>,
    /// Global OS shortcut to summon Quick Capture (`None` = platform default,
    /// `Some("")` = explicitly disabled, `Some(stroke)` = custom canonical stroke).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quick_capture_hotkey: Option<String>,
    /// Legacy `settings.json` shortcut dictionary, accepted on read and migrated into `bindings`.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    keys: HashMap<String, Vec<String>>,
    pub author: Author,
    pub agent: AgentMode,
    pub agent_follow_edits: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agent_image_folder: Option<AgentFolder>,
    /// User-written instructions appended to MCP server instructions and reported by `current`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub agent_instructions: String,
    /// Built-in MCP HTTP transport settings (Streamable HTTP + legacy HTTP+SSE).
    #[serde(default, skip_serializing_if = "McpHttpConfig::is_default")]
    pub agent_http: McpHttpConfig,
    /// User-added remote MCP HTTP/SSE endpoints (allowlist for the built-in client).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub agent_remote_servers: Vec<McpRemoteEndpoint>,
    pub content_width: ContentWidth,
    pub line_spacing: LineSpacing,
    #[serde(default)]
    pub math_align: MathAlign,
    /// A local rendering preference; never written to the outline document.
    /// Omit the default to keep rewrites of older settings files unchanged.
    #[serde(default, deserialize_with = "deserialize_math_font", skip_serializing_if = "is_classic_math_font")]
    pub math_font: MathFontChoice,
    #[serde(default)]
    pub sidebar_open: bool,
    /// Outline sidebar width in unscaled pixels (`0` = [`flowie_ui::config::DEFAULT_SIDEBAR_WIDTH`]).
    #[serde(default)]
    pub sidebar_width: u16,
    /// The sidebar's Starred section shows only its header.
    #[serde(default)]
    pub sidebar_starred_collapsed: bool,
    /// The sidebar's Outline section shows only its header.
    #[serde(default)]
    pub sidebar_outline_collapsed: bool,
    /// Draw the landscape at the bottom of the sidebar, where there is room for it.
    pub sidebar_landscape: bool,
    /// Ids of the Settings sidebar sections that show only their header.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub settings_sections_collapsed: Vec<String>,
    pub language: String,
    pub smooth_scroll: bool,
    pub seen_version: Option<String>,
    pub whats_new_after_updates: bool,
    pub auto_check_updates: bool,
    /// RC follows stable and release candidates. Keep this persisted key for older clients.
    pub update_prereleases: bool,
    /// Nightly is a separate opt-in. It is never passed to legacy prerelease clients.
    #[serde(default, skip_serializing_if = "is_false")]
    pub update_nightly: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub skipped_update_version: String,
    pub close_action: CloseAction,
    pub paragraph_enter: ParagraphEnter,
    #[serde(default)]
    pub typewriter_mode: bool,
    pub sync: SyncConfig,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            theme: ThemeMode::default(),
            light_theme: String::new(),
            dark_theme: String::new(),
            accent: String::new(),
            fonts: FontConfig::default(),
            themes: Vec::new(),
            bindings: Vec::new(),
            quick_capture_hotkey: None,
            keys: HashMap::new(),
            author: Author::default(),
            agent: AgentMode::default(),
            agent_follow_edits: true,
            agent_image_folder: None,
            agent_instructions: String::new(),
            agent_http: McpHttpConfig::default(),
            agent_remote_servers: Vec::new(),
            content_width: ContentWidth::default(),
            line_spacing: LineSpacing::default(),
            math_align: MathAlign::default(),
            math_font: MathFontChoice::default(),
            startup_page: StartupPage::Resume,
            sidebar_open: false,
            sidebar_width: 0,
            sidebar_starred_collapsed: false,
            sidebar_outline_collapsed: false,
            sidebar_landscape: true,
            settings_sections_collapsed: Vec::new(),
            language: String::new(),
            smooth_scroll: true,
            seen_version: None,
            whats_new_after_updates: true,
            auto_check_updates: true,
            update_prereleases: flowie_ui::build_info::official_prerelease(flowie_ui::build_info::running_version()) == Some(true),
            update_nightly: flowie_ui::build_info::nightly_build(flowie_ui::build_info::running_version()).is_some(),
            skipped_update_version: String::new(),
            close_action: CloseAction::default(),
            paragraph_enter: ParagraphEnter::default(),
            typewriter_mode: false,
            sync: SyncConfig::default(),
        }
    }
}

impl AppConfig {
    pub fn update_channel(&self) -> flowie_ui::build_info::UpdateChannel {
        use flowie_ui::build_info::UpdateChannel;
        if self.update_nightly {
            UpdateChannel::Nightly
        } else if self.update_prereleases {
            UpdateChannel::Rc
        } else {
            UpdateChannel::Stable
        }
    }

    pub fn set_update_channel(&mut self, channel: flowie_ui::build_info::UpdateChannel) {
        use flowie_ui::build_info::UpdateChannel;
        self.update_nightly = channel == UpdateChannel::Nightly;
        self.update_prereleases = channel == UpdateChannel::Rc;
    }

    /// Parse JSON from disk/localStorage and migrate any legacy `"keys"` map into `bindings`.
    pub fn from_json_str(raw: &str) -> Result<Self, serde_json::Error> {
        let mut cfg: Self = serde_json::from_str(raw)?;
        cfg.migrate_legacy_keys();
        Ok(cfg)
    }

    /// Upgrade legacy `"keys": { "id": ["stroke", ...] }` entries into unified `KeybindingRule`s.
    pub fn migrate_legacy_keys(&mut self) {
        if self.keys.is_empty() {
            return;
        }
        let legacy = std::mem::take(&mut self.keys);
        let mut keys_sorted: Vec<(String, Vec<String>)> = legacy.into_iter().collect();
        keys_sorted.sort_by(|a, b| a.0.cmp(&b.0));
        for (id, strokes) in keys_sorted {
            if self.bindings.iter().any(|r| r.shortcut_id.as_deref() == Some(id.as_str())) {
                continue;
            }
            if strokes.is_empty() {
                self.bindings.push(KeybindingRule {
                    shortcut_id: Some(id),
                    chord: TriggerChord::Keys(String::new()),
                    when: None,
                    target: None,
                });
            } else {
                for raw in strokes {
                    if let Some(chord) = TriggerChord::parse_str(&raw) {
                        self.bindings.push(KeybindingRule {
                            shortcut_id: Some(id.clone()),
                            chord,
                            when: None,
                            target: Some(BindingTarget::simple(id.clone())),
                        });
                    }
                }
            }
        }
    }

    /// Effective custom key list for a built-in `shortcut_id`, if overridden in `bindings`.
    pub fn override_keys_for(&self, shortcut_id: &str) -> Option<Vec<String>> {
        let mut matched = false;
        let mut out = Vec::new();
        for rule in &self.bindings {
            if rule.shortcut_id.as_deref() == Some(shortcut_id) {
                matched = true;
                if rule.target.is_some() {
                    let s = rule.chord.as_str();
                    if !s.is_empty() {
                        out.push(s.to_string());
                    }
                }
            }
        }
        matched.then_some(out)
    }

    /// Replace all override rules for `shortcut_id` with `keys` (empty slice = explicitly unbound).
    pub fn set_shortcut_override(&mut self, shortcut_id: &str, keys: Vec<String>) {
        self.clear_shortcut_override(shortcut_id);
        if keys.is_empty() {
            self.bindings.push(KeybindingRule {
                shortcut_id: Some(shortcut_id.to_string()),
                chord: TriggerChord::Keys(String::new()),
                when: None,
                target: None,
            });
            return;
        }
        let mut seen = HashSet::new();
        for raw in keys {
            if let Some(chord) = TriggerChord::parse_str(&raw) {
                if seen.insert(chord.clone()) {
                    self.bindings.push(KeybindingRule {
                        shortcut_id: Some(shortcut_id.to_string()),
                        chord,
                        when: None,
                        target: Some(BindingTarget::simple(shortcut_id)),
                    });
                }
            }
        }
    }

    pub fn clear_shortcut_override(&mut self, shortcut_id: &str) {
        self.bindings.retain(|r| r.shortcut_id.as_deref() != Some(shortcut_id));
    }

    pub fn clear_all_shortcut_overrides(&mut self) {
        self.bindings.retain(|r| r.shortcut_id.is_none());
    }

    pub fn has_shortcut_overrides(&self) -> bool {
        self.bindings.iter().any(|r| r.shortcut_id.is_some())
    }

    /// Reconstruct a legacy-compatible map of overridden shortcut ids -> key strings.
    pub fn shortcut_overrides_map(&self) -> HashMap<String, Vec<String>> {
        let mut map: HashMap<String, Vec<String>> = HashMap::new();
        for rule in &self.bindings {
            let Some(id) = rule.shortcut_id.as_deref() else { continue };
            let entry = map.entry(id.to_string()).or_default();
            if rule.target.is_some() {
                let s = rule.chord.as_str();
                if !s.is_empty() && !entry.iter().any(|k| k == s) {
                    entry.push(s.to_string());
                }
            }
        }
        map
    }

    /// Whether the window should be dark, from the theme mode (`forced_dark`
    /// overrides the system appearance when `self.theme` is `System`).
    pub fn is_dark(&self, appearance: gpui::WindowAppearance, forced_dark: Option<bool>) -> bool {
        self.theme
            .forced_dark()
            .or(forced_dark)
            .unwrap_or(matches!(appearance, gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark))
    }

    /// Next explicit light/dark mode when toggling from the current effective appearance.
    /// In `System` mode this inverts the window's actual light/dark state while preserving
    /// `light_theme` and `dark_theme`.
    pub fn toggled_theme(&self, appearance: gpui::WindowAppearance, forced_dark: Option<bool>) -> ThemeMode {
        if self.is_dark(appearance, forced_dark) {
            ThemeMode::Light
        } else {
            ThemeMode::Dark
        }
    }

    /// The theme choices as plain data for `ThemeRegistry::resolve`.
    pub fn theme_options(&self, appearance: gpui::WindowAppearance, forced_dark: Option<bool>) -> ThemeOptions<'_> {
        let dark = self.is_dark(appearance, forced_dark);
        ThemeOptions {
            theme: if dark { &self.dark_theme } else { &self.light_theme },
            dark,
            accent: &self.accent,
            ui_font: &self.fonts.ui,
            content_font: &self.fonts.content,
            heading_font: &self.fonts.heading,
            mono_font: &self.fonts.mono,
            ui_size: self.fonts.ui_size,
            content_size: self.fonts.content_size,
            math_font: self.math_font,
        }
    }

    pub fn author_name(&self, host: &dyn PlatformHost) -> String {
        let name = self.author.name.trim();
        if name.is_empty() {
            host.full_user_name()
        } else {
            name.to_string()
        }
    }

    /// Configured sidebar width clamped to `[180*k, 380*k]` and `<= 40%` of `window_width`.
    pub fn effective_sidebar_width(&self, ui_scale: f32, window_width: f32) -> f32 {
        ui_effective_sidebar_width(self.sidebar_width, ui_scale, window_width)
    }

    /// Effective global OS shortcut for Quick Capture on `os`, or `None` when disabled/unsupported.
    pub fn effective_quick_capture_hotkey(&self, os: Os) -> Option<String> {
        match self.quick_capture_hotkey.as_deref() {
            None => default_quick_capture_hotkey(os).map(str::to_string),
            Some(raw) if raw.trim().is_empty() => None,
            Some(raw) => match TriggerChord::parse_str(raw) {
                Some(TriggerChord::Keys(s)) if !s.is_empty() && !s.contains(' ') => Some(s),
                _ => None,
            },
        }
    }
}

/// Platform default global OS shortcut for Quick Capture.
pub const fn default_quick_capture_hotkey(os: Os) -> Option<&'static str> {
    match os {
        Os::Mac => Some("cmd-shift-space"),
        Os::Windows | Os::Linux => Some("ctrl-shift-space"),
        Os::Web => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flowie_ui::config::{clamp_sidebar_width, BASE_LINE_H};

    #[test]
    fn sidebar_sections_stay_folded_across_a_restart() {
        let cfg = AppConfig { sidebar_starred_collapsed: true, ..AppConfig::default() };
        let reloaded = AppConfig::from_json_str(&serde_json::to_string(&cfg).unwrap()).unwrap();
        assert!(reloaded.sidebar_starred_collapsed && !reloaded.sidebar_outline_collapsed);
        // Settings saved before the sections could fold open with both shown.
        let old = AppConfig::from_json_str("{}").unwrap();
        assert!(!old.sidebar_starred_collapsed && !old.sidebar_outline_collapsed);
    }

    #[test]
    fn the_agent_image_folder_keeps_its_bookmark() {
        let folder = AgentFolder::new("/Users/me/Pictures".into(), &[0, 0xab, 0x7f]);
        assert_eq!(folder.bookmark, "00ab7f");
        let cfg = AppConfig { agent_image_folder: Some(folder.clone()), ..AppConfig::default() };
        let reloaded = AppConfig::from_json_str(&serde_json::to_string(&cfg).unwrap()).unwrap();
        assert_eq!(reloaded.agent_image_folder.as_ref().map(AgentFolder::bookmark_bytes), Some(vec![0, 0xab, 0x7f]));
        assert!(!serde_json::to_string(&AppConfig::default()).unwrap().contains("agent_image_folder"));
    }

    #[test]
    fn agent_instructions_default_round_trip_and_normalize() {
        let old = AppConfig::from_json_str("{}").unwrap();
        assert!(old.agent_instructions.is_empty());
        assert!(!serde_json::to_string(&old).unwrap().contains("agent_instructions"));

        let text = "先读 Inbox。\nAsk before deleting #archive.";
        let cfg = AppConfig { agent_instructions: text.into(), ..AppConfig::default() };
        let saved = serde_json::to_string(&cfg).unwrap();
        assert!(saved.contains("agent_instructions"));
        let reloaded = AppConfig::from_json_str(&saved).unwrap();
        assert_eq!(reloaded.agent_instructions, text);

        assert_eq!(normalized_agent_instructions("   \n\t  "), None);
        assert_eq!(normalized_agent_instructions("  Keep concise.\n"), Some("Keep concise.".into()));

        let long = "汉".repeat(MAX_AGENT_INSTRUCTIONS_CHARS + 50);
        let normalized = normalized_agent_instructions(&long).unwrap();
        assert_eq!(normalized.chars().count(), MAX_AGENT_INSTRUCTIONS_CHARS);
    }

    #[test]
    fn mcp_http_config_defaults_round_trip_and_redacts_tokens_in_debug() {
        let def = AppConfig::default();
        let def_json = serde_json::to_string(&def).unwrap();
        assert!(!def_json.contains("agent_http"));
        assert!(!def_json.contains("agent_remote_servers"));
        assert_eq!(def.agent_http.bind_host(), "127.0.0.1");
        assert!(!def.agent_http.enabled);
        assert!(!def.agent_http.allow_remote);

        let token = generate_mcp_http_token();
        assert_eq!(token.len(), 64);
        assert!(token.bytes().all(|b| b.is_ascii_hexdigit()));

        let cfg = AppConfig {
            agent_http: McpHttpConfig {
                enabled: true,
                port: 39000,
                allow_remote: true,
                token: token.clone(),
                allowed_origins: vec!["https://claude.ai".into()],
            },
            agent_remote_servers: vec![McpRemoteEndpoint {
                name: "Docs".into(),
                url: "https://mcp.example.com/mcp".into(),
                bearer_token: "super-secret-remote".into(),
                enabled: true,
            }],
            ..AppConfig::default()
        };
        let dbg = format!("{:?}", cfg);
        assert!(!dbg.contains(&token), "server token must never appear in Debug output");
        assert!(!dbg.contains("super-secret-remote"), "remote token must never appear in Debug output");
        assert!(dbg.contains("<redacted>"));

        let saved = serde_json::to_string(&cfg).unwrap();
        let reloaded = AppConfig::from_json_str(&saved).unwrap();
        assert_eq!(reloaded.agent_http, cfg.agent_http);
        assert_eq!(reloaded.agent_remote_servers, cfg.agent_remote_servers);
    }

    /// Every setting 1.2.3 wrote, none at its default: upgrading must neither drop nor change one.
    #[test]
    fn settings_from_1_2_3_survive_a_rewrite() {
        let old = serde_json::json!({
            "theme": "dark", "light_theme": "my-paper", "dark_theme": "my-night", "accent": "#336699",
            "fonts": { "ui": "Inter", "content": "Songti SC", "mono": "Menlo", "ui_size": 14, "content_size": 17 },
            "themes": [{ "id": "my-paper", "name": "My Paper", "colors": { "bg": "#fffef8" }, "unknown": [1, 2] }],
            "bindings": [
                { "shortcut_id": "toggle_completed", "chord": "cmd-d", "when": "Outline", "target": { "kind": "command", "id": "outline.toggle_completed" } },
                { "shortcut_id": "bold", "chord": "cmd-b" }
            ],
            "quick_capture_hotkey": "",
            "author": { "id": "8c0e8f5e-7d1c-4f0c-9a43-0d6f2f5d0a11", "name": "Me" },
            "agent": "read-write", "agent_follow_edits": false,
            "agent_image_folder": { "path": "/Users/me/Pictures", "bookmark": "00ab7f" },
            "content_width": "full", "line_spacing": "relaxed", "math_align": "left",
            "sidebar_open": true, "sidebar_width": 300, "sidebar_starred_collapsed": true, "sidebar_outline_collapsed": true,
            "language": "zh-CN", "smooth_scroll": false, "seen_version": "1.2.3", "whats_new_after_updates": false,
            "auto_check_updates": false, "update_prereleases": true, "skipped_update_version": "1.2.2",
            "close_action": "tray", "paragraph_enter": "split", "typewriter_mode": true,
            "sync": { "enabled": true, "icloud": false, "server": "https://sync.example.com", "token": "secret" }
        });
        let cfg = AppConfig::from_json_str(&old.to_string()).unwrap();
        let mut saved = serde_json::to_value(&cfg).unwrap();
        // Added since, each at its default.
        assert_eq!(saved.as_object_mut().unwrap().remove("startup_page"), Some("resume".into()));
        assert_eq!(saved["fonts"].as_object_mut().unwrap().remove("heading"), Some("".into()));
        assert_eq!(saved.as_object_mut().unwrap().remove("sidebar_landscape"), Some(true.into()));
        assert_eq!(saved, old);
    }

    #[test]
    fn legacy_keys_migrate_into_unified_rules() {
        let raw = r#"{"keys":{"bold":["cmd-b"],"italic":[],"page-back":["mouse-back","cmd-alt-left"]}}"#;
        let cfg = AppConfig::from_json_str(raw).unwrap();
        assert_eq!(cfg.override_keys_for("bold"), Some(vec!["cmd-b".to_string()]));
        assert_eq!(cfg.override_keys_for("italic"), Some(Vec::new()));
        assert_eq!(cfg.override_keys_for("page-back"), Some(vec!["mouse-back".to_string(), "cmd-alt-left".to_string()]));
        assert_eq!(cfg.override_keys_for("undo"), None);

        // Re-serializing stores unified `bindings` without legacy `keys`.
        let saved = serde_json::to_string(&cfg).unwrap();
        assert!(!saved.contains("\"keys\""), "{saved}");
        let reloaded = AppConfig::from_json_str(&saved).unwrap();
        assert_eq!(reloaded.bindings, cfg.bindings);
    }

    #[test]
    fn startup_page_defaults_to_resume_and_round_trips() {
        let legacy: AppConfig = serde_json::from_str("{}").unwrap();
        assert_eq!(legacy.startup_page, StartupPage::Resume);
        for choice in [StartupPage::Home, StartupPage::Today, StartupPage::Pinned("123".into())] {
            let cfg = AppConfig { startup_page: choice.clone(), ..AppConfig::default() };
            let after: AppConfig = serde_json::from_str(&serde_json::to_string(&cfg).unwrap()).unwrap();
            assert_eq!(after.startup_page, choice);
        }
    }

    #[test]
    fn close_action_defaults_to_ask_and_round_trips() {
        let cfg = AppConfig::from_json_str("{}").unwrap();
        assert_eq!(cfg.close_action, CloseAction::Ask);
        for (raw, expected) in [("\"ask\"", CloseAction::Ask), ("\"tray\"", CloseAction::Tray), ("\"quit\"", CloseAction::Quit)] {
            let parsed: CloseAction = serde_json::from_str(raw).unwrap();
            assert_eq!(parsed, expected);
            assert_eq!(serde_json::to_string(&parsed).unwrap(), raw);
        }
    }

    #[test]
    fn decide_close_respects_platform_setting_and_tray_availability() {
        for action in CloseAction::ALL {
            assert_eq!(decide_close(Os::Mac, action, true), CloseDecision::Quit);
            assert_eq!(decide_close(Os::Mac, action, false), CloseDecision::Quit);
        }
        for os in [Os::Windows, Os::Linux] {
            assert_eq!(decide_close(os, CloseAction::Ask, true), CloseDecision::Ask);
            assert_eq!(decide_close(os, CloseAction::Tray, true), CloseDecision::HideToTray);
            assert_eq!(decide_close(os, CloseAction::Quit, true), CloseDecision::Quit);
            for action in CloseAction::ALL {
                assert_eq!(decide_close(os, action, false), CloseDecision::Quit);
            }
        }
    }

    #[test]
    fn appearance_settings_default_and_round_trip() {
        let cfg = AppConfig::from_json_str("{}").unwrap();
        assert_eq!(cfg.fonts, FontConfig::default());
        assert!(cfg.themes.is_empty());
        assert!(!serde_json::to_string(&cfg).unwrap().contains("\"themes\""));

        let raw = r#"{"theme":"dark","dark_theme":"midnight","fonts":{"content":"Georgia","content_size":18},"themes":[{"id":"x"}]}"#;
        let cfg = AppConfig::from_json_str(raw).unwrap();
        let opts = cfg.theme_options(gpui::WindowAppearance::Light, None);
        assert!(opts.dark);
        assert_eq!(opts.theme, "midnight");
        assert_eq!((opts.content_font, opts.content_size, opts.ui_size), ("Georgia", 18, 0));
        let again = AppConfig::from_json_str(&serde_json::to_string(&cfg).unwrap()).unwrap();
        assert_eq!(again, cfg);

        let sys_cfg = AppConfig::default();
        assert!(!sys_cfg.is_dark(gpui::WindowAppearance::Light, None));
        assert!(sys_cfg.is_dark(gpui::WindowAppearance::Dark, None));
        assert!(sys_cfg.is_dark(gpui::WindowAppearance::Light, Some(true)));
        assert!(!sys_cfg.is_dark(gpui::WindowAppearance::Dark, Some(false)));
        let light_cfg = AppConfig { theme: ThemeMode::Light, ..AppConfig::default() };
        assert!(!light_cfg.is_dark(gpui::WindowAppearance::Dark, Some(true)));
    }

    #[test]
    fn toggled_theme_inverts_effective_appearance_and_preserves_selected_themes() {
        let mut cfg = AppConfig {
            theme: ThemeMode::System,
            light_theme: "celadon-light".into(),
            dark_theme: "tokyonight".into(),
            ..AppConfig::default()
        };

        assert_eq!(cfg.toggled_theme(gpui::WindowAppearance::Light, None), ThemeMode::Dark);
        assert_eq!(cfg.toggled_theme(gpui::WindowAppearance::VibrantLight, None), ThemeMode::Dark);
        assert_eq!(cfg.toggled_theme(gpui::WindowAppearance::Dark, None), ThemeMode::Light);
        assert_eq!(cfg.toggled_theme(gpui::WindowAppearance::VibrantDark, None), ThemeMode::Light);
        assert_eq!(cfg.toggled_theme(gpui::WindowAppearance::Light, Some(true)), ThemeMode::Light);
        assert_eq!(cfg.toggled_theme(gpui::WindowAppearance::Dark, Some(false)), ThemeMode::Dark);

        cfg.theme = cfg.toggled_theme(gpui::WindowAppearance::Light, None);
        assert_eq!(cfg.theme, ThemeMode::Dark);
        let dark_opts = cfg.theme_options(gpui::WindowAppearance::Light, None);
        assert!(dark_opts.dark);
        assert_eq!(dark_opts.theme, "tokyonight");

        cfg.theme = cfg.toggled_theme(gpui::WindowAppearance::Light, None);
        assert_eq!(cfg.theme, ThemeMode::Light);
        let light_opts = cfg.theme_options(gpui::WindowAppearance::Dark, None);
        assert!(!light_opts.dark);
        assert_eq!(light_opts.theme, "celadon-light");
        assert_eq!(cfg.light_theme, "celadon-light");
        assert_eq!(cfg.dark_theme, "tokyonight");
    }

    #[test]
    fn editor_enums_default_and_round_trip() {
        let cfg = AppConfig::from_json_str("{}").unwrap();
        assert_eq!(cfg.paragraph_enter, ParagraphEnter::Newline);
        assert_eq!(ParagraphEnter::parse_id("split"), ParagraphEnter::Split);
        assert_eq!(ParagraphEnter::parse_id("newline"), ParagraphEnter::Newline);
        assert_eq!(cfg.content_width, ContentWidth::Medium);
        assert_eq!(cfg.line_spacing, LineSpacing::Normal);
        assert_eq!(cfg.math_align, MathAlign::Center);
        for (raw, expected) in [("\"center\"", MathAlign::Center), ("\"left\"", MathAlign::Left)] {
            let parsed: MathAlign = serde_json::from_str(raw).unwrap();
            assert_eq!(parsed, expected);
            assert_eq!(serde_json::to_string(&parsed).unwrap(), raw);
        }
        assert_eq!(LineSpacing::Normal.line_h(), BASE_LINE_H);
        assert!(LineSpacing::Wide.line_h() > LineSpacing::Normal.line_h());
        assert!(LineSpacing::Relaxed.line_h() > LineSpacing::Wide.line_h());
    }

    #[test]
    fn math_font_preference_defaults_round_trips_and_preserves_other_fields() {
        assert_eq!(AppConfig::from_json_str("{}").unwrap().math_font, MathFontChoice::Classic);
        assert_eq!(AppConfig::from_json_str(r#"{"math_font":"katex_classic"}"#).unwrap().math_font, MathFontChoice::Classic);
        for font in MathFontChoice::ALL {
            let cfg = AppConfig { math_font: font, ..AppConfig::default() };
            let json = serde_json::to_value(&cfg).unwrap();
            if font == MathFontChoice::Classic {
                assert!(json.get("math_font").is_none());
            } else {
                assert_eq!(json["math_font"], font.id());
            }
            let restored = AppConfig::from_json_str(&json.to_string()).unwrap();
            assert_eq!(restored.math_font, font);
            assert_eq!(restored.theme_options(gpui::WindowAppearance::Light, None).math_font, font);
        }
        for invalid in [r#""future-math-font""#, "null", "123"] {
            let raw = format!(r#"{{"math_font":{invalid},"language":"zh-CN","math_align":"left"}}"#);
            let cfg = AppConfig::from_json_str(&raw).unwrap();
            assert_eq!(cfg.math_font, MathFontChoice::Classic);
            assert_eq!(cfg.language, "zh-CN");
            assert_eq!(cfg.math_align, MathAlign::Left);
        }
    }

    #[test]
    fn quick_capture_hotkey_defaults_disables_and_round_trips() {
        let mut cfg = AppConfig::from_json_str("{}").unwrap();
        assert_eq!(cfg.effective_quick_capture_hotkey(Os::Mac).as_deref(), Some("cmd-shift-space"));
        assert_eq!(cfg.effective_quick_capture_hotkey(Os::Windows).as_deref(), Some("ctrl-shift-space"));
        assert_eq!(cfg.effective_quick_capture_hotkey(Os::Linux).as_deref(), Some("ctrl-shift-space"));
        assert_eq!(cfg.effective_quick_capture_hotkey(Os::Web), None);
        assert!(!serde_json::to_string(&cfg).unwrap().contains("quick_capture_hotkey"));

        cfg.quick_capture_hotkey = Some(String::new());
        assert_eq!(cfg.effective_quick_capture_hotkey(Os::Mac), None);
        let disabled = AppConfig::from_json_str(&serde_json::to_string(&cfg).unwrap()).unwrap();
        assert_eq!(disabled.quick_capture_hotkey.as_deref(), Some(""));
        assert_eq!(disabled.effective_quick_capture_hotkey(Os::Mac), None);

        cfg.quick_capture_hotkey = Some("shift-alt-n".into());
        assert_eq!(cfg.effective_quick_capture_hotkey(Os::Mac).as_deref(), Some("alt-shift-n"));
    }

    #[test]
    fn sidebar_settings_default_round_trip_and_clamp() {
        let cfg = AppConfig::from_json_str("{}").unwrap();
        assert!(!cfg.sidebar_open);
        assert_eq!(cfg.sidebar_width, 0);
        assert_eq!(cfg.effective_sidebar_width(1.0, 1200.0), 240.0);
        assert_eq!(cfg.effective_sidebar_width(1.0, 500.0), 200.0);

        let custom = AppConfig { sidebar_open: true, sidebar_width: 500, ..AppConfig::default() };
        let reloaded = AppConfig::from_json_str(&serde_json::to_string(&custom).unwrap()).unwrap();
        assert!(reloaded.sidebar_open);
        assert_eq!(reloaded.sidebar_width, 500);
        assert_eq!(reloaded.effective_sidebar_width(1.0, 1200.0), 380.0);
        assert_eq!(reloaded.effective_sidebar_width(1.5, 2000.0), 570.0);
        assert_eq!(clamp_sidebar_width(100.0, 1.0, 1200.0), 180.0);
    }

    #[test]
    fn update_settings_default_and_round_trip() {
        let cfg = AppConfig::from_json_str("{}").unwrap();
        assert!(cfg.auto_check_updates);
        assert_eq!(
            cfg.update_prereleases,
            flowie_ui::build_info::official_prerelease(flowie_ui::build_info::running_version()) == Some(true)
        );
        assert!(!AppConfig::from_json_str(r#"{"update_prereleases":false}"#).unwrap().update_prereleases);
        assert!(cfg.skipped_update_version.is_empty());
        assert!(!serde_json::to_string(&cfg).unwrap().contains("skipped_update_version"));

        let raw = r#"{"auto_check_updates":false,"update_prereleases":true,"skipped_update_version":"1.2.3"}"#;
        let parsed = AppConfig::from_json_str(raw).unwrap();
        assert!(!parsed.auto_check_updates);
        assert!(parsed.update_prereleases);
        assert_eq!(parsed.update_channel(), flowie_ui::build_info::UpdateChannel::Rc);
        let mut nightly = parsed.clone();
        nightly.set_update_channel(flowie_ui::build_info::UpdateChannel::Nightly);
        assert!(!nightly.update_prereleases);
        assert_eq!(
            AppConfig::from_json_str(&serde_json::to_string(&nightly).unwrap()).unwrap().update_channel(),
            flowie_ui::build_info::UpdateChannel::Nightly
        );
        nightly.set_update_channel(flowie_ui::build_info::UpdateChannel::Stable);
        assert!(!nightly.update_nightly && !nightly.update_prereleases);
        assert_eq!(parsed.skipped_update_version, "1.2.3");
        assert_eq!(AppConfig::from_json_str(&serde_json::to_string(&parsed).unwrap()).unwrap(), parsed);
    }
}
