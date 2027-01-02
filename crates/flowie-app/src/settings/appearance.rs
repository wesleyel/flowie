//! Appearance settings tab: projects color scheme, theme galleries, accent,
//! installed fonts, and UI/content sizes into
//! [`flowie_ui::components::settings::AppearanceTabProps`].

use std::rc::Rc;

use gpui::{font, px, AnyElement, App, Context, SharedString, TextRun, TextSystem, Window, WindowTextSystem};

use crate::actions::keymap;
use crate::config::AppConfig;
use crate::settings::SettingsPage;
use flowie_ui::components::settings::{
    font_picker_id, next_font_index, theme_mode_id, AppearanceTabIntent, AppearanceTabProps, CustomThemesRowProps, FontPickerProps,
    SizeStepperProps, ThemeSample,
};
use flowie_ui::components::Choice;
use flowie_ui::config::{FontRole, ThemeMode};
use flowie_ui::i18n::{self, t};
use flowie_ui::platform;
use flowie_ui::ui::theme::{
    ActiveTheme, ThemeRegistry, ACCENTS, CONTENT_SIZES, DEFAULT_CONTENT_SIZE, DEFAULT_DARK, DEFAULT_LIGHT, DEFAULT_UI_SIZE, UI_SIZES,
};

/// How a font family reads in a picker: platform aliases such as `.SystemUIFont`
/// show as "System".
fn font_label(family: &str) -> SharedString {
    if family.starts_with('.') {
        t!("settings.appearance.font.system").into()
    } else {
        family.to_string().into()
    }
}

/// Code fonts must provide one positive, constant advance for every printable
/// ASCII character. At 1024 px/em, 0.25 px permits backend rounding without
/// treating visibly different widths as equal. Probe common proportional
/// outliers first, then punctuation and the remaining characters.
fn fixed_ascii_advances(mut measure: impl FnMut(char) -> Option<f32>) -> bool {
    let Some(cell) = measure('0').filter(|width| width.is_finite() && *width > 0.0) else { return false };
    ['i', 'W', 'm', ' ']
        .into_iter()
        .chain(' '..='~')
        .all(|ch| measure(ch).is_some_and(|width| width.is_finite() && width > 0.0 && (width - cell).abs() <= 0.25))
}

/// Verify the actual selected regular face rather than its advertised family
/// name. Do not mistake GPUI's default-family fallback or a .notdef glyph for
/// a successful match. Non-ASCII coverage is intentionally not a criterion:
/// CJK has legitimate double-width cells, and the renderer may use fallback
/// faces for characters outside a font's repertoire.
fn is_code_font(text_system: &std::sync::Arc<TextSystem>, family: &str) -> bool {
    let face = font(family.to_owned());
    let id = text_system.resolve_font(&face);
    if !text_system.get_font_for_id(id).is_some_and(|resolved| resolved.family.eq_ignore_ascii_case(family)) {
        return false;
    }
    if !fixed_ascii_advances(|ch| text_system.advance(id, px(1024.), ch).ok().map(|size| f32::from(size.width))) {
        return false;
    }

    // DirectWrite can return glyph ID zero for a missing character, whose
    // .notdef advance alone may be the expected cell width. Shape a single
    // ASCII specimen to verify every character resolves in the same face and
    // has a nonzero glyph ID, without relying on fallback glyph measurements.
    let mut specimen = String::from("! ");
    specimen.extend('"'..='~');
    let text_system = WindowTextSystem::new(text_system.clone());
    let shape = |text: &str| {
        let runs = [TextRun { len: text.len(), font: face.clone(), ..TextRun::default() }];
        text_system.layout_line(text, px(1024.), &runs, None)
    };
    let layout = shape(&specimen);
    let mut seen = [false; 95];
    let all_direct = layout.runs.iter().all(|run| {
        run.font_id == id
            && run.glyphs.iter().all(|glyph| {
                if glyph.id.0 == 0 || glyph.index >= seen.len() {
                    return false;
                }
                seen[glyph.index] = true;
                true
            })
    });
    if all_direct && seen.into_iter().all(|present| present) {
        return true;
    }

    // A legitimate coding-ligature face can shape adjacent ASCII characters
    // (e.g. <=>) into a single cluster. Retry individually rather than
    // reporting it as non-monospace. Keep space internal so whitespace-only
    // layout optimizations cannot hide its glyph.
    (' '..='~').all(|ch| {
        let mut bytes = [0; 4];
        let (text, index) = if ch == ' ' { ("! !", 1) } else { (&*ch.encode_utf8(&mut bytes), 0) };
        let layout = shape(text);
        layout.runs.iter().all(|run| run.font_id == id && run.glyphs.iter().all(|glyph| glyph.id.0 != 0))
            && layout.runs.iter().flat_map(|run| run.glyphs.iter()).any(|glyph| glyph.index == index)
    })
}

pub(super) fn outline_size_hint(cfg: &AppConfig, os: platform::Os, wheel: bool) -> String {
    let mut hint = t!("settings.appearance.size.content.hint").to_owned();
    let shortcut = |id| keymap::shortcut_text_on(os, id, cfg);
    let keys = [
        shortcut("outline-text-increase").map(|key| t!("settings.appearance.size.content.increase", key = key)),
        shortcut("outline-text-decrease").map(|key| t!("settings.appearance.size.content.decrease", key = key)),
        shortcut("outline-text-reset").map(|key| t!("settings.appearance.size.content.reset", key = key)),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>();
    if !keys.is_empty() {
        hint.push('\n');
        let keys = keys.join(t!("settings.appearance.size.content.separator"));
        hint.push_str(&t!("settings.appearance.size.content.keys", keys = keys));
    }
    if wheel {
        hint.push('\n');
        hint.push_str(t!("outline.resize_with_wheel"));
    }
    hint
}

impl SettingsPage {
    pub(super) fn render_appearance(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let cfg = self.config.read(cx).config().clone();
        let caps = platform::host(cx).capabilities().clone();

        let theme_mode_choices = [
            (ThemeMode::System, t!("settings.appearance.theme.system")),
            (ThemeMode::Light, t!("settings.appearance.theme.light")),
            (ThemeMode::Dark, t!("settings.appearance.theme.dark")),
        ]
        .into_iter()
        .map(|(m, label)| Choice::new(theme_mode_id(m), label))
        .collect();

        let light_themes = self.project_theme_samples(false, &cfg.light_theme, cx);
        let dark_themes = self.project_theme_samples(true, &cfg.dark_theme, cx);

        let custom_themes = caps.supports_reveal_in_file_manager.then(|| CustomThemesRowProps {
            label: t!("settings.appearance.custom_themes.label").into(),
            hint: t!("settings.appearance.custom_themes.hint").into(),
            errors_heading: t!("settings.appearance.custom_themes.errors").into(),
            errors: ThemeRegistry::global(cx).errors.clone(),
            new_button_label: t!("settings.appearance.custom_themes.new").into(),
        });

        let (accent_selected, accent_choices) = self.project_accent_choices(&cfg.accent, cx);

        let ui_font = self.project_font_picker(
            FontRole::Ui,
            t!("settings.appearance.font.ui.label").into(),
            Some(t!("settings.appearance.font.ui.hint").into()),
            &cfg.fonts.ui,
            theme.fonts.ui,
            cx,
        );
        let content_font = self.project_font_picker(
            FontRole::Content,
            t!("settings.appearance.font.content.label").into(),
            Some(t!("settings.appearance.font.content.hint").into()),
            &cfg.fonts.content,
            theme.fonts.content,
            cx,
        );
        let heading_font = self.project_font_picker(
            FontRole::Heading,
            t!("settings.appearance.font.heading.label").into(),
            Some(t!("settings.appearance.font.heading.hint").into()),
            &cfg.fonts.heading,
            theme.fonts.heading,
            cx,
        );
        let mono_font = self.project_font_picker(
            FontRole::Mono,
            t!("settings.appearance.font.mono.label").into(),
            Some(t!("settings.appearance.font.mono.hint").into()),
            &cfg.fonts.mono,
            theme.fonts.mono,
            cx,
        );

        let ui_size_shown = if cfg.fonts.ui_size == 0 { DEFAULT_UI_SIZE as u8 } else { cfg.fonts.ui_size };
        let content_size_shown = if cfg.fonts.content_size == 0 { DEFAULT_CONTENT_SIZE as u8 } else { cfg.fonts.content_size };

        let entity = cx.entity();
        AppearanceTabProps {
            theme_group_title: t!("settings.appearance.group.theme").into(),
            theme_mode_label: t!("settings.appearance.theme.label").into(),
            theme_mode_hint: t!("settings.appearance.theme.hint", os = caps.os_display_name).into(),
            theme_mode: cfg.theme,
            theme_mode_choices,
            light_theme_label: t!("settings.appearance.light_theme.label").into(),
            light_themes,
            dark_theme_label: t!("settings.appearance.dark_theme.label").into(),
            dark_themes,
            custom_themes,
            accent_label: t!("settings.appearance.accent.label").into(),
            accent_hint: t!("settings.appearance.accent.hint").into(),
            accent_selected,
            accent_choices,
            landscape_label: t!("settings.appearance.landscape.label").into(),
            landscape_hint: t!("settings.appearance.landscape.hint").into(),
            landscape: cfg.sidebar_landscape,
            text_group_title: t!("settings.appearance.group.text").into(),
            ui_font,
            ui_size: SizeStepperProps {
                label: t!("settings.appearance.size.ui.label").into(),
                hint: t!("settings.appearance.size.ui.hint").into(),
                shown: ui_size_shown,
                changed: cfg.fonts.ui_size != 0,
                range: UI_SIZES,
            },
            content_font,
            content_size: SizeStepperProps {
                label: t!("settings.appearance.size.content.label").into(),
                hint: outline_size_hint(&cfg, caps.os, keymap::supports_outline_ctrl_wheel(cx.platform_info())).into(),
                shown: content_size_shown,
                changed: cfg.fonts.content_size != 0,
                range: CONTENT_SIZES,
            },
            heading_font,
            mono_font,
            open_select: self.open_select,
            font_search_field: self.font_search_field.clone(),
            font_cursor: self.font_cursor,
            font_scroll: &self.font_scroll,
            scroll: &self.scroll,
        }
        .paint(window, cx, move |intent, window, app| {
            entity.update(app, |this, cx| this.on_appearance_intent(intent, window, cx));
        })
    }

    fn on_appearance_intent(&mut self, intent: AppearanceTabIntent, window: &mut Window, cx: &mut Context<Self>) {
        match intent {
            AppearanceTabIntent::ToggleSelect(id) => self.toggle_select(id, window, cx),
            AppearanceTabIntent::DismissSelect => {
                self.open_select = None;
                cx.notify();
            }
            AppearanceTabIntent::SetThemeMode(next) => {
                self.open_select = None;
                self.config.update(cx, |store, cx| store.update_mut(cx, |c| c.theme = next));
                cx.notify();
            }
            AppearanceTabIntent::SelectLightTheme(id) => {
                let value = if id == DEFAULT_LIGHT { String::new() } else { id.to_string() };
                self.config.update(cx, |store, cx| store.update_mut(cx, |c| c.light_theme = value.clone()));
            }
            AppearanceTabIntent::SelectDarkTheme(id) => {
                let value = if id == DEFAULT_DARK { String::new() } else { id.to_string() };
                self.config.update(cx, |store, cx| store.update_mut(cx, |c| c.dark_theme = value.clone()));
            }
            AppearanceTabIntent::NewCustomTheme => self.new_custom_theme(cx),
            AppearanceTabIntent::SetAccent(name) => {
                self.open_select = None;
                let name = name.to_string();
                self.config.update(cx, |store, cx| store.update_mut(cx, |c| c.accent = name.clone()));
                cx.notify();
            }
            AppearanceTabIntent::ToggleLandscape => {
                self.config.update(cx, |store, cx| store.update_mut(cx, |c| c.sidebar_landscape = !c.sidebar_landscape));
                cx.notify();
            }
            AppearanceTabIntent::SetFont(role, family) => {
                self.open_select = None;
                self.set_font(role, &family, cx);
                cx.notify();
            }
            AppearanceTabIntent::ResetFont(role) => self.set_font(role, "", cx),
            AppearanceTabIntent::SetUiSize(v) => {
                self.config.update(cx, |store, cx| store.update_mut(cx, |c| c.fonts.ui_size = v));
            }
            AppearanceTabIntent::ResetUiSize => {
                self.config.update(cx, |store, cx| store.update_mut(cx, |c| c.fonts.ui_size = 0));
            }
            AppearanceTabIntent::SetContentSize(v) => {
                self.config.update(cx, |store, cx| store.update_mut(cx, |c| c.fonts.content_size = v));
            }
            AppearanceTabIntent::ResetContentSize => {
                self.config.update(cx, |store, cx| store.update_mut(cx, |c| c.fonts.content_size = 0));
            }
        }
    }

    /// Add a theme to `settings.json` that copies the current one with every field
    /// written out, switch to it, and open the file so it can be edited live.
    fn new_custom_theme(&mut self, cx: &mut Context<Self>) {
        let (base, dark) = (cx.theme().id, cx.theme().dark);
        let registry = ThemeRegistry::global(cx);
        let (id, name) = (1..)
            .map(|n| if n == 1 { ("custom".to_string(), "Custom".to_string()) } else { (format!("custom-{n}"), format!("Custom {n}")) })
            .find(|(id, _)| registry.find(id).is_none())
            .unwrap_or_default();
        let Some(template) = registry.template(base, &id, &name) else { return };
        self.config.update(cx, |store, cx| {
            store.update_mut(cx, |c| {
                c.themes.push(template.clone());
                if dark {
                    c.dark_theme = id.clone();
                } else {
                    c.light_theme = id.clone();
                }
            });
        });
        self.file_service.update(cx, |files, cx| files.flush_config_sync(cx));
        let path = self.file_service.read(cx).config_path().to_path_buf();
        platform::host(cx).open_file(&path, cx);
    }

    /// Preview sample entries for every registered theme of one appearance.
    /// The setting stays empty for the built-in default, so a later default change reaches the user.
    fn project_theme_samples(&self, dark: bool, current: &str, cx: &App) -> Vec<ThemeSample> {
        let registry = ThemeRegistry::global(cx);
        let default = if dark { DEFAULT_DARK } else { DEFAULT_LIGHT };
        let current = registry.find(current).filter(|e| e.dark == dark).map_or(default, |e| e.id);
        let slot_prefix = if dark { "dark" } else { "light" };
        registry
            .themes()
            .iter()
            .filter(|e| e.dark == dark)
            .map(|e| ThemeSample {
                id: SharedString::from(format!("theme-card-{slot_prefix}-{}", e.id)),
                key: e.id,
                name: e.name,
                swatch: e.swatch,
                eye_care: e.eye_care.then(|| t!("settings.appearance.eye_care")),
                selected: e.id == current,
            })
            .collect()
    }

    /// "Theme" (the theme's own accent) followed by the fixed accent choices.
    fn project_accent_choices(&self, accent: &str, cx: &App) -> (SharedString, Vec<Choice>) {
        let theme = cx.theme();
        let own = ThemeRegistry::global(cx).find(theme.id).map_or(theme.colors.accent, |e| e.swatch.accent);
        let fixed = ACCENTS.iter().map(|(name, light, dark)| {
            let color: gpui::Hsla = gpui::rgb(if theme.dark { *dark } else { *light }).into();
            Choice::new(*name, i18n::text(&format!("settings.appearance.accent.{}", name.to_lowercase()))).swatch(color)
        });
        let choices = std::iter::once(Choice::new("", t!("settings.appearance.accent.theme")).swatch(own)).chain(fixed).collect();
        let selected = if ACCENTS.iter().any(|(n, _, _)| *n == accent) { accent } else { "" };
        (selected.to_string().into(), choices)
    }

    // Pointer and keyboard selection must see the same sorted, capped list,
    // including the empty string that represents the system default.
    fn font_results(&mut self, role: FontRole, cx: &App) -> Vec<SharedString> {
        let query = self.font_search_field.read(cx).text().trim().to_lowercase();
        let names = self.installed_fonts(cx);
        let saved = self.config.read(cx).config().fonts.family(role).to_owned();
        let mut results: Vec<_> = query.is_empty().then(|| SharedString::from("")).into_iter().collect();

        // Preserve a legacy or unavailable code-font setting as an explicit
        // current choice. Never silently rewrite the preference on inspection.
        if role == FontRole::Mono
            && !saved.is_empty()
            && (query.is_empty() || saved.to_lowercase().contains(&query))
            && !self.verified_code_font(&saved, cx)
        {
            results.push(saved.clone().into());
        }
        results.extend(
            names
                .iter()
                .filter(|name| query.is_empty() || name.to_lowercase().contains(&query))
                .filter(|name| role != FontRole::Mono || self.verified_code_font(name, cx))
                .take(400)
                .cloned(),
        );
        results
    }

    fn verified_code_font(&mut self, family: &str, cx: &App) -> bool {
        let names = self.installed_fonts(cx);
        *self
            .mono_font_capabilities
            .entry(family.to_owned().into())
            .or_insert_with(|| names.iter().any(|name| name.as_ref() == family) && is_code_font(cx.text_system(), family))
    }

    /// Web registers its deferred bundled fonts after opening the first window.
    /// Keep a highlighted result tied to its family, not the old list position.
    #[cfg(target_arch = "wasm32")]
    pub(crate) fn refresh_bundled_font_names(&mut self, cx: &mut Context<Self>) {
        if self.font_names.is_none() {
            return;
        }
        let role = FontRole::ALL.into_iter().find(|role| self.open_select == Some(font_picker_id(*role)));
        let highlighted = role.and_then(|role| self.font_cursor.and_then(|index| self.font_results(role, cx).get(index).cloned()));
        self.font_names = None;
        self.mono_font_capabilities.clear();
        // No previous matches is not a highlighted choice. New matching
        // families are reachable with the next arrow key.
        self.font_cursor =
            role.and_then(|role| highlighted.and_then(|family| self.font_results(role, cx).iter().position(|name| *name == family)));
        if let Some(index) = self.font_cursor {
            self.font_scroll.scroll_to_item(index);
        }
        cx.notify();
    }

    pub(super) fn navigate_fonts(&mut self, backwards: Option<bool>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(role) = FontRole::ALL.into_iter().find(|role| self.open_select == Some(font_picker_id(*role))) else { return };
        let results = self.font_results(role, cx);
        if let Some(backwards) = backwards {
            let current = self.font_cursor.or_else(|| {
                let saved = self.config.read(cx).config().fonts.family(role);
                results.iter().position(|name| name.as_ref() == saved)
            });
            self.font_cursor = next_font_index(current, results.len(), backwards);
            if let Some(index) = self.font_cursor {
                self.font_scroll.scroll_to_item(index);
            }
        } else if let Some(family) = self.font_cursor.and_then(|i| results.get(i)) {
            self.open_select = None;
            self.set_font(role, family, cx);
            window.focus(&self.focus, cx);
        }
        cx.notify();
    }

    fn set_font(&mut self, role: FontRole, family: &str, cx: &mut Context<Self>) {
        if role == FontRole::Mono
            && !family.is_empty()
            && self.config.read(cx).config().fonts.family(role) != family
            && !self.verified_code_font(family, cx)
        {
            return;
        }
        let family = family.to_string();
        self.config.update(cx, |store, cx| store.update_mut(cx, |c| c.fonts.set_family(role, family.clone())));
    }

    fn project_font_picker(
        &mut self,
        role: FontRole,
        label: SharedString,
        hint: Option<SharedString>,
        chosen: &str,
        resolved: &'static str,
        cx: &App,
    ) -> FontPickerProps {
        let id = font_picker_id(role);
        let unverified = role == FontRole::Mono && !chosen.is_empty() && !self.verified_code_font(chosen, cx);
        let hint = if unverified {
            Some(format!("{}\n{}", hint.as_deref().unwrap_or(""), t!("settings.appearance.font.mono.unverified_hint")).into())
        } else {
            hint
        };
        let trigger_label = if chosen.is_empty() {
            SharedString::from(format!("{} ({})", t!("settings.appearance.font.default"), font_label(resolved)))
        } else {
            font_label(chosen)
        };
        let choices = if self.open_select == Some(id) {
            self.font_results(role, cx)
                .into_iter()
                .map(|name| {
                    if name.is_empty() {
                        Choice::new("", t!("settings.appearance.font.default")).font(resolved)
                    } else if unverified && name.as_ref() == chosen {
                        Choice::new(name.clone(), format!("{} ({})", name, t!("settings.appearance.font.mono.unverified"))).font(name)
                    } else {
                        Choice::new(name.clone(), name.clone()).font(name)
                    }
                })
                .collect()
        } else {
            Vec::new()
        };
        FontPickerProps {
            role,
            label,
            hint,
            chosen: chosen.to_string().into(),
            trigger_label,
            empty_label: t!("settings.appearance.font.none").into(),
            choices,
        }
    }

    fn installed_fonts(&mut self, cx: &App) -> Rc<Vec<SharedString>> {
        self.font_names
            .get_or_insert_with(|| {
                let mut names: Vec<String> = cx.text_system().all_font_names().into_iter().filter(|n| !n.starts_with('.')).collect();
                names.sort_by_key(|n| n.to_lowercase());
                names.dedup();
                Rc::new(names.into_iter().map(SharedString::from).collect())
            })
            .clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use platform::Os;

    #[test]
    fn fixed_ascii_metrics_reject_proportional_missing_zero_and_invalid_advances() {
        assert!(fixed_ascii_advances(|_| Some(600.0)));
        assert!(fixed_ascii_advances(|ch| Some(if ch == 'i' { 600.125 } else { 600.0 })));
        assert!(!fixed_ascii_advances(|ch| Some(if ch == 'W' { 700.0 } else { 600.0 })));
        assert!(!fixed_ascii_advances(|ch| (ch != '~').then_some(600.0)));
        assert!(!fixed_ascii_advances(|ch| Some(if ch == ' ' { 0.0 } else { 600.0 })));
        assert!(!fixed_ascii_advances(|ch| Some(if ch == '0' { f32::NAN } else { 600.0 })));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn code_font_filter_checks_real_bundled_faces() {
        use std::{borrow::Cow, sync::Arc};

        let text_system = Arc::new(TextSystem::new(gpui_platform::current_platform(true).text_system()));
        text_system
            .add_fonts(vec![
                Cow::Borrowed(include_bytes!("../../assets/web-fonts/LiberationMono-Regular.ttf")),
                Cow::Borrowed(include_bytes!("../../assets/web-fonts/IBMPlexSans-Regular.otf")),
            ])
            .unwrap();
        let names = text_system.all_font_names();
        assert!(names.iter().any(|name| name == "Liberation Mono"));
        assert!(names.iter().any(|name| name == "IBM Plex Sans"));
        assert!(is_code_font(&text_system, "Liberation Mono"));
        assert!(!is_code_font(&text_system, "IBM Plex Sans"));
        assert!(!is_code_font(&text_system, "Flowie Nonexistent Family For Test"));
    }

    #[gpui::test]
    fn role_filter_keeps_legacy_and_rejects_new_unverified_code_fonts(cx: &mut gpui::TestAppContext) {
        use crate::command_schema::SettingsTabId;
        use crate::services::{config_store::ConfigStore, file_service::FileService, session::DocumentSession};
        use flowie_core::Tree;
        use flowie_doc::Workspace;
        use gpui::AppContext;

        cx.update(|cx| platform::install_platform(platform::create_host(), cx));
        let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
        let mut initial = AppConfig::default();
        initial.fonts.mono = "Legacy proportional".into();
        let config = cx.new(|_| ConfigStore::new(initial));
        let (_tx, rx) = futures::channel::mpsc::unbounded();
        let files = cx.new(|cx| FileService::new(std::path::PathBuf::new(), None, config.clone(), rx, cx));
        let (page, vcx) =
            cx.add_window_view(|_, cx| SettingsPage::new(SettingsTabId::Appearance, session, config.clone(), files, false, cx));
        page.update_in(vcx, |page, _, cx| {
            // Test the actual picker projection & selection using known
            // capability results rather than GPUI's synthetic test metrics.
            page.font_names = Some(Rc::new(vec!["Other proportional".into(), "Verified Mono".into()]));
            page.mono_font_capabilities =
                [("Legacy proportional".into(), false), ("Other proportional".into(), false), ("Verified Mono".into(), true)]
                    .into_iter()
                    .collect();
            assert_eq!(page.font_results(FontRole::Mono, cx), ["", "Legacy proportional", "Verified Mono"].map(SharedString::from));
            assert_eq!(page.font_results(FontRole::Heading, cx), ["", "Other proportional", "Verified Mono"].map(SharedString::from));
            page.set_font(FontRole::Mono, "Other proportional", cx);
            assert_eq!(config.read(cx).config().fonts.mono, "Legacy proportional");
            page.set_font(FontRole::Mono, "Verified Mono", cx);
            assert_eq!(config.read(cx).config().fonts.mono, "Verified Mono");
            page.set_font(FontRole::Mono, "", cx);
            assert!(config.read(cx).config().fonts.mono.is_empty());
        });
    }

    #[test]
    fn outline_size_hint_shows_platform_keys_and_keeps_only_bound_actions() {
        let mut cfg = AppConfig::default();
        let wheel = t!("outline.resize_with_wheel");
        let mac = outline_size_hint(&cfg, Os::Mac, false);
        assert!(mac.contains("⌘=") && mac.contains("⌘-") && mac.contains("⌘0"));
        assert!(!mac.contains(wheel));
        for os in [Os::Linux, Os::Windows] {
            let hint = outline_size_hint(&cfg, os, true);
            assert!(hint.contains("Ctrl+=") && hint.contains("Ctrl+-") && hint.contains("Ctrl+0"));
            assert!(hint.contains(wheel));
        }

        cfg.set_shortcut_override("outline-text-increase", vec!["cmd-shift-up".into()]);
        cfg.set_shortcut_override("outline-text-decrease", vec![]);
        let custom = outline_size_hint(&cfg, Os::Mac, false);
        assert!(custom.contains("⌘⇧↑") && custom.contains("⌘0"));
        assert!(!custom.contains("⌘=") && !custom.contains("⌘-"));

        cfg.set_shortcut_override("outline-text-increase", vec![]);
        cfg.set_shortcut_override("outline-text-reset", vec![]);
        let plain = t!("settings.appearance.size.content.hint");
        assert_eq!(outline_size_hint(&cfg, Os::Mac, false), plain);
        assert_eq!(outline_size_hint(&cfg, Os::Linux, true), format!("{plain}\n{wheel}"));
    }
}
