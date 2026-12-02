//! Appearance settings tab: color scheme, themes, accent, fonts and sizes, language.

use std::rc::Rc;

use gpui::{div, prelude::*, px, AnyElement, App, Context, SharedString, Window};

use crate::components::{Button, Choice, ChoiceList, FieldDivider, PageTitle, Segment, Segmented, SettingField, Stepper, ThemeCard};
use crate::config::{AppConfig, FontRole, ThemeMode};
use crate::i18n::{self, t};
use crate::pages::settings::SettingsPage;
use crate::platform;
use crate::ui::icons::{icon, SM};
use crate::ui::styled::{h_flex, v_flex, StyledExt, Surface};
use crate::ui::theme::{
    ActiveTheme, ThemeRegistry, ACCENTS, CONTENT_SIZES, DEFAULT_CONTENT_SIZE, DEFAULT_DARK, DEFAULT_LIGHT, DEFAULT_UI_SIZE, UI_SIZES,
};

/// The code line in the preview card (code, not UI text, so it isn't translated).
const CODE_SAMPLE: &str = "let theme = registry.resolve(&options);";

/// How a font family reads in a picker: platform aliases such as `.SystemUIFont`
/// show as "System".
fn font_label(family: &str) -> SharedString {
    if family.starts_with('.') {
        t!("settings.appearance.font.system").into()
    } else {
        family.to_string().into()
    }
}

impl SettingsPage {
    pub(super) fn render_appearance(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let scroll = self.scroll.clone();
        let cfg = self.config.read(cx).config().clone();
        let os_name = platform::host(cx).capabilities().os_display_name;

        let mode = cfg.theme;
        let modes = [
            (ThemeMode::System, "system", t!("settings.appearance.theme.system")),
            (ThemeMode::Light, "light", t!("settings.appearance.theme.light")),
            (ThemeMode::Dark, "dark", t!("settings.appearance.theme.dark")),
        ];
        let segmented = Segmented::new().children(modes.into_iter().map(|(m, id, label)| {
            Segment::new(id, m == mode).label(label).on_click(cx.listener(move |this, _, _, cx| {
                this.config.update(cx, |store, cx| {
                    store.update_mut(cx, |c| c.theme = m);
                });
            }))
        }));

        let preview = v_flex()
            .mt_1()
            .mb_2()
            .p_3()
            .surface(&theme, Surface::Card)
            .bg(gpui::transparent_black())
            .gap_1()
            .font_family(theme.fonts.content)
            .text_size(px(theme.content.body.size))
            .child(
                h_flex()
                    .gap_2()
                    .child(div().size(px(6.)).rounded_full().bg(theme.colors.bullet))
                    .child(t!("settings.appearance.preview.before_link"))
                    .child(div().text_color(theme.colors.link).child(t!("settings.appearance.preview.link")))
                    .child(t!("settings.appearance.preview.before_tag"))
                    .child(div().px_1().rounded_sm().bg(theme.colors.tag_bg).text_color(theme.colors.tag).child("#tag")),
            )
            .child(
                h_flex()
                    .gap_2()
                    .pl(px(20.))
                    .child(div().size(px(6.)).rounded_full().bg(theme.colors.bullet))
                    .child(div().px_1().bg(theme.colors.selection).child(t!("settings.appearance.preview.selected")))
                    .child(div().w(px(2.)).h(px(16.)).bg(theme.colors.caret)),
            )
            .child(
                div()
                    .mt_1()
                    .px_2()
                    .py_1()
                    .rounded(theme.radius.sm)
                    .bg(theme.colors.code_bg)
                    .font_family(theme.fonts.mono)
                    .text_size(px(theme.content.code.size))
                    .child(CODE_SAMPLE),
            );

        let errors = ThemeRegistry::global(cx).errors.clone();
        let colors = v_flex()
            .py_2()
            .divider_b(&theme)
            .child(
                SettingField::new(segmented)
                    .label(t!("settings.appearance.theme.label"))
                    .hint(t!("settings.appearance.theme.hint", os = os_name))
                    .divider(FieldDivider::None)
                    .py_2(),
            )
            .child(
                SettingField::new(self.theme_gallery(false, &cfg.light_theme, cx))
                    .label(t!("settings.appearance.light_theme.label"))
                    .divider(FieldDivider::None)
                    .py_2(),
            )
            .child(
                SettingField::new(self.theme_gallery(true, &cfg.dark_theme, cx))
                    .label(t!("settings.appearance.dark_theme.label"))
                    .hint(t!("settings.appearance.custom_themes.hint"))
                    .divider(FieldDivider::None)
                    .py_2(),
            )
            .when(!errors.is_empty(), |d| {
                d.child(
                    v_flex()
                        .py_1()
                        .gap_1()
                        .text_size(theme.font_size.caption)
                        .text_color(theme.colors.danger)
                        .child(t!("settings.appearance.custom_themes.errors"))
                        .children(errors.into_iter().map(|e| div().pl_2().child(e))),
                )
            })
            .child(
                SettingField::new(self.accent_swatches(&cfg.accent, cx))
                    .label(t!("settings.appearance.accent.label"))
                    .hint(t!("settings.appearance.accent.hint"))
                    .divider(FieldDivider::None)
                    .py_2(),
            )
            .child(preview);

        let ui_size = if cfg.fonts.ui_size == 0 { DEFAULT_UI_SIZE as u8 } else { cfg.fonts.ui_size };
        let content_size = if cfg.fonts.content_size == 0 { DEFAULT_CONTENT_SIZE as u8 } else { cfg.fonts.content_size };
        let type_sec = v_flex()
            .py_2()
            .divider_b(&theme)
            .child(
                SettingField::new(self.font_slot(FontRole::Ui, &cfg.fonts.ui, theme.fonts.ui, window, cx))
                    .label(t!("settings.appearance.font.ui.label"))
                    .hint(t!("settings.appearance.font.ui.hint"))
                    .divider(FieldDivider::None)
                    .py_2(),
            )
            .child(
                SettingField::new(self.size_stepper("ui-size", ui_size, cfg.fonts.ui_size, UI_SIZES, |c, v| c.fonts.ui_size = v, cx))
                    .label(t!("settings.appearance.size.ui.label"))
                    .hint(t!("settings.appearance.size.ui.hint"))
                    .divider(FieldDivider::None)
                    .py_2(),
            )
            .child(
                SettingField::new(self.font_slot(FontRole::Content, &cfg.fonts.content, theme.fonts.content, window, cx))
                    .label(t!("settings.appearance.font.content.label"))
                    .hint(t!("settings.appearance.font.content.hint"))
                    .divider(FieldDivider::None)
                    .py_2(),
            )
            .child(
                SettingField::new(self.size_stepper(
                    "content-size",
                    content_size,
                    cfg.fonts.content_size,
                    CONTENT_SIZES,
                    |c, v| c.fonts.content_size = v,
                    cx,
                ))
                .label(t!("settings.appearance.size.content.label"))
                .hint(t!("settings.appearance.size.content.hint"))
                .divider(FieldDivider::None)
                .py_2(),
            )
            .child(
                SettingField::new(self.font_slot(FontRole::Mono, &cfg.fonts.mono, theme.fonts.mono, window, cx))
                    .label(t!("settings.appearance.font.mono.label"))
                    .divider(FieldDivider::None)
                    .py_2(),
            );

        let language = cfg.language.clone();
        let choices = std::iter::once(("", t!("settings.appearance.language.system"))).chain(i18n::languages());
        let languages = Segmented::new().children(choices.map(|(code, label)| {
            Segment::new(SharedString::from(format!("lang-{code}")), code == language).label(label).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.config.update(cx, |store, cx| {
                        store.update_mut(cx, |c| c.language = code.to_string());
                    });
                },
            ))
        }));
        let lang_sec = v_flex().py_2().child(
            SettingField::new(languages)
                .label(t!("settings.appearance.language.label"))
                .hint(t!("settings.appearance.language.hint", os = os_name))
                .divider(FieldDivider::None)
                .py_2(),
        );

        div()
            .id("appearance")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .px_4()
            .pt_3()
            .pb_6()
            .child(PageTitle::new(t!("settings.appearance.title")))
            .child(colors)
            .child(type_sec)
            .child(lang_sec)
            .into_any_element()
    }

    /// Every registered theme of one appearance, as cards. The setting stays empty
    /// for the built-in default, so a later default change reaches the user.
    fn theme_gallery(&self, dark: bool, current: &str, cx: &mut Context<Self>) -> impl IntoElement {
        let registry = ThemeRegistry::global(cx);
        let default = if dark { DEFAULT_DARK } else { DEFAULT_LIGHT };
        let current = registry.find(current).filter(|e| e.dark == dark).map_or(default, |e| e.id);
        let entries: Vec<_> = registry.themes().iter().filter(|e| e.dark == dark).map(|e| (e.id, e.name, e.swatch)).collect();
        let cards: Vec<_> = entries
            .into_iter()
            .map(|(id, name, swatch)| {
                ThemeCard::new(SharedString::from(format!("theme-{id}")), name, swatch).selected(id == current).on_click(cx.listener(
                    move |this, _, _, cx| {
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
                    },
                ))
            })
            .collect();
        h_flex().flex_wrap().gap_3().children(cards)
    }

    /// "Theme" (the theme's own accent) followed by the fixed accent choices.
    fn accent_swatches(&self, accent: &str, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let own = ThemeRegistry::global(cx).find(theme.id).map_or(theme.colors.accent, |e| e.swatch.accent);
        let fixed = ACCENTS.iter().map(|(name, light, darkc)| {
            let color: gpui::Hsla = gpui::rgb(if theme.dark { *darkc } else { *light }).into();
            (*name, color, i18n::text(&format!("settings.appearance.accent.{}", name.to_lowercase())).to_string())
        });
        let options: Vec<_> = std::iter::once(("", own, t!("settings.appearance.accent.theme").to_string())).chain(fixed).collect();
        let selected_name = if ACCENTS.iter().any(|(n, _, _)| *n == accent) { accent } else { "" };
        let items: Vec<_> = options
            .into_iter()
            .map(|(name, color, label)| {
                let selected = selected_name == name;
                v_flex()
                    .id(SharedString::from(format!("accent-{name}")))
                    .items_center()
                    .gap_1()
                    .cursor_pointer()
                    .child(
                        h_flex().size(px(30.)).rounded_full().justify_center().when(selected, |d| d.bg(color)).child(
                            h_flex()
                                .size(px(26.))
                                .rounded_full()
                                .justify_center()
                                .when(selected, |d| d.bg(theme.colors.bg))
                                .child(div().size(px(if selected { 22. } else { 26. })).rounded_full().bg(color)),
                        ),
                    )
                    .child(
                        div()
                            .text_size(theme.font_size.xs)
                            .text_color(if selected { theme.colors.text } else { theme.colors.muted })
                            .child(label),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.config.update(cx, |store, cx| {
                            store.update_mut(cx, |c| c.accent = name.to_string());
                        });
                    }))
            })
            .collect();
        div().flex().flex_wrap().gap_3().children(items)
    }

    /// A button naming the slot's font, which opens a searchable list of the
    /// installed families under it.
    fn font_slot(
        &mut self,
        role: FontRole,
        chosen: &str,
        resolved: &'static str,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let open = self.font_picker == Some(role);
        let label = if chosen.is_empty() {
            SharedString::from(format!("{} ({})", t!("settings.appearance.font.default"), font_label(resolved)))
        } else {
            font_label(chosen)
        };
        let trigger = Button::secondary(SharedString::from(format!("font-{}", role.key())), label)
            .font_family(resolved)
            .child(icon(if open { "chevron-up" } else { "chevron-down" }, SM * theme.ui_scale, theme.colors.muted))
            .on_click(cx.listener(move |this, _, window, cx| this.toggle_font_picker(role, window, cx)));

        let mut slot = v_flex().gap_2().child(h_flex().child(trigger));
        if open {
            let names = self.installed_fonts(cx);
            let query = self.font_search_field.read(cx).text().trim().to_lowercase();
            let default = Choice::new("", t!("settings.appearance.font.default"));
            let matches: Vec<Choice> = names
                .iter()
                .filter(|n| query.is_empty() || n.to_lowercase().contains(&query))
                .take(400)
                .map(|n| Choice::new(n.clone(), n.clone()).font(n.clone()))
                .collect();
            let config = self.config.clone();
            let page = cx.entity().downgrade();
            let list = ChoiceList::new(SharedString::from(format!("font-list-{}", role.key())), chosen.to_string())
                .choices(query.is_empty().then_some(default).into_iter().chain(matches))
                .empty_label(t!("settings.appearance.font.none"))
                .w(px(320.))
                .on_select(move |value: &SharedString, _: &mut Window, cx: &mut App| {
                    let value = value.to_string();
                    config.update(cx, |store, cx| store.update_mut(cx, |c| c.fonts.set_family(role, value.clone())));
                    page.update(cx, |this, cx| {
                        this.font_picker = None;
                        cx.notify();
                    })
                    .ok();
                });
            slot = slot.child(self.font_search_field.clone()).child(list);
        }
        slot
    }

    fn toggle_font_picker(&mut self, role: FontRole, window: &mut Window, cx: &mut Context<Self>) {
        if self.font_picker == Some(role) {
            self.font_picker = None;
        } else {
            self.font_picker = Some(role);
            self.font_search_field.update(cx, |f, cx| f.set_text("", false, cx));
            let handle = self.font_search_field.read(cx).focus_handle().clone();
            window.focus(&handle, cx);
        }
        cx.notify();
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
        h_flex().gap_2().child(stepper).when(stored != 0, |d| {
            d.child(Button::link(SharedString::from(format!("{id}-reset")), t!("settings.appearance.size.reset")).on_click(cx.listener(
                move |this, _, _, cx| {
                    this.config.update(cx, |store, cx| store.update_mut(cx, |c| set(c, 0)));
                },
            )))
        })
    }
}
