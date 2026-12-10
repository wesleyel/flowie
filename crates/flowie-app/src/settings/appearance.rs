//! Appearance settings tab: color scheme, themes, accent, fonts and sizes.

use std::rc::Rc;

use gpui::{div, prelude::*, px, AnyElement, App, Context, FontWeight, SharedString, Window};

use crate::settings::SettingsPage;
use flowie_ui::components::{Badge, Button, Choice, IconButton, Select, SettingRow, SettingsGroup, Stepper};
use flowie_ui::config::{AppConfig, FontRole, ThemeMode};
use flowie_ui::i18n::{self, t};
use flowie_ui::platform;
use flowie_ui::ui::styled::{h_flex, v_flex, StyledExt};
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

fn theme_mode_id(mode: ThemeMode) -> &'static str {
    match mode {
        ThemeMode::System => "system",
        ThemeMode::Light => "light",
        ThemeMode::Dark => "dark",
    }
}

impl SettingsPage {
    pub(super) fn render_appearance(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let cfg = self.config.read(cx).config().clone();
        let os_name = platform::host(cx).capabilities().os_display_name;

        let modes = [
            (ThemeMode::System, t!("settings.appearance.theme.system")),
            (ThemeMode::Light, t!("settings.appearance.theme.light")),
            (ThemeMode::Dark, t!("settings.appearance.theme.dark")),
        ];
        let mode = self.select(
            "theme-mode",
            theme_mode_id(cfg.theme),
            modes.into_iter().map(|(m, label)| Choice::new(theme_mode_id(m), label)),
            cx,
            move |this, value, cx| {
                let next = modes.into_iter().map(|(m, _)| m).find(|m| theme_mode_id(*m) == value).unwrap_or(ThemeMode::System);
                this.config.update(cx, |store, cx| store.update_mut(cx, |c| c.theme = next));
            },
        );

        let errors = ThemeRegistry::global(cx).errors.clone();
        let files = platform::host(cx).capabilities().supports_reveal_in_file_manager;
        let custom_row = SettingRow::new(t!("settings.appearance.custom_themes.label"))
            .description(t!("settings.appearance.custom_themes.hint"))
            .when(!errors.is_empty(), |d| {
                d.child(
                    v_flex()
                        .gap_1()
                        .text_size(theme.font_size.caption)
                        .text_color(theme.colors.danger)
                        .child(t!("settings.appearance.custom_themes.errors"))
                        .children(errors.into_iter().map(|e| div().pl_2().child(e))),
                )
            })
            .control(
                Button::secondary("new-theme", t!("settings.appearance.custom_themes.new"))
                    .on_click(cx.listener(|this, _, _, cx| this.new_custom_theme(cx))),
            );

        let colors = SettingsGroup::new()
            .child(
                SettingRow::new(t!("settings.appearance.theme.label"))
                    .description(t!("settings.appearance.theme.hint", os = os_name))
                    .control(mode),
            )
            .child(SettingRow::new(t!("settings.appearance.light_theme.label")).stacked().control(self.theme_gallery(
                false,
                &cfg.light_theme,
                cx,
            )))
            .child(SettingRow::new(t!("settings.appearance.dark_theme.label")).stacked().control(self.theme_gallery(
                true,
                &cfg.dark_theme,
                cx,
            )))
            .when(files, |d| d.child(custom_row))
            .child(
                SettingRow::new(t!("settings.appearance.accent.label"))
                    .description(t!("settings.appearance.accent.hint"))
                    .control(self.accent_select(&cfg.accent, cx)),
            );

        let ui_size = if cfg.fonts.ui_size == 0 { DEFAULT_UI_SIZE as u8 } else { cfg.fonts.ui_size };
        let content_size = if cfg.fonts.content_size == 0 { DEFAULT_CONTENT_SIZE as u8 } else { cfg.fonts.content_size };
        let text = SettingsGroup::new()
            .title(t!("settings.appearance.group.text"))
            .child(
                SettingRow::new(t!("settings.appearance.font.ui.label"))
                    .description(t!("settings.appearance.font.ui.hint"))
                    .control(self.font_with_reset(FontRole::Ui, &cfg.fonts.ui, theme.fonts.ui, cx)),
            )
            .child(
                SettingRow::new(t!("settings.appearance.size.ui.label"))
                    .description(t!("settings.appearance.size.ui.hint"))
                    .control(self.size_stepper("ui-size", ui_size, cfg.fonts.ui_size, UI_SIZES, |c, v| c.fonts.ui_size = v, cx)),
            )
            .child(
                SettingRow::new(t!("settings.appearance.font.content.label"))
                    .description(t!("settings.appearance.font.content.hint"))
                    .control(self.font_with_reset(FontRole::Content, &cfg.fonts.content, theme.fonts.content, cx)),
            )
            .child(
                SettingRow::new(t!("settings.appearance.size.content.label"))
                    .description(t!("settings.appearance.size.content.hint"))
                    .control(self.size_stepper(
                        "content-size",
                        content_size,
                        cfg.fonts.content_size,
                        CONTENT_SIZES,
                        |c, v| c.fonts.content_size = v,
                        cx,
                    )),
            )
            .child(SettingRow::new(t!("settings.appearance.font.mono.label")).control(self.font_with_reset(
                FontRole::Mono,
                &cfg.fonts.mono,
                theme.fonts.mono,
                cx,
            )));

        self.tab_body("appearance", cx, [colors.into_any_element(), text.into_any_element()])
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

    /// Interactive preview cards for every registered theme of one appearance.
    /// The setting stays empty for the built-in default, so a later default change reaches the user.
    fn theme_gallery(&self, dark: bool, current: &str, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let k = theme.ui_scale;
        let registry = ThemeRegistry::global(cx);
        let default = if dark { DEFAULT_DARK } else { DEFAULT_LIGHT };
        let current = registry.find(current).filter(|e| e.dark == dark).map_or(default, |e| e.id);
        let entries: Vec<_> = registry.themes().iter().filter(|e| e.dark == dark).map(|e| (e.id, e.name, e.swatch, e.eye_care)).collect();

        let card_w = px((156. * k).round());
        let pad = (6. * k).round();
        let slot_prefix = if dark { "dark" } else { "light" };

        div().flex().flex_wrap().gap_3().children(entries.into_iter().map(|(id, name, swatch, eye_care)| {
            let active = id == current;
            let preview = v_flex()
                .relative()
                .w_full()
                .h(px((56. * k).round()))
                .rounded(theme.radius.md)
                .overflow_hidden()
                .bg(swatch.bg)
                .border_1()
                .border_color(swatch.border)
                .child(
                    h_flex()
                        .w_full()
                        .h(px((12. * k).round()))
                        .px(px((6. * k).round()))
                        .bg(swatch.elevated)
                        .border_b_1()
                        .border_color(swatch.border),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .px(px((8. * k).round()))
                        .py(px((6. * k).round()))
                        .gap(px((6. * k).round()))
                        .justify_center()
                        .child(
                            h_flex()
                                .gap(px((5. * k).round()))
                                .child(div().flex_none().size(px((6. * k).round())).rounded_full().bg(swatch.accent))
                                .child(div().flex_1().max_w(px((72. * k).round())).h(px((4. * k).round())).rounded_full().bg(swatch.text)),
                        )
                        .child(
                            h_flex()
                                .pl(px((8. * k).round()))
                                .gap(px((5. * k).round()))
                                .child(div().flex_none().size(px((4. * k).round())).rounded_full().bg(swatch.muted))
                                .child(
                                    div()
                                        .flex_1()
                                        .max_w(px(((if eye_care { 34. } else { 54. }) * k).round()))
                                        .h(px((3.5 * k).round()))
                                        .rounded_full()
                                        .bg(swatch.muted),
                                ),
                        ),
                )
                .when(eye_care, |d| {
                    d.child(
                        div()
                            .absolute()
                            .bottom(px((4. * k).round()))
                            .right(px((5. * k).round()))
                            .child(Badge::new(t!("settings.appearance.eye_care")).color(swatch.accent)),
                    )
                });

            v_flex()
                .id(SharedString::from(format!("theme-card-{slot_prefix}-{id}")))
                .w(card_w)
                .gap(px((6. * k).round()))
                .rounded(theme.radius.lg)
                .cursor_pointer()
                .when(active, |d| d.p(px((pad - 1.).max(0.))).border_2().border_color(theme.colors.accent).bg(theme.colors.row_selected))
                .when(!active, |d| {
                    d.p(px(pad)).border_1().border_color(theme.colors.border).bg(theme.colors.elevated).hover(|s| s.bg(theme.colors.hover))
                })
                .child(preview)
                .child(
                    div()
                        .w_full()
                        .truncate_line()
                        .px(px(2.))
                        .text_size(theme.font_size.caption)
                        .font_weight(if active { FontWeight::SEMIBOLD } else { FontWeight::MEDIUM })
                        .text_color(theme.colors.text)
                        .child(name),
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    let value = if id == default { String::new() } else { id.to_string() };
                    this.config.update(cx, |store, cx| {
                        store.update_mut(cx, |c| {
                            if dark {
                                c.dark_theme = value.clone();
                            } else {
                                c.light_theme = value.clone();
                            }
                        });
                    });
                }))
        }))
    }

    /// "Theme" (the theme's own accent) followed by the fixed accent choices.
    fn accent_select(&self, accent: &str, cx: &mut Context<Self>) -> Select {
        let theme = cx.theme();
        let own = ThemeRegistry::global(cx).find(theme.id).map_or(theme.colors.accent, |e| e.swatch.accent);
        let fixed = ACCENTS.iter().map(|(name, light, dark)| {
            let color: gpui::Hsla = gpui::rgb(if theme.dark { *dark } else { *light }).into();
            Choice::new(*name, i18n::text(&format!("settings.appearance.accent.{}", name.to_lowercase()))).swatch(color)
        });
        let choices: Vec<Choice> =
            std::iter::once(Choice::new("", t!("settings.appearance.accent.theme")).swatch(own)).chain(fixed).collect();
        let selected = if ACCENTS.iter().any(|(n, _, _)| *n == accent) { accent } else { "" };
        self.select("accent", selected.to_string(), choices, cx, |this, name, cx| {
            this.config.update(cx, |store, cx| store.update_mut(cx, |c| c.accent = name.to_string()));
        })
    }

    /// The installed font families, each drawn in itself, with a search on top.
    fn font_select(&mut self, role: FontRole, chosen: &str, resolved: &'static str, cx: &mut Context<Self>) -> Select {
        let id = match role {
            FontRole::Ui => "font-ui",
            FontRole::Content => "font-content",
            FontRole::Mono => "font-mono",
        };
        let label = if chosen.is_empty() {
            SharedString::from(format!("{} ({})", t!("settings.appearance.font.default"), font_label(resolved)))
        } else {
            font_label(chosen)
        };
        let open = self.open_select == Some(id);
        let choices: Vec<Choice> = if open {
            let query = self.font_search_field.read(cx).text().trim().to_lowercase();
            let default = Choice::new("", t!("settings.appearance.font.default")).font(resolved);
            let matches: Vec<Choice> = self
                .installed_fonts(cx)
                .iter()
                .filter(|n| query.is_empty() || n.to_lowercase().contains(&query))
                .take(400)
                .map(|n| Choice::new(n.clone(), n.clone()).font(n.clone()))
                .collect();
            query.is_empty().then_some(default).into_iter().chain(matches).collect()
        } else {
            Vec::new()
        };
        let mut select = self
            .select(id, chosen.to_string(), choices, cx, move |this, family, cx| {
                let family = family.to_string();
                this.config.update(cx, |store, cx| store.update_mut(cx, |c| c.fonts.set_family(role, family.clone())));
            })
            .label(label)
            .menu_width(px(280. * cx.theme().ui_scale))
            .empty_label(t!("settings.appearance.font.none"));
        if open {
            select = select.search(self.font_search_field.clone());
        }
        select
    }

    fn font_with_reset(&mut self, role: FontRole, chosen: &str, resolved: &'static str, cx: &mut Context<Self>) -> impl IntoElement {
        let select = self.font_select(role, chosen, resolved, cx);
        let id = match role {
            FontRole::Ui => "font-ui",
            FontRole::Content => "font-content",
            FontRole::Mono => "font-mono",
        };
        self.with_reset(id, !chosen.is_empty(), select, move |c| c.fonts.set_family(role, String::new()), cx)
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

    /// `− 13 px +` over a size range, with a reset link once it leaves the default
    /// (stored as 0).
    fn size_stepper(
        &self,
        id: &'static str,
        shown: u8,
        stored: u8,
        range: std::ops::RangeInclusive<u8>,
        set: fn(&mut AppConfig, u8),
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (lo, hi) = (*range.start(), *range.end());
        let step = |delta: i16| {
            cx.listener(move |this: &mut Self, _, _, cx| {
                let next = (i16::from(shown) + delta).clamp(i16::from(lo), i16::from(hi)) as u8;
                this.config.update(cx, |store, cx| store.update_mut(cx, |c| set(c, next)));
            })
        };
        let stepper = Stepper::new(id, format!("{shown} px"))
            .can_decrement(shown > lo)
            .can_increment(shown < hi)
            .on_decrement(step(-1))
            .on_increment(step(1));
        self.with_reset(id, stored != 0, stepper, move |c| set(c, 0), cx)
    }

    /// A control with a ↺ button after it that puts the setting back to its default.
    /// The button is always there, so the row doesn't shift, and inactive at the default.
    fn with_reset(
        &self,
        id: &'static str,
        changed: bool,
        control: impl IntoElement,
        reset: impl Fn(&mut AppConfig) + 'static,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let button = IconButton::new(SharedString::from(format!("{id}-reset")), "rotate-ccw").disabled(!changed).on_click(cx.listener(
            move |this, _, _, cx| {
                this.config.update(cx, |store, cx| store.update_mut(cx, |c| reset(c)));
            },
        ));
        h_flex().gap_1().child(control).child(button)
    }
}
