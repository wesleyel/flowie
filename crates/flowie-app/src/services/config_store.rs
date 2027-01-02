//! Reactive application configuration store (`ConfigStore`, `ConfigEvent`,
//! `GlobalConfig`) and `FLOWIE_THEME` environment override owned by `flowie-app`.

use gpui::{App, Context, Entity, EventEmitter, Global, WindowAppearance};

use crate::config::{AppConfig, Author};
use flowie_ui::config::{ContentWidth, ThemeMode};
use flowie_ui::i18n;
use flowie_ui::ui::theme::ThemeOptions;

/// Override the window appearance via `FLOWIE_THEME` (`"dark"` or `"light"`), for screenshots.
pub fn forced_dark_from_env() -> Option<bool> {
    match std::env::var("FLOWIE_THEME").as_deref() {
        Ok("dark") => Some(true),
        Ok("light") => Some(false),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigEvent {
    Changed { theme: bool, language: bool, bindings: bool, global_hotkey: bool, layout: bool, sync: bool, agent: bool, persist: bool },
    ReloadedFromDisk,
}

/// Reactive configuration holder emitting typed change events.
pub struct ConfigStore {
    config: AppConfig,
}

impl EventEmitter<ConfigEvent> for ConfigStore {}

struct GlobalConfig(Entity<ConfigStore>);
impl Global for GlobalConfig {}

impl ConfigStore {
    pub fn new(mut config: AppConfig) -> Self {
        config.migrate_legacy_keys();
        Self { config }
    }

    pub fn install(store: Entity<Self>, cx: &mut App) {
        cx.set_global(GlobalConfig(store));
    }

    pub fn entity(cx: &App) -> Entity<Self> {
        cx.global::<GlobalConfig>().0.clone()
    }

    pub fn read(cx: &App) -> &AppConfig {
        &cx.global::<GlobalConfig>().0.read(cx).config
    }

    pub fn current(&self) -> &AppConfig {
        &self.config
    }

    pub fn config(&self) -> &AppConfig {
        &self.config
    }

    pub fn is_dark(&self, appearance: WindowAppearance) -> bool {
        self.config.is_dark(appearance, forced_dark_from_env())
    }

    pub fn theme_options(&self, appearance: WindowAppearance) -> ThemeOptions<'_> {
        self.config.theme_options(appearance, forced_dark_from_env())
    }

    pub fn update_mut(&mut self, cx: &mut Context<Self>, mutate: impl FnOnce(&mut AppConfig)) {
        self.update(cx, mutate);
    }

    pub fn cycle_content_width(&mut self, cx: &mut Context<Self>) -> ContentWidth {
        let next = self.config.content_width.next();
        self.update(cx, |c| c.content_width = next);
        next
    }

    pub fn toggle_theme(&mut self, appearance: WindowAppearance, cx: &mut Context<Self>) -> ThemeMode {
        let next = self.config.toggled_theme(appearance, forced_dark_from_env());
        self.update(cx, |c| c.theme = next);
        next
    }

    pub fn toggle_sidebar(&mut self, cx: &mut Context<Self>) -> bool {
        let next = !self.config.sidebar_open;
        self.update(cx, |c| c.sidebar_open = next);
        next
    }

    /// Fold or unfold one section of the sidebar: Starred when `starred`, else Outline.
    pub fn toggle_sidebar_section(&mut self, starred: bool, cx: &mut Context<Self>) {
        self.update(cx, |c| {
            let collapsed = if starred { &mut c.sidebar_starred_collapsed } else { &mut c.sidebar_outline_collapsed };
            *collapsed = !*collapsed;
        });
    }

    pub fn set_settings_section_collapsed(&mut self, id: &str, collapsed: bool, cx: &mut Context<Self>) {
        if self.config.settings_sections_collapsed.iter().any(|s| s == id) == collapsed {
            return;
        }
        self.update(cx, |c| {
            if collapsed {
                c.settings_sections_collapsed.push(id.to_owned());
            } else {
                c.settings_sections_collapsed.retain(|s| s != id);
            }
        });
    }

    pub fn set_sidebar_width(&mut self, width: u16, cx: &mut Context<Self>) {
        self.update(cx, |c| c.sidebar_width = width);
    }

    pub fn ensure_author(&mut self, cx: &mut Context<Self>) {
        let changed = match Author::parse_id(&self.config.author.id) {
            Some(id) if id == self.config.author.id => false,
            Some(id) => {
                self.config.author.id = id;
                true
            }
            None => {
                self.config.author.id = Author::new_id();
                true
            }
        };
        if changed {
            let mut prev = self.config.clone();
            prev.author = Author::default();
            self.emit_diff(&prev, true, cx);
        }
    }

    pub fn update(&mut self, cx: &mut Context<Self>, mutate: impl FnOnce(&mut AppConfig)) {
        let prev = self.config.clone();
        mutate(&mut self.config);
        self.config.migrate_legacy_keys();
        if self.config == prev {
            return;
        }
        self.emit_diff(&prev, true, cx);
    }

    /// Apply a freshly loaded configuration from an external edit on disk without re-triggering a save.
    pub fn apply_external_reload(&mut self, mut next: AppConfig, cx: &mut Context<Self>) {
        next.migrate_legacy_keys();
        if next == self.config {
            return;
        }
        let prev = std::mem::replace(&mut self.config, next);
        self.emit_diff(&prev, false, cx);
        cx.emit(ConfigEvent::ReloadedFromDisk);
    }

    fn emit_diff(&self, prev: &AppConfig, persist: bool, cx: &mut Context<Self>) {
        let fonts = prev.fonts != self.config.fonts || prev.math_font != self.config.math_font;
        let theme = prev.theme != self.config.theme
            || prev.accent != self.config.accent
            || prev.light_theme != self.config.light_theme
            || prev.dark_theme != self.config.dark_theme
            || prev.themes != self.config.themes
            || fonts;
        let language = prev.language != self.config.language;
        let bindings = prev.bindings != self.config.bindings || language;
        let global_hotkey = prev.quick_capture_hotkey != self.config.quick_capture_hotkey;
        // Fonts, math alignment, typewriter mode, and sidebar width change row/footer heights, so they relayout the outline too.
        let layout = prev.content_width != self.config.content_width
            || prev.line_spacing != self.config.line_spacing
            || prev.math_align != self.config.math_align
            || prev.typewriter_mode != self.config.typewriter_mode
            || prev.sidebar_open != self.config.sidebar_open
            || prev.sidebar_width != self.config.sidebar_width
            || fonts;
        let sync = prev.sync != self.config.sync;
        let agent = prev.agent != self.config.agent
            || prev.agent_follow_edits != self.config.agent_follow_edits
            || prev.agent_instructions != self.config.agent_instructions
            || prev.agent_http != self.config.agent_http
            || prev.agent_remote_servers != self.config.agent_remote_servers;
        if language {
            i18n::set(&self.config.language);
        }
        cx.emit(ConfigEvent::Changed { theme, language, bindings, global_hotkey, layout, sync, agent, persist });
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flowie_ui::config::MathAlign;
    use gpui::AppContext as _;

    #[gpui::test]
    fn math_align_update_emits_layout_diff(cx: &mut gpui::TestAppContext) {
        let store = cx.new(|_| ConfigStore::new(AppConfig::default()));
        let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let seen_sub = seen.clone();
        let _sub = cx.update(|cx| {
            cx.subscribe(&store, move |_, ev: &ConfigEvent, _| {
                seen_sub.borrow_mut().push(ev.clone());
            })
        });
        store.update(cx, |s, cx| s.update_mut(cx, |c| c.math_align = MathAlign::Left));
        cx.run_until_parked();
        assert_eq!(
            *seen.borrow(),
            vec![ConfigEvent::Changed {
                theme: false,
                language: false,
                bindings: false,
                global_hotkey: false,
                layout: true,
                sync: false,
                agent: false,
                persist: true,
            }]
        );
    }

    #[gpui::test]
    fn math_font_update_emits_theme_layout_and_persist_diff(cx: &mut gpui::TestAppContext) {
        let store = cx.new(|_| ConfigStore::new(AppConfig::default()));
        let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let seen_sub = seen.clone();
        let _sub = cx.update(|cx| cx.subscribe(&store, move |_, ev: &ConfigEvent, _| seen_sub.borrow_mut().push(ev.clone())));
        store.update(cx, |s, cx| s.update_mut(cx, |c| c.math_font = mathglyph::MathFontChoice::Stix));
        cx.run_until_parked();
        assert_eq!(
            *seen.borrow(),
            vec![ConfigEvent::Changed {
                theme: true,
                language: false,
                bindings: false,
                global_hotkey: false,
                layout: true,
                sync: false,
                agent: false,
                persist: true,
            }]
        );
    }

    #[gpui::test]
    fn toggle_theme_emits_theme_persist_diff_and_preserves_custom_variants(cx: &mut gpui::TestAppContext) {
        let mut initial = AppConfig::default();
        initial.theme = ThemeMode::System;
        initial.light_theme = "celadon-light".into();
        initial.dark_theme = "tokyonight".into();
        let store = cx.new(|_| ConfigStore::new(initial));
        let seen = std::rc::Rc::new(std::cell::RefCell::new(Vec::new()));
        let seen_sub = seen.clone();
        let _sub = cx.update(|cx| {
            cx.subscribe(&store, move |_, ev: &ConfigEvent, _| {
                seen_sub.borrow_mut().push(ev.clone());
            })
        });

        let first = store.update(cx, |s, cx| s.toggle_theme(WindowAppearance::Dark, cx));
        assert_eq!(first, ThemeMode::Light);
        let second = store.update(cx, |s, cx| s.toggle_theme(WindowAppearance::Dark, cx));
        assert_eq!(second, ThemeMode::Dark);
        cx.run_until_parked();

        store.read_with(cx, |s, _| {
            assert_eq!(s.config().theme, ThemeMode::Dark);
            assert_eq!(s.config().light_theme, "celadon-light");
            assert_eq!(s.config().dark_theme, "tokyonight");
        });
        let expected = ConfigEvent::Changed {
            theme: true,
            language: false,
            bindings: false,
            global_hotkey: false,
            layout: false,
            sync: false,
            agent: false,
            persist: true,
        };
        assert_eq!(*seen.borrow(), vec![expected.clone(), expected]);
    }
}
