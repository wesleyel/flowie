//! Shortcuts settings tab: searchable shortcut list, live conflict badges, and interactive recording.

use gpui::{div, prelude::*, px, AnyElement, Context, FontWeight, SharedString, Window};

use crate::commands::keymap::{self, DefaultBinding};
use crate::config::AppConfig;
use crate::i18n::t;
use crate::pages::settings::SettingsPage;
use crate::platform;
use crate::ui::theme::active_theme;

#[derive(Clone, Copy)]
pub(super) struct Recording {
    pub id: &'static str,
    pub index: Option<usize>,
}

impl SettingsPage {
    pub(super) fn finish_recording(&mut self, recording: Recording, stroke: Option<String>, cx: &mut Context<Self>) {
        let default_keys = {
            let defaults_only = AppConfig::default();
            keymap::keys_for(recording.id, &defaults_only)
        };
        let mut keys = {
            let cfg = self.config.read(cx).config();
            keymap::keys_for(recording.id, cfg)
        };
        if let Some(index) = recording.index {
            if index < keys.len() {
                keys.remove(index);
                if let Some(stroke) = stroke {
                    keys.insert(index, stroke);
                }
            }
        } else if let Some(stroke) = stroke {
            keys.push(stroke);
        }
        let mut seen = std::collections::HashSet::new();
        keys.retain(|key| seen.insert(key.clone()));

        self.config.update(cx, |store, cx| {
            store.update_mut(cx, |cfg| {
                if keys == default_keys {
                    cfg.clear_shortcut_override(recording.id);
                } else {
                    cfg.set_shortcut_override(recording.id, keys);
                }
            });
        });
        self.rebind(cx);
    }

    fn reset_binding(&mut self, id: &str, cx: &mut Context<Self>) {
        self.config.update(cx, |store, cx| {
            store.update_mut(cx, |cfg| cfg.clear_shortcut_override(id));
        });
        self.rebind(cx);
        cx.notify();
    }

    pub(super) fn render_shortcuts(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = active_theme(cx);
        let scroll = self.scroll.clone();
        let recording = self.recording;
        let cfg = self.config.read(cx).config().clone();
        let conflicts = keymap::conflicts(&cfg);
        let query = self.shortcut_search_field.read(cx).text().to_string();
        let search = self.shortcut_search_field.clone();

        let mut sections: Vec<AnyElement> = Vec::new();
        for group in keymap::GROUPS {
            let rows: Vec<_> = keymap::rows().into_iter().filter(|r| r.group == group && matches_query(r, &query, &cfg)).collect();
            if rows.is_empty() {
                continue;
            }
            sections.push(
                div()
                    .pt_3()
                    .pb_1()
                    .text_size(px(11.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.muted)
                    .child(keymap::group_label(group).to_uppercase())
                    .into_any_element(),
            );
            for row in rows {
                let id = row.shortcut_id;
                let keys = keymap::keys_for(id, &cfg);
                let custom = cfg.override_keys_for(id).is_some();
                let conflict = conflicts.contains(id);
                let is_rec = recording.is_some_and(|r| r.id == id);

                let mut chips: Vec<AnyElement> = keys
                    .iter()
                    .enumerate()
                    .map(|(index, key)| {
                        let active = recording.is_some_and(|r| r.id == id && r.index == Some(index));
                        div()
                            .id(SharedString::from(format!("key-{id}-{index}")))
                            .cursor_pointer()
                            .child(crate::ui::controls::keycap(
                                theme,
                                if active { t!("settings.shortcuts.press_keys") } else { key },
                                if active {
                                    Some(theme.accent)
                                } else if conflict {
                                    Some(theme.danger.opacity(0.6))
                                } else {
                                    None
                                },
                            ))
                            .on_click(cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.recording = Some(Recording { id, index: Some(index) });
                                window.focus(&this.focus, cx);
                                cx.notify();
                            }))
                            .into_any_element()
                    })
                    .collect();
                chips.push(
                    crate::ui::button::button(theme, SharedString::from(format!("add-{id}")), crate::ui::button::Variant::Link)
                        .h(px(20.))
                        .child(if is_rec && recording.is_some_and(|r| r.index.is_none()) {
                            t!("settings.shortcuts.press_keys")
                        } else {
                            "+"
                        })
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.recording = Some(Recording { id, index: None });
                            window.focus(&this.focus, cx);
                            cx.notify();
                        }))
                        .into_any_element(),
                );

                sections.push(
                    crate::ui::list::hover_row(theme, SharedString::from(format!("key-{id}")))
                        .flex()
                        .items_center()
                        .gap_2()
                        .px_2()
                        .min_h(px(30.))
                        .py_1()
                        .when(is_rec, |d| d.bg(theme.row_selected))
                        .child(div().flex_1().min_w_0().child(row.label()))
                        .when(conflict && !is_rec, |d| {
                            d.child(div().text_size(px(11.)).text_color(theme.danger).child(t!("settings.shortcuts.conflict")))
                        })
                        .child(div().flex().flex_wrap().justify_end().max_w(gpui::relative(0.6)).gap_1().children(chips))
                        .child(
                            div()
                                .id(SharedString::from(format!("reset-{id}")))
                                .flex_none()
                                .size(px(24.))
                                .when(custom, |d| {
                                    d.child(crate::ui::button::icon_button(
                                        theme,
                                        SharedString::from(format!("reset-icon-{id}")),
                                        "rotate-ccw",
                                        theme.muted,
                                    ))
                                })
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.reset_binding(id, cx);
                                })),
                        )
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.recording =
                                if this.recording.is_some_and(|r| r.id == id) { None } else { Some(Recording { id, index: None }) };
                            window.focus(&this.focus, cx);
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
        }

        if sections.is_empty() {
            sections.push(
                div().px_2().py_4().text_color(theme.muted).child(t!("settings.shortcuts.no_match", query = query)).into_any_element(),
            );
        }

        let any_custom = !cfg.bindings.is_empty();
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_4()
                    .pt_3()
                    .pb_2()
                    .border_b_1()
                    .border_color(theme.divider)
                    .child(crate::ui::text::page_title(
                        theme,
                        t!("settings.shortcuts.title"),
                        Some(if recording.is_some() {
                            t!("settings.shortcuts.recording_hint", backspace = platform::key_name("backspace")).into()
                        } else {
                            t!("settings.shortcuts.hint").into()
                        }),
                    ))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .when(any_custom, |d| {
                                d.child(
                                    crate::ui::button::button(theme, "reset-all", crate::ui::button::Variant::Link)
                                        .child(t!("settings.shortcuts.reset_all"))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.config.update(cx, |store, cx| {
                                                store.update_mut(cx, |c| c.clear_all_shortcut_overrides());
                                            });
                                            this.rebind(cx);
                                            cx.notify();
                                        })),
                                )
                            })
                            .child(search),
                    ),
            )
            .child(
                crate::ui::scrollbar::area(
                    "settings-bar",
                    &scroll,
                    theme,
                    div().id("shortcut-list").size_full().overflow_y_scroll().track_scroll(&scroll).px_3().pb_3().children(sections),
                )
                .flex_1()
                .min_h_0(),
            )
            .into_any_element()
    }
}

pub(crate) fn matches_query(row: &DefaultBinding, query: &str, cfg: &AppConfig) -> bool {
    let keys = keymap::keys_for(row.shortcut_id, cfg);
    let mut haystack = format!("{} {} {}", row.label(), row.english_label(), row.shortcut_id);
    for key in &keys {
        haystack.push(' ');
        haystack.push_str(key);
        haystack.push(' ');
        haystack.push_str(&platform::key_text(key));
    }
    let haystack = haystack.to_lowercase();
    query.split_whitespace().all(|word| haystack.contains(&word.to_lowercase()))
}

#[cfg(test)]
mod tests {
    use crate::commands::keymap;
    use crate::config::AppConfig;
    use crate::platform;

    #[test]
    fn search_matches_names_ids_and_keys() {
        let bold = keymap::DEFAULTS.iter().find(|b| b.shortcut_id == "bold").unwrap();
        let none = AppConfig::default();
        let key = keymap::keys_for("bold", &none)[0].clone();
        for query in ["bold", "BOLD", "Bold", &key, &platform::key_text(&key), ""] {
            assert!(super::matches_query(bold, query, &none), "{query:?}");
        }
        assert!(!super::matches_query(bold, "italic", &none));
        assert!(!super::matches_query(bold, "bold zzz", &none));
        let mut moved = AppConfig::default();
        moved.set_shortcut_override("bold", vec!["ctrl-alt-shift-9".to_string()]);
        assert!(super::matches_query(bold, "ctrl-alt-shift-9", &moved));
    }
}
