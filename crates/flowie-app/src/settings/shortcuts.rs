//! Shortcuts settings tab: searchable shortcut list, live conflict badges, and interactive recording.

use gpui::{prelude::*, AnyElement, Context, SharedString, Window};

use crate::actions::{actions, keymap, ActionGroup, ActionId, ActionSpec};
use crate::command_schema::TriggerChord;
use crate::config::{default_quick_capture_hotkey, AppConfig};
use crate::settings::SettingsPage;
use flowie_ui::components::settings::{ShortcutBindingRow, ShortcutControlsView, ShortcutKeySlot, ShortcutList, ShortcutRowIntent};
use flowie_ui::i18n::t;
use flowie_ui::platform::{self, HotkeyError};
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

    fn project_global_shortcut_row(&self, cfg: &AppConfig, os: platform::Os, hk_err: Option<HotkeyError>) -> ShortcutBindingRow {
        let effective = cfg.effective_quick_capture_hotkey(os);
        let custom = cfg.quick_capture_hotkey.is_some();
        let is_rec = self.recording == Some(RecordTarget::GlobalQuickCapture);
        let is_wayland_err = matches!(hk_err, Some(HotkeyError::UnsupportedOnWayland));
        let warning_note: Option<SharedString> = if self.global_hotkey_reject {
            Some(t!("settings.shortcuts.global_modifier_required").into())
        } else {
            match hk_err {
                Some(HotkeyError::AlreadyInUse) => Some(t!("settings.shortcuts.global_in_use").into()),
                Some(HotkeyError::InvalidShortcut(s)) => Some(s.into()),
                Some(HotkeyError::Platform(msg)) => Some(msg.into()),
                Some(HotkeyError::UnsupportedOnWayland | HotkeyError::UnsupportedPlatform) | None => None,
            }
        };
        let has_err = warning_note.is_some();
        let subtitle: SharedString =
            if is_wayland_err { t!("settings.shortcuts.global_wayland").into() } else { t!("settings.shortcuts.global_hint").into() };

        ShortcutBindingRow {
            id: "key-global-quick-capture".into(),
            icon: ActionId::QuickCapture.icon(),
            title: t!("settings.shortcuts.global_quick_capture").into(),
            subtitle: Some((subtitle, is_wayland_err)),
            warning_note,
            recording: is_rec,
            controls: ShortcutControlsView::SingleKey {
                stroke: effective.map(SharedString::from),
                danger: has_err || is_wayland_err,
                recording: is_rec,
                disabled_label: t!("settings.shortcuts.global_disabled").into(),
            },
            reset_id: custom.then(|| "reset-global-quick-capture".into()),
            press_keys_label: t!("settings.shortcuts.press_keys"),
        }
    }

    fn project_action_shortcut_row(
        &self,
        row: &ActionSpec,
        id: &'static str,
        cfg: &AppConfig,
        conflicts: Option<&keymap::BindingConflicts>,
    ) -> (ShortcutBindingRow, Vec<usize>) {
        let keys = keymap::keys_for(id, cfg);
        let custom = cfg.override_keys_for(id).is_some();
        let is_rec = matches!(self.recording, Some(RecordTarget::Shortcut { id: rid, .. }) if rid == id);
        let warning_slots = conflicts.map(|c| conflict_slots(&keys, c)).unwrap_or_default();
        let slots: Vec<ShortcutKeySlot> = keys
            .into_iter()
            .enumerate()
            .map(|(index, key)| ShortcutKeySlot {
                id: SharedString::from(format!("key-{id}-{index}")),
                index,
                stroke: key.into(),
                recording: self.recording == Some(RecordTarget::Shortcut { id, index: Some(index) }),
            })
            .collect();
        let adding = self.recording == Some(RecordTarget::Shortcut { id, index: None });
        let projected = ShortcutBindingRow {
            id: SharedString::from(format!("key-{id}")),
            icon: row.icon,
            title: row.label().into(),
            subtitle: conflicts.filter(|_| !is_rec).map(|c| (conflict_note(c), true)),
            warning_note: None,
            recording: is_rec,
            controls: ShortcutControlsView::MultiKey { slots, add_id: SharedString::from(format!("add-{id}")), adding, danger: false },
            reset_id: custom.then(|| SharedString::from(format!("reset-icon-{id}"))),
            press_keys_label: t!("settings.shortcuts.press_keys"),
        };
        (projected, warning_slots)
    }

    fn on_global_shortcut_intent(&mut self, intent: ShortcutRowIntent, window: &mut Window, cx: &mut Context<Self>) {
        match intent {
            ShortcutRowIntent::Reset => self.reset_global_hotkey(cx),
            ShortcutRowIntent::ToggleRow | ShortcutRowIntent::SelectSlot(_) | ShortcutRowIntent::AddBinding => {
                self.global_hotkey_reject = false;
                let next =
                    if self.recording == Some(RecordTarget::GlobalQuickCapture) { None } else { Some(RecordTarget::GlobalQuickCapture) };
                self.set_recording(next, cx);
                window.focus(&self.focus, cx);
                cx.notify();
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn begin_recording_shortcut(&mut self, id: &'static str, index: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        let intent = match index {
            Some(i) => ShortcutRowIntent::SelectSlot(i),
            None => ShortcutRowIntent::AddBinding,
        };
        self.on_action_shortcut_intent(id, intent, window, cx);
    }

    #[cfg(test)]
    pub(crate) fn is_recording(&self) -> bool {
        self.recording.is_some()
    }

    #[cfg(test)]
    pub(crate) fn shortcut_search_field(&self) -> gpui::Entity<flowie_ui::components::TextField> {
        self.shortcut_search_field.clone()
    }

    fn on_action_shortcut_intent(&mut self, id: &'static str, intent: ShortcutRowIntent, window: &mut Window, cx: &mut Context<Self>) {
        match intent {
            ShortcutRowIntent::SelectSlot(index) => {
                self.set_recording(Some(RecordTarget::Shortcut { id, index: Some(index) }), cx);
                window.focus(&self.focus, cx);
                cx.notify();
            }
            ShortcutRowIntent::AddBinding => {
                self.set_recording(Some(RecordTarget::Shortcut { id, index: None }), cx);
                window.focus(&self.focus, cx);
                cx.notify();
            }
            ShortcutRowIntent::Reset => self.reset_binding(id, cx),
            ShortcutRowIntent::ToggleRow => {
                let next = if matches!(self.recording, Some(RecordTarget::Shortcut { id: rid, .. }) if rid == id) {
                    None
                } else {
                    Some(RecordTarget::Shortcut { id, index: None })
                };
                self.set_recording(next, cx);
                window.focus(&self.focus, cx);
                cx.notify();
            }
        }
    }

    pub(super) fn render_shortcuts(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let scroll = self.scroll.clone();
        let recording = self.recording;
        let cfg = self.config.read(cx).config().clone();
        let conflicts = keymap::binding_conflicts_on(platform::OS, &cfg);
        let query = self.shortcut_search_field.read(cx).text().to_string();
        let search = self.shortcut_search_field.clone();

        let k = theme.ui_scale;
        let narrow_form = flowie_ui::components::settings::settings_pane_width(window, cx) < 580. * k;
        let shortcuts = ShortcutList::new(&theme, narrow_form);
        let caps = platform::host(cx).capabilities().clone();
        let mut sections: Vec<AnyElement> = Vec::new();
        if caps.supports_global_hotkey && matches_global_query(&query, &cfg) {
            let projected = self.project_global_shortcut_row(&cfg, caps.os, platform::global_hotkey_error(cx));
            let entity = cx.entity();
            let global_row = shortcuts.binding_row(projected, move |intent, window, app| {
                entity.update(app, |this, cx| this.on_global_shortcut_intent(intent, window, cx));
            });
            sections.push(shortcuts.group(t!("settings.shortcuts.global_group")).child(global_row).into_any_element());
        }

        for group in ActionGroup::ALL {
            let rows: Vec<_> = keymap::rows().into_iter().filter(|r| r.group == group && matches_query(r, &query, &cfg)).collect();
            if rows.is_empty() {
                continue;
            }
            let mut items: Vec<AnyElement> = Vec::new();
            for row in rows {
                let Some(id) = row.shortcut_id else { continue };
                let (projected, slots) = self.project_action_shortcut_row(row, id, &cfg, conflicts.get(id));
                let entity = cx.entity();
                items.push(shortcuts.binding_row_with_conflicts(projected, &slots, move |intent, window, app| {
                    entity.update(app, |this, cx| this.on_action_shortcut_intent(id, intent, window, cx));
                }));
            }
            sections.push(shortcuts.group(group.label()).children(items).into_any_element());
        }

        if sections.is_empty() {
            sections.push(shortcuts.empty_state(t!("settings.shortcuts.no_match", query = query)));
        }

        let any_custom = !cfg.bindings.is_empty() || cfg.quick_capture_hotkey.is_some();
        let hint: SharedString = if recording.is_some() {
            t!("settings.shortcuts.recording_hint", backspace = platform::key_name("backspace")).into()
        } else {
            t!("settings.shortcuts.hint").into()
        };
        let body = self.tab_body("shortcut-list", cx, sections);
        shortcuts.page_frame(
            hint,
            any_custom.then(|| t!("settings.shortcuts.reset_all")),
            search,
            &scroll,
            body,
            cx.listener(|this, _, _, cx| {
                this.global_hotkey_reject = false;
                this.config.update(cx, |store, cx| {
                    store.update_mut(cx, |c| {
                        c.clear_all_shortcut_overrides();
                        c.quick_capture_hotkey = None;
                    });
                });
                this.rebind(cx);
                cx.notify();
            }),
        )
    }
}

fn conflict_slots(keys: &[String], conflicts: &keymap::BindingConflicts) -> Vec<usize> {
    keys.iter().enumerate().filter_map(|(i, raw)| conflicts.chords.contains(&TriggerChord::parse_str(raw)?).then_some(i)).collect()
}

fn conflict_note(conflicts: &keymap::BindingConflicts) -> SharedString {
    let mut note = t!("settings.shortcuts.conflict").to_string();
    // Include the other gesture: a sequence can conflict even when it is
    // longer than the highlighted key. Never fall back to an internal id.
    for (id, chord) in conflicts.peers.iter().take(2) {
        if let Some(action) = actions::by_shortcut_id(id) {
            note.push_str(" · ");
            note.push_str(action.label());
            if let Some(sequence) = chord {
                note.push(' ');
                note.push_str(&platform::key_text(sequence.as_str()));
            }
        }
    }
    if conflicts.peers.len() > 2 {
        note.push_str(" …");
    }
    note.into()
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

    use super::{conflict_note, conflict_slots, RecordTarget};
    use crate::actions::{keymap, ActionId};
    use crate::command_schema::SettingsTabId;
    use crate::config::{default_quick_capture_hotkey, AppConfig};
    use crate::services::config_store::ConfigStore;
    use crate::services::file_service::FileService;
    use crate::services::session::DocumentSession;
    use crate::settings::SettingsPage;
    use flowie_ui::platform;

    #[test]
    fn shortcut_conflicts_identify_only_affected_slots_and_the_other_visible_action() {
        let os = platform::Os::Web;
        let mut cfg = AppConfig::default();
        cfg.set_shortcut_override("bold", vec!["ctrl-alt-8".into(), "ctrl-alt-9".into()]);
        cfg.set_shortcut_override("italic", vec!["ctrl-alt-9".into()]);
        let keys = keymap::keys_on(os, "bold", &cfg);
        let conflicts = keymap::binding_conflicts_on(os, &cfg);
        assert_eq!(conflict_slots(&keys, &conflicts["bold"]), [1]);
        assert!(conflict_note(&conflicts["bold"]).contains(ActionId::Italic.label()));
        assert!(conflict_note(&conflicts["italic"]).contains(ActionId::Bold.label()));

        let sequence = "ctrl-alt-9 ctrl-i";
        cfg.set_shortcut_override("italic", vec![sequence.into()]);
        let conflicts = keymap::binding_conflicts_on(os, &cfg);
        assert_eq!(conflict_slots(&keys, &conflicts["bold"]), [1]);
        assert!(conflict_note(&conflicts["bold"]).contains(platform::key_text(sequence).as_str()));
        cfg.set_shortcut_override("bold", vec!["ctrl-alt-9 ctrl-b".into()]);
        assert!(!keymap::binding_conflicts_on(os, &cfg).contains_key("bold"));

        cfg.set_shortcut_override("bold", vec!["ctrl-alt-8".into(), "mouse-back".into()]);
        let conflicts = keymap::binding_conflicts_on(os, &cfg);
        assert_eq!(conflict_slots(&keymap::keys_on(os, "bold", &cfg), &conflicts["bold"]), [1]);
        assert!(conflicts["bold"].peers.iter().any(|(id, _)| *id == "page-back"));
    }

    #[test]
    fn shortcut_conflicts_respect_context_and_never_publish_private_targets() {
        use crate::command_schema::{BindingTarget, KeybindingRule, TriggerChord, WhenExpr};

        let os = platform::Os::Linux;
        let mut cfg = AppConfig::default();
        cfg.set_shortcut_override("bold", vec!["ctrl-alt-8".into(), "ctrl-alt-9".into()]);
        cfg.bindings.push(KeybindingRule {
            shortcut_id: None,
            chord: TriggerChord::Keys("ctrl-alt-9".into()),
            when: Some(WhenExpr("selecting".into())),
            target: Some(BindingTarget::simple("private.command")),
        });
        assert!(!keymap::binding_conflicts_on(os, &cfg).contains_key("bold"));
        cfg.bindings.last_mut().unwrap().when = None;
        let conflicts = keymap::binding_conflicts_on(os, &cfg);
        assert_eq!(conflict_slots(&keymap::keys_on(os, "bold", &cfg), &conflicts["bold"]), [1]);
        assert!(conflicts["bold"].peers.is_empty());
        assert_eq!(&*conflict_note(&conflicts["bold"]), flowie_ui::i18n::text("settings.shortcuts.conflict"));
    }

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

        let toggle_theme = ActionId::ToggleTheme.spec();
        for query in
            ["主题", "切换主题", "明暗", "明暗切换", "黑白", "浅色模式", "深色模式", "夜间模式", "theme", "light", "dark", "toggle-theme"]
        {
            assert!(super::matches_query(toggle_theme, query, &none), "{query:?}");
        }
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

        // Customizing and resetting the toggle-theme shortcut via Settings → Shortcuts.
        let default_theme_key = keymap::keys_for("toggle-theme", &AppConfig::default());
        assert_eq!(default_theme_key, vec![if platform::OS == platform::Os::Mac { "cmd-shift-l" } else { "ctrl-shift-l" }]);
        page.update(cx, |p, cx| {
            p.finish_recording(RecordTarget::Shortcut { id: "toggle-theme", index: Some(0) }, Some("alt-shift-l".into()), cx)
        });
        assert_eq!(config.read_with(cx, |s, _| keymap::keys_for("toggle-theme", s.config())), vec!["alt-shift-l"]);
        assert_eq!(config.read_with(cx, |s, _| s.config().override_keys_for("toggle-theme")), Some(vec!["alt-shift-l".to_string()]));
        page.update(cx, |p, cx| p.reset_binding("toggle-theme", cx));
        assert_eq!(config.read_with(cx, |s, _| keymap::keys_for("toggle-theme", s.config())), default_theme_key);
        assert_eq!(config.read_with(cx, |s, _| s.config().override_keys_for("toggle-theme")), None);
    }
}
