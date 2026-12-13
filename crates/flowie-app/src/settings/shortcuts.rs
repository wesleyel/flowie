//! Shortcuts settings tab: searchable shortcut list, live conflict badges, and interactive recording.

use gpui::{div, prelude::*, px, AnyElement, Context, SharedString, Window};

use crate::actions::{keymap, ActionGroup, ActionId, ActionSpec};
use crate::settings::SettingsPage;
use flowie_ui::components::{Button, HoverRow, IconButton, Keycap, ScrollArea, SettingsGroup, VisualIconSlot};
use flowie_ui::config::{default_quick_capture_hotkey, AppConfig};
use flowie_ui::i18n::t;
use flowie_ui::platform::{self, HotkeyError};
use flowie_ui::ui::icons::MD;
use flowie_ui::ui::styled::{h_flex, v_flex, StyledExt};
use flowie_ui::ui::theme::ActiveTheme;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RecordTarget {
    Shortcut { id: &'static str, index: Option<usize> },
    GlobalQuickCapture,
}

impl SettingsPage {
    pub(super) fn finish_recording(&mut self, recording: RecordTarget, stroke: Option<String>, cx: &mut Context<Self>) {
        match recording {
            RecordTarget::GlobalQuickCapture => {
                self.global_hotkey_reject = false;
                let os = platform::host(cx).capabilities().os;
                match stroke {
                    None => {
                        self.config.update(cx, |store, cx| {
                            store.update_mut(cx, |cfg| cfg.quick_capture_hotkey = Some(String::new()));
                        });
                    }
                    Some(raw) => {
                        let (mods, key) = platform::split_stroke(&raw);
                        let has_non_shift_mod = mods.iter().any(|m| matches!(*m, "cmd" | "ctrl" | "alt"));
                        if !has_non_shift_mod || mods.contains(&"fn") || key.is_empty() || raw.starts_with("mouse-") {
                            self.global_hotkey_reject = true;
                            cx.notify();
                            return;
                        }
                        let default_key = default_quick_capture_hotkey(os);
                        self.config.update(cx, |store, cx| {
                            store.update_mut(cx, |cfg| {
                                if default_key == Some(raw.as_str()) {
                                    cfg.quick_capture_hotkey = None;
                                } else {
                                    cfg.quick_capture_hotkey = Some(raw);
                                }
                            });
                        });
                    }
                }
            }
            RecordTarget::Shortcut { id, index } => {
                let default_keys = {
                    let defaults_only = AppConfig::default();
                    keymap::keys_for(id, &defaults_only)
                };
                let mut keys = {
                    let cfg = self.config.read(cx).config();
                    keymap::keys_for(id, cfg)
                };
                if let Some(index) = index {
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
                            cfg.clear_shortcut_override(id);
                        } else {
                            cfg.set_shortcut_override(id, keys);
                        }
                    });
                });
                self.rebind(cx);
            }
        }
    }

    fn reset_global_hotkey(&mut self, cx: &mut Context<Self>) {
        self.global_hotkey_reject = false;
        self.config.update(cx, |store, cx| {
            store.update_mut(cx, |cfg| cfg.quick_capture_hotkey = None);
        });
        cx.notify();
    }

    fn reset_binding(&mut self, id: &str, cx: &mut Context<Self>) {
        self.config.update(cx, |store, cx| {
            store.update_mut(cx, |cfg| cfg.clear_shortcut_override(id));
        });
        self.rebind(cx);
        cx.notify();
    }

    pub(super) fn render_shortcuts(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let scroll = self.scroll.clone();
        let recording = self.recording;
        let cfg = self.config.read(cx).config().clone();
        let conflicts = keymap::conflicts(&cfg);
        let query = self.shortcut_search_field.read(cx).text().to_string();
        let search = self.shortcut_search_field.clone();

        let k = theme.ui_scale;
        let narrow_form = f32::from(window.viewport_size().width) < 560. * k;
        let caps = platform::host(cx).capabilities().clone();
        let mut sections: Vec<AnyElement> = Vec::new();
        if caps.supports_global_hotkey && matches_global_query(&query, &cfg) {
            let effective = cfg.effective_quick_capture_hotkey(caps.os);
            let custom = cfg.quick_capture_hotkey.is_some();
            let is_rec = recording == Some(RecordTarget::GlobalQuickCapture);
            let hk_err = platform::global_hotkey_error(cx);
            let is_wayland_err = matches!(hk_err, Some(HotkeyError::UnsupportedOnWayland));
            let status_text: Option<(SharedString, gpui::Hsla)> = if self.global_hotkey_reject {
                Some((t!("settings.shortcuts.global_modifier_required").into(), theme.colors.danger))
            } else {
                match hk_err {
                    Some(HotkeyError::AlreadyInUse) => Some((t!("settings.shortcuts.global_in_use").into(), theme.colors.danger)),
                    Some(HotkeyError::InvalidShortcut(s)) => Some((s.into(), theme.colors.danger)),
                    Some(HotkeyError::Platform(msg)) => Some((msg.into(), theme.colors.danger)),
                    Some(HotkeyError::UnsupportedOnWayland | HotkeyError::UnsupportedPlatform) | None => None,
                }
            };
            let has_err = status_text.is_some();

            let chip: AnyElement = if is_rec {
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
            } else if let Some(ref key) = effective {
                Keycap::new(key).border_color((has_err || is_wayland_err).then(|| theme.colors.danger.opacity(0.6))).into_any_element()
            } else {
                div()
                    .text_size(theme.font_size.xs)
                    .text_color(theme.colors.muted)
                    .child(t!("settings.shortcuts.global_disabled"))
                    .into_any_element()
            };

            let subtitle: SharedString =
                if is_wayland_err { t!("settings.shortcuts.global_wayland").into() } else { t!("settings.shortcuts.global_hint").into() };

            let global_row = HoverRow::new("key-global-quick-capture")
                .h_flex()
                .gap_2()
                .px(px(8. * k))
                .my(px(4. * k))
                .min_h(px(36. * k))
                .py_1()
                .when(is_rec, |d| d.bg(theme.colors.row_selected))
                .child(VisualIconSlot::new(ActionId::QuickCapture.icon()).size(MD))
                .child(
                    v_flex().flex_1().min_w_0().child(div().truncate_line().child(t!("settings.shortcuts.global_quick_capture"))).child(
                        div()
                            .text_size(theme.font_size.xs)
                            .text_color(if is_wayland_err { theme.colors.danger } else { theme.colors.muted })
                            .child(subtitle),
                    ),
                )
                .when_some(status_text, |d, (msg, color)| d.child(div().text_size(theme.font_size.xs).text_color(color).child(msg)))
                .child(div().flex().items_center().justify_end().child(chip))
                .child(div().flex_none().size(px(24.)).when(custom, |d| {
                    d.child(IconButton::new("reset-global-quick-capture", "rotate-ccw").color(theme.colors.muted).on_click(cx.listener(
                        |this, _, _, cx| {
                            cx.stop_propagation();
                            this.reset_global_hotkey(cx);
                        },
                    )))
                }))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.global_hotkey_reject = false;
                    this.recording = if this.recording == Some(RecordTarget::GlobalQuickCapture) {
                        None
                    } else {
                        Some(RecordTarget::GlobalQuickCapture)
                    };
                    window.focus(&this.focus, cx);
                    cx.notify();
                }))
                .into_any_element();

            sections.push(SettingsGroup::new().title(t!("settings.shortcuts.global_group")).child(global_row).into_any_element());
        }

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
                let is_rec = matches!(recording, Some(RecordTarget::Shortcut { id: rid, .. }) if rid == id);

                let mut chips: Vec<AnyElement> = keys
                    .iter()
                    .enumerate()
                    .map(|(index, key)| {
                        let active = recording == Some(RecordTarget::Shortcut { id, index: Some(index) });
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
                                this.recording = Some(RecordTarget::Shortcut { id, index: Some(index) });
                                window.focus(&this.focus, cx);
                                cx.notify();
                            }))
                            .into_any_element()
                    })
                    .collect();
                chips.push(
                    Button::link(
                        SharedString::from(format!("add-{id}")),
                        if recording == Some(RecordTarget::Shortcut { id, index: None }) {
                            t!("settings.shortcuts.press_keys")
                        } else {
                            "+"
                        },
                    )
                    .h(px(20.))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.recording = Some(RecordTarget::Shortcut { id, index: None });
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
                            this.recording = if matches!(this.recording, Some(RecordTarget::Shortcut { id: rid, .. }) if rid == id) {
                                None
                            } else {
                                Some(RecordTarget::Shortcut { id, index: None })
                            };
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

        let any_custom = !cfg.bindings.is_empty() || cfg.quick_capture_hotkey.is_some();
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
                    .when(narrow_form, |d| d.flex_col().items_start())
                    .justify_between()
                    .px(px(20. * k))
                    .pt(px(16. * k))
                    .pb(px(12. * k))
                    .gap_3()
                    .divider_b(&theme)
                    .child(div().flex_1().min_w_0().text_size(theme.font_size.caption).text_color(theme.colors.muted).child(hint))
                    .child(
                        h_flex()
                            .when(narrow_form, |d| d.w_full().flex_wrap())
                            .gap_2()
                            .when(any_custom, |d| {
                                d.child(Button::link("reset-all", t!("settings.shortcuts.reset_all")).on_click(cx.listener(
                                    |this, _, _, cx| {
                                        this.global_hotkey_reject = false;
                                        this.config.update(cx, |store, cx| {
                                            store.update_mut(cx, |c| {
                                                c.clear_all_shortcut_overrides();
                                                c.quick_capture_hotkey = None;
                                            });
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

pub(crate) fn matches_global_query(query: &str, cfg: &AppConfig) -> bool {
    if query.trim().is_empty() {
        return true;
    }
    let mut haystack = format!(
        "{} {} quick capture global hotkey shortcut",
        t!("settings.shortcuts.global_group"),
        t!("settings.shortcuts.global_quick_capture")
    );
    if let Some(key) = cfg.effective_quick_capture_hotkey(platform::OS) {
        haystack.push(' ');
        haystack.push_str(&key);
        haystack.push(' ');
        haystack.push_str(&platform::key_text(&key));
    }
    let haystack = haystack.to_lowercase();
    query.split_whitespace().all(|word| haystack.contains(&word.to_lowercase()))
}

#[cfg(test)]
mod tests {
    use flowie_core::Tree;
    use flowie_doc::Workspace;
    use gpui::{AppContext as _, TestAppContext};

    use super::RecordTarget;
    use crate::actions::{keymap, ActionId};
    use crate::services::file_service::FileService;
    use crate::services::session::DocumentSession;
    use crate::settings::SettingsPage;
    use flowie_ui::command_schema::SettingsTabId;
    use flowie_ui::config::{default_quick_capture_hotkey, AppConfig, ConfigStore};
    use flowie_ui::platform;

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
        assert!(super::matches_global_query("quick capture", &none));
    }

    #[gpui::test]
    fn global_quick_capture_recording_rejects_unmodified_keys_disables_and_resets(cx: &mut TestAppContext) {
        cx.update(|cx| {
            platform::install_platform(platform::create_host(), cx);
        });
        let session = cx.new(|_| DocumentSession::new(Workspace::new(Tree::new()), None, &[], None));
        let config = cx.new(|_| ConfigStore::new(AppConfig::default()));
        let (_tx, rx) = futures::channel::mpsc::unbounded();
        let cfg_for_fs = config.clone();
        let file_service =
            cx.new(|cx| FileService::new(std::path::PathBuf::from("/tmp/flowie-test-settings.json"), None, cfg_for_fs, rx, cx));
        let page = cx.new(|cx| SettingsPage::new(SettingsTabId::Shortcuts, session, config.clone(), file_service, false, cx));

        // Bare key without a non-shift modifier is rejected.
        page.update(cx, |p, cx| p.finish_recording(RecordTarget::GlobalQuickCapture, Some("space".into()), cx));
        assert!(page.read_with(cx, |p, _| p.global_hotkey_reject));
        assert_eq!(config.read_with(cx, |s, _| s.config().quick_capture_hotkey.clone()), None);

        // Modified custom chord updates config.
        page.update(cx, |p, cx| p.finish_recording(RecordTarget::GlobalQuickCapture, Some("ctrl-alt-n".into()), cx));
        assert!(!page.read_with(cx, |p, _| p.global_hotkey_reject));
        assert_eq!(config.read_with(cx, |s, _| s.config().quick_capture_hotkey.clone()), Some("ctrl-alt-n".into()));

        // Backspace (`None`) disables the global hotkey (`Some("")`).
        page.update(cx, |p, cx| p.finish_recording(RecordTarget::GlobalQuickCapture, None, cx));
        assert_eq!(config.read_with(cx, |s, _| s.config().quick_capture_hotkey.clone()), Some(String::new()));
        assert_eq!(config.read_with(cx, |s, _| s.config().effective_quick_capture_hotkey(platform::OS)), None);

        // Recording the platform default stores `None` (clean settings.json).
        if let Some(def) = default_quick_capture_hotkey(platform::OS) {
            page.update(cx, |p, cx| p.finish_recording(RecordTarget::GlobalQuickCapture, Some(def.into()), cx));
            assert_eq!(config.read_with(cx, |s, _| s.config().quick_capture_hotkey.clone()), None);
        }
    }
}
