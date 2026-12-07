//! Shortcuts settings tab: searchable shortcut list, live conflict badges, and interactive recording.

use gpui::{div, prelude::*, px, AnyElement, Context, SharedString, Window};

use crate::commands::{keymap, ActionGroup, ActionSpec};
use crate::components::{Button, HoverRow, IconButton, Keycap, ScrollArea, SettingsGroup, VisualIconSlot};
use crate::config::AppConfig;
use crate::i18n::t;
use crate::pages::settings::SettingsPage;
use crate::platform;
use crate::ui::icons::MD;
use crate::ui::styled::{h_flex, v_flex, StyledExt};
use crate::ui::theme::ActiveTheme;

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
        let theme = cx.theme();
        let scroll = self.scroll.clone();
        let recording = self.recording;
        let cfg = self.config.read(cx).config().clone();
        let conflicts = keymap::conflicts(&cfg);
        let query = self.shortcut_search_field.read(cx).text().to_string();
        let search = self.shortcut_search_field.clone();

        let k = theme.ui_scale;
        let mut sections: Vec<AnyElement> = Vec::new();
        for group in ActionGroup::ALL {
            let rows: Vec<_> = keymap::rows().into_iter().filter(|r| r.group == group && matches_query(r, &query, &cfg)).collect();
            if rows.is_empty() {
                continue;
            }
            let mut items: Vec<AnyElement> = Vec::new();
            for row in rows {
                let Some(id) = row.shortcut_id else { continue };
                let keys = keymap::keys_for(id, &cfg);
                let custom = cfg.override_keys_for(id).is_some();
                let conflict = conflicts.contains(id);
                let is_rec = recording.is_some_and(|r| r.id == id);

                let mut chips: Vec<AnyElement> = keys
                    .iter()
                    .enumerate()
                    .map(|(index, key)| {
                        let active = recording.is_some_and(|r| r.id == id && r.index == Some(index));
                        let chip: AnyElement = if active {
                            h_flex()
                                .flex_none()
                                .h(px(20.))
                                .px(px(6.))
                                .rounded(theme.radius.sm)
                                .bg(theme.colors.elevated)
                                .border_1()
                                .border_color(theme.colors.accent)
                                .text_size(theme.font_size.xs)
                                .text_color(theme.colors.accent)
                                .whitespace_nowrap()
                                .child(t!("settings.shortcuts.press_keys"))
                                .into_any_element()
                        } else {
                            Keycap::new(key).border_color(conflict.then(|| theme.colors.danger.opacity(0.6))).into_any_element()
                        };
                        div()
                            .id(SharedString::from(format!("key-{id}-{index}")))
                            .cursor_pointer()
                            .child(chip)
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
                    Button::link(
                        SharedString::from(format!("add-{id}")),
                        if is_rec && recording.is_some_and(|r| r.index.is_none()) { t!("settings.shortcuts.press_keys") } else { "+" },
                    )
                    .h(px(20.))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.recording = Some(Recording { id, index: None });
                        window.focus(&this.focus, cx);
                        cx.notify();
                    }))
                    .into_any_element(),
                );

                items.push(
                    HoverRow::new(SharedString::from(format!("key-{id}")))
                        .h_flex()
                        .gap_2()
                        .px(px(8. * k))
                        .my(px(4. * k))
                        .min_h(px(30. * k))
                        .py_1()
                        .when(is_rec, |d| d.bg(theme.colors.row_selected))
                        .child(VisualIconSlot::new(row.icon).size(MD))
                        .child(div().flex_1().truncate_line().child(row.label()))
                        .when(conflict && !is_rec, |d| {
                            d.child(
                                div()
                                    .text_size(theme.font_size.xs)
                                    .text_color(theme.colors.danger)
                                    .child(t!("settings.shortcuts.conflict")),
                            )
                        })
                        .child(div().flex().flex_wrap().justify_end().max_w(gpui::relative(0.6)).gap_1().children(chips))
                        .child(div().flex_none().size(px(24.)).when(custom, |d| {
                            d.child(
                                IconButton::new(SharedString::from(format!("reset-icon-{id}")), "rotate-ccw")
                                    .color(theme.colors.muted)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.reset_binding(id, cx);
                                    })),
                            )
                        }))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.recording =
                                if this.recording.is_some_and(|r| r.id == id) { None } else { Some(Recording { id, index: None }) };
                            window.focus(&this.focus, cx);
                            cx.notify();
                        }))
                        .into_any_element(),
                );
            }
            sections.push(SettingsGroup::new().title(group.label()).children(items).into_any_element());
        }

        if sections.is_empty() {
            sections.push(
                div()
                    .px_2()
                    .py_4()
                    .text_color(theme.colors.muted)
                    .child(t!("settings.shortcuts.no_match", query = query))
                    .into_any_element(),
            );
        }

        let any_custom = !cfg.bindings.is_empty();
        let hint: SharedString = if recording.is_some() {
            t!("settings.shortcuts.recording_hint", backspace = platform::key_name("backspace")).into()
        } else {
            t!("settings.shortcuts.hint").into()
        };
        let body = self.tab_body("shortcut-list", cx, sections);
        v_flex()
            .size_full()
            .child(
                h_flex()
                    .justify_between()
                    .px(px(32. * k))
                    .pt(px(16. * k))
                    .pb(px(12. * k))
                    .gap_3()
                    .divider_b(&theme)
                    .child(div().flex_1().min_w_0().text_size(theme.font_size.caption).text_color(theme.colors.muted).child(hint))
                    .child(
                        h_flex()
                            .gap_3()
                            .when(any_custom, |d| {
                                d.child(Button::link("reset-all", t!("settings.shortcuts.reset_all")).on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.config.update(cx, |store, cx| {
                                            store.update_mut(cx, |c| c.clear_all_shortcut_overrides());
                                        });
                                        this.rebind(cx);
                                        cx.notify();
                                    },
                                )))
                            })
                            .child(search),
                    ),
            )
            .child(ScrollArea::new("settings-bar", &scroll, body).flex_1().min_h_0())
            .into_any_element()
    }
}

pub(crate) fn matches_query(row: &ActionSpec, query: &str, cfg: &AppConfig) -> bool {
    let Some(sid) = row.shortcut_id else { return false };
    let keys = keymap::keys_for(sid, cfg);
    let mut haystack = format!("{} {} {} {}", row.label(), row.english_label(), sid, row.aliases());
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
    use crate::commands::{keymap, ActionId};
    use crate::config::AppConfig;
    use crate::platform;

    #[test]
    fn search_matches_names_ids_and_keys() {
        let bold = ActionId::Bold.spec();
        let none = AppConfig::default();
        let key = keymap::keys_for("bold", &none)[0].clone();
        for query in ["bold", "BOLD", "Bold", "strong", &key, &platform::key_text(&key), ""] {
            assert!(super::matches_query(bold, query, &none), "{query:?}");
        }
        assert!(!super::matches_query(bold, "italic", &none));
        assert!(!super::matches_query(bold, "bold zzz", &none));
        let mut moved = AppConfig::default();
        moved.set_shortcut_override("bold", vec!["ctrl-alt-shift-9".to_string()]);
        assert!(super::matches_query(bold, "ctrl-alt-shift-9", &moved));
    }
}
