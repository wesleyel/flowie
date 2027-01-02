use gpui::{
    div, point, prelude::*, px, AnyElement, Context, Entity, EntityInputHandler, Render, ScrollHandle, SharedString, TestAppContext, Window,
};

use flowie_ui::components::settings::{
    compact_settings_layout, font_picker_id, next_font_index, parse_theme_mode_id, settings_tab_body, stepped_nav_tab, swatch_columns,
    sync_conflict_row, theme_mode_id, AboutContactProps, AboutHero, AboutTabIntent, AboutTabProps, AboutToggleRowProps, AboutUpdateAction,
    AboutUpdatesProps, AgentHttpProps, AgentTabIntent, AgentTabProps, AppearanceTabIntent, AppearanceTabProps, CopyableCodeBlock,
    CustomThemesRowProps, EditorTabIntent, EditorTabProps, FontPickerProps, GeneralCloseActionProps, GeneralDataControl,
    GeneralFileRowProps, GeneralTabIntent, GeneralTabProps, LostCopyCard, SettingsNavItem, SettingsNavSection, SettingsShell,
    SettingsShellIntent, ShortcutBindingRow, ShortcutControlsView, ShortcutKeySlot, ShortcutList, ShortcutRowIntent, SizeStepperProps,
    SyncConflictIntent, SyncConflictView, SyncLostCopiesProps, SyncModeOption, SyncServerFieldsProps, SyncStartOverProps, SyncStatusTone,
    SyncStatusView, SyncTabIntent, SyncTabProps, ThemeGallery, ThemePick, ThemeSample,
};
use flowie_ui::components::{Choice, Segment, Segmented, SettingRow, SettingsGroup, Stepper, Switch, TextField, VisualIcon};
use flowie_ui::config::{ContentWidth, FontRole, LineSpacing, MathAlign, MathFontChoice, ThemeMode};
use flowie_ui::text::selectable::SelectableText;
use flowie_ui::ui::styled::v_flex;
use flowie_ui::ui::theme::{ActiveTheme, ThemeOptions, ThemeRegistry};

use crate::{click_and_draw, draw, focus_and_type, init_default_theme, mount_view, resize_and_draw, set_window_theme, win};

fn builtin_theme_samples(dark: bool, limit: usize, id_prefix: &str, selected: &str, show_eye_care: bool) -> Vec<ThemeSample> {
    ThemeRegistry::builtin()
        .themes()
        .iter()
        .filter(|e| e.dark == dark)
        .take(limit)
        .map(|e| ThemeSample {
            id: SharedString::from(format!("{id_prefix}{}", e.id)),
            key: e.id,
            name: e.name,
            swatch: e.swatch,
            eye_care: (show_eye_care && e.eye_care).then_some("Eye Care"),
            selected: e.id == selected,
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ConsumerSettingsTab {
    About,
    General,
    Editor,
    Shortcuts,
    Appearance,
    Agent,
    Sync,
}

impl ConsumerSettingsTab {
    fn as_str(self) -> &'static str {
        match self {
            Self::About => "about",
            Self::General => "general",
            Self::Editor => "editor",
            Self::Shortcuts => "shortcuts",
            Self::Appearance => "appearance",
            Self::Agent => "agent",
            Self::Sync => "sync",
        }
    }
}

/// Pure in-memory Settings consumer exercising `SettingsShell`, `SettingsGroup`,
/// `SettingRow`, `Switch`, `Segmented`, `Stepper`, `ThemeGallery`, `ShortcutList`
/// (`binding_row` + `page_frame`), `SyncStatusView`, and `sync_conflict_row`
/// without any store, database, sync runtime, or platform host.
struct StandaloneSettingsConsumer {
    tab: ConsumerSettingsTab,
    compact_nav_open: bool,
    reveal_active: bool,
    search_field: Entity<TextField>,
    shortcut_search_field: Entity<TextField>,
    nav_scroll: ScrollHandle,
    body_scroll: ScrollHandle,
    selected_theme: &'static str,
    ui_size: u8,
    paragraph_enter: &'static str,
    content_width: ContentWidth,
    math_align: MathAlign,
    typewriter_mode: bool,
    bold_keys: Vec<String>,
    recording_slot: Option<Option<usize>>,
    conflict_copies: Vec<(usize, String, String)>,
    restored_conflicts: Vec<usize>,
    dismissed_conflicts: Vec<usize>,
    store_opened: usize,
    shell_intents: Vec<SettingsShellIntent<ConsumerSettingsTab>>,
    shortcut_intents: Vec<ShortcutRowIntent>,
}

impl StandaloneSettingsConsumer {
    fn new(cx: &mut Context<Self>) -> Self {
        let host = cx.weak_entity();
        let search_field = cx.new(|cx| {
            TextField::new(cx).with_placeholder("Search settings…").on_change(move |text, _, cx| {
                let query = text.to_owned();
                let _ = host.update(cx, |this, cx| {
                    let matches = Self::matching_tabs_for(&query);
                    if !matches.contains(&this.tab) {
                        if let Some(&first) = matches.first() {
                            this.tab = first;
                        }
                    }
                    cx.notify();
                });
            })
        });
        let sc_host = cx.weak_entity();
        let shortcut_search_field = cx.new(|cx| {
            TextField::new(cx).with_placeholder("Filter shortcuts…").on_change(move |_, _, cx| {
                let _ = sc_host.update(cx, |_, cx| cx.notify());
            })
        });
        Self {
            tab: ConsumerSettingsTab::Editor,
            compact_nav_open: false,
            reveal_active: true,
            search_field,
            shortcut_search_field,
            nav_scroll: ScrollHandle::new(),
            body_scroll: ScrollHandle::new(),
            selected_theme: "flowie-light",
            ui_size: 13,
            paragraph_enter: "newline",
            content_width: ContentWidth::Medium,
            math_align: MathAlign::Center,
            typewriter_mode: false,
            bold_keys: vec!["cmd-b".to_owned(), "ctrl-b".to_owned()],
            recording_slot: None,
            conflict_copies: vec![
                (0, "Note of Project Plan · 2026-12-14 09:00".to_owned(), "Earlier remote note draft".to_owned()),
                (1, "Text of Architecture · 2026-12-14 10:30".to_owned(), "Conflicting heading draft".to_owned()),
            ],
            restored_conflicts: Vec::new(),
            dismissed_conflicts: Vec::new(),
            store_opened: 0,
            shell_intents: Vec::new(),
            shortcut_intents: Vec::new(),
        }
    }

    fn all_tabs() -> [(&'static str, &'static [(ConsumerSettingsTab, &'static str, &'static str)]); 2] {
        const OPTIONS: &[(ConsumerSettingsTab, &str, &str)] = &[
            (ConsumerSettingsTab::Editor, "edit-3", "Editor"),
            (ConsumerSettingsTab::Appearance, "sun", "Appearance"),
            (ConsumerSettingsTab::Shortcuts, "command", "Shortcuts"),
        ];
        const INTEGRATIONS: &[(ConsumerSettingsTab, &str, &str)] = &[(ConsumerSettingsTab::Sync, "refresh-cw", "Sync")];
        [("Options", OPTIONS), ("Integrations", INTEGRATIONS)]
    }

    fn matching_tabs_for(query: &str) -> Vec<ConsumerSettingsTab> {
        let q = query.trim().to_ascii_lowercase();
        Self::all_tabs()
            .into_iter()
            .flat_map(|(_, items)| items.iter())
            .filter(|(_, _, label)| q.is_empty() || label.to_ascii_lowercase().contains(&q))
            .map(|(tab, _, _)| *tab)
            .collect()
    }

    fn project_sections(&self, cx: &gpui::App) -> (Vec<SettingsNavSection<ConsumerSettingsTab>>, Option<gpui::SharedString>) {
        let q = self.search_field.read(cx).text().trim().to_ascii_lowercase();
        let mut active_label = None;
        let sections = Self::all_tabs()
            .into_iter()
            .filter_map(|(title, items)| {
                let mut out = Vec::new();
                for &(tab, icon, label) in items {
                    if tab == self.tab {
                        active_label = Some(gpui::SharedString::from(label));
                    }
                    if q.is_empty() || label.to_ascii_lowercase().contains(&q) {
                        out.push(SettingsNavItem {
                            tab,
                            element_id: gpui::SharedString::from(format!("consumer-settings-tab-{}", tab.as_str())),
                            icon,
                            label: label.into(),
                            badge: (tab == ConsumerSettingsTab::Sync).then(|| "Beta".into()),
                        });
                    }
                }
                (!out.is_empty()).then(|| SettingsNavSection { id: title, title: title.into(), collapsed: None, items: out })
            })
            .collect();
        (sections, active_label)
    }

    fn on_shell_intent(&mut self, intent: SettingsShellIntent<ConsumerSettingsTab>, window: &mut Window, cx: &mut Context<Self>) {
        self.shell_intents.push(intent);
        let compact = compact_settings_layout(f32::from(window.viewport_size().width), cx.theme().ui_scale);
        match intent {
            SettingsShellIntent::SelectTab(tab) => {
                self.tab = tab;
                if compact {
                    self.compact_nav_open = false;
                }
                cx.notify();
            }
            SettingsShellIntent::ToggleSection(_) => {}
            SettingsShellIntent::ToggleCompactNav => {
                self.compact_nav_open = !self.compact_nav_open;
                cx.notify();
            }
        }
    }

    fn render_editor_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let para_controls = Segmented::new().children(["split", "newline"].into_iter().map(|mode| {
            Segment::new(gpui::SharedString::from(format!("consumer-para-{mode}")), mode == self.paragraph_enter).label(mode).on_click(
                cx.listener(move |this, _, _, cx| {
                    this.paragraph_enter = mode;
                    cx.notify();
                }),
            )
        }));
        let width_controls = Segmented::new().children(ContentWidth::ALL.into_iter().map(|w| {
            Segment::new(gpui::SharedString::from(format!("consumer-width-{}", w.id())), w == self.content_width).label(w.id()).on_click(
                cx.listener(move |this, _, _, cx| {
                    this.content_width = w;
                    cx.notify();
                }),
            )
        }));
        let math_controls = Segmented::new().children(MathAlign::ALL.into_iter().map(|m| {
            Segment::new(gpui::SharedString::from(format!("consumer-math-{}", m.id())), m == self.math_align).label(m.id()).on_click(
                cx.listener(move |this, _, _, cx| {
                    this.math_align = m;
                    cx.notify();
                }),
            )
        }));
        let typewriter_on = self.typewriter_mode;
        let typewriter = Switch::new("consumer-typewriter", typewriter_on).on_click(cx.listener(move |this, _, _, cx| {
            this.typewriter_mode = !typewriter_on;
            cx.notify();
        }));
        let group = SettingsGroup::new()
            .title("Editor Preferences")
            .child(SettingRow::new("Paragraph Return").description("Behavior of Enter in paragraphs").control(para_controls))
            .child(SettingRow::new("Reading Width").control(width_controls))
            .child(SettingRow::new("Math Alignment").control(math_controls))
            .child(SettingRow::new("Typewriter Mode").inline_control(typewriter));
        settings_tab_body("consumer-editor-body", &self.body_scroll, &theme, [group.into_any_element()])
    }

    fn render_appearance_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let samples = builtin_theme_samples(false, 3, "consumer-theme-", self.selected_theme, true);
        let gallery = ThemeGallery::new(&theme, 3).render(samples, |ThemePick(id)| {
            cx.listener(move |this, _, _, cx| {
                this.selected_theme = id;
                cx.notify();
            })
        });
        let shown = self.ui_size;
        let stepper = Stepper::new("consumer-ui-size", format!("{shown} px"))
            .can_decrement(shown > 12)
            .can_increment(shown < 18)
            .on_decrement(cx.listener(|this, _, _, cx| {
                this.ui_size = this.ui_size.saturating_sub(1).max(12);
                cx.notify();
            }))
            .on_increment(cx.listener(|this, _, _, cx| {
                this.ui_size = (this.ui_size + 1).min(18);
                cx.notify();
            }));
        let group = SettingsGroup::new()
            .title("Appearance")
            .child(SettingRow::new("Light Theme").stacked().control(gallery))
            .child(SettingRow::new("Interface Size").control(stepper));
        settings_tab_body("consumer-appearance-body", &self.body_scroll, &theme, [group.into_any_element()])
    }

    fn render_shortcuts_tab(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let compact = f32::from(window.viewport_size().width) < 580. * theme.ui_scale;
        let list = ShortcutList::new(&theme, compact);
        let slots: Vec<ShortcutKeySlot> = self
            .bold_keys
            .iter()
            .enumerate()
            .map(|(ix, key)| ShortcutKeySlot {
                id: gpui::SharedString::from(format!("consumer-bold-slot-{ix}")),
                index: ix,
                stroke: key.clone().into(),
                recording: self.recording_slot == Some(Some(ix)),
            })
            .collect();
        let custom = self.bold_keys != vec!["cmd-b".to_owned()];
        let entity = cx.entity();
        let row = list.binding_row(
            ShortcutBindingRow {
                id: "consumer-key-bold".into(),
                icon: VisualIcon::Svg("bold"),
                title: "Bold".into(),
                subtitle: None,
                warning_note: None,
                recording: self.recording_slot.is_some(),
                controls: ShortcutControlsView::MultiKey {
                    slots,
                    add_id: "consumer-add-bold".into(),
                    adding: self.recording_slot == Some(None),
                    danger: false,
                },
                reset_id: custom.then(|| "consumer-reset-bold".into()),
                press_keys_label: "Press keys…",
            },
            move |intent, _, app| {
                entity.update(app, |this, cx| {
                    this.shortcut_intents.push(intent);
                    match intent {
                        ShortcutRowIntent::SelectSlot(ix) => this.recording_slot = Some(Some(ix)),
                        ShortcutRowIntent::AddBinding => this.recording_slot = Some(None),
                        ShortcutRowIntent::Reset => {
                            this.bold_keys = vec!["cmd-b".to_owned()];
                            this.recording_slot = None;
                        }
                        ShortcutRowIntent::ToggleRow => {
                            this.recording_slot = if this.recording_slot.is_some() { None } else { Some(None) };
                        }
                    }
                    cx.notify();
                });
            },
        );
        let group = list.group("Formatting").child(row).into_any_element();
        let body = settings_tab_body("consumer-shortcuts-body", &self.body_scroll, &theme, [group]);
        list.page_frame(
            "Click any shortcut to rebind".into(),
            custom.then_some("Reset all"),
            self.shortcut_search_field.clone(),
            &self.body_scroll,
            body,
            cx.listener(|this, _, _, cx| {
                this.bold_keys = vec!["cmd-b".to_owned()];
                this.recording_slot = None;
                cx.notify();
            }),
        )
    }

    fn render_sync_tab(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let status = SyncStatusView {
            icon: "cloud",
            tone: SyncStatusTone::Problem,
            title: "iCloud requires App Store build".into(),
            time: Some("12:00".into()),
            detail: Some("Switch to self-hosted sync or install from the App Store".into()),
            store_action_label: Some("Open App Store"),
        }
        .paint(
            &theme,
            cx.listener(|this, _, _, cx| {
                this.store_opened += 1;
                cx.notify();
            }),
        );
        let conn = SettingsGroup::new().title("Connection").child(SettingRow::untitled().stacked().control(status)).into_any_element();

        let conflict_rows: Vec<_> = self
            .conflict_copies
            .iter()
            .map(|(ix, summary, excerpt)| {
                let entity = cx.entity();
                sync_conflict_row(
                    SyncConflictView {
                        index: *ix,
                        summary: summary.clone().into(),
                        excerpt: excerpt.clone().into(),
                        restore_label: "Restore",
                        dismiss_label: "Dismiss",
                    },
                    move |intent, _, app| {
                        entity.update(app, |this, cx| {
                            match intent {
                                SyncConflictIntent::Restore(id) => this.restored_conflicts.push(id),
                                SyncConflictIntent::Dismiss(id) => this.dismissed_conflicts.push(id),
                            }
                            this.conflict_copies.retain(|(cid, _, _)| match intent {
                                SyncConflictIntent::Restore(id) | SyncConflictIntent::Dismiss(id) => *cid != id,
                            });
                            cx.notify();
                        });
                    },
                )
            })
            .collect();
        let mut groups = vec![conn];
        if !conflict_rows.is_empty() {
            groups.push(SettingsGroup::new().title("Overwritten Copies").children(conflict_rows).into_any_element());
        }
        settings_tab_body("consumer-sync-body", &self.body_scroll, &theme, groups)
    }
}

impl Render for StandaloneSettingsConsumer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let compact = compact_settings_layout(f32::from(window.viewport_size().width), theme.ui_scale);
        if !compact && self.compact_nav_open {
            self.compact_nav_open = false;
        }
        let nav_open = compact && self.compact_nav_open;
        let (sections, active_label) = self.project_sections(cx);
        let content = (!nav_open).then(|| match self.tab {
            ConsumerSettingsTab::Editor => self.render_editor_tab(cx),
            ConsumerSettingsTab::Appearance => self.render_appearance_tab(cx),
            ConsumerSettingsTab::Shortcuts => self.render_shortcuts_tab(window, cx),
            _ => self.render_sync_tab(cx),
        });
        let entity = cx.entity();
        let (body, revealed) = SettingsShell {
            sections,
            active_tab: self.tab,
            active_label,
            heading_label: "Settings",
            back_label: "Back",
            empty_label: "No matching settings",
            side_pad: 16.,
            max_width: Some(1040.),
            compact_navigation_open: self.compact_nav_open,
            reveal_active: self.reveal_active,
            search_field: self.search_field.clone(),
            navigation_scroll: &self.nav_scroll,
            body_scroll: &self.body_scroll,
            self_scrolling_body: self.tab == ConsumerSettingsTab::Shortcuts,
        }
        .paint(content, window, cx, move |intent, window, app| {
            entity.update(app, |this, cx| this.on_shell_intent(intent, window, cx));
        });
        if revealed {
            self.reveal_active = false;
        }
        div().size_full().flex().justify_center().bg(theme.colors.bg).child(body)
    }
}

#[gpui::test]
fn settings_consumer_navigates_tabs_mutates_in_memory_controls_and_records_shortcuts(cx: &mut TestAppContext) {
    assert_eq!(
        stepped_nav_tab(&[ConsumerSettingsTab::Editor, ConsumerSettingsTab::Shortcuts], ConsumerSettingsTab::Editor, false),
        Some(ConsumerSettingsTab::Shortcuts)
    );

    init_default_theme(cx);

    let (view, cx) = mount_view(cx, win(1100., 760.), |_, cx| StandaloneSettingsConsumer::new(cx));

    // 1. Wide layout renders navigation rail + Editor body simultaneously.
    let (nav_scroll, search_field) = view.read_with(cx, |v, _| {
        assert!(!v.reveal_active, "initial draw must reveal the active nav tab");
        assert!(v.nav_scroll.bounds().size.width > px(180.));
        assert!(v.body_scroll.bounds().size.width > px(400.));
        (v.nav_scroll.clone(), v.search_field.clone())
    });

    // Click Appearance nav item (index 2 in nav: [0] NavSection("Options"), [1] Editor, [2] Appearance, [3] Shortcuts).
    let appearance_bounds = nav_scroll.bounds_for_item(2).expect("appearance nav item laid out");
    click_and_draw(cx, appearance_bounds.center());

    view.read_with(cx, |v, _| {
        assert_eq!(v.tab, ConsumerSettingsTab::Appearance);
        assert_eq!(v.shell_intents, vec![SettingsShellIntent::SelectTab(ConsumerSettingsTab::Appearance)]);
    });

    // 2. Click Shortcuts nav item (index 3) and interact with projected shortcut controls.
    let shortcuts_bounds = nav_scroll.bounds_for_item(3).expect("shortcuts nav item laid out");
    click_and_draw(cx, shortcuts_bounds.center());

    view.read_with(cx, |v, _| {
        assert_eq!(v.tab, ConsumerSettingsTab::Shortcuts);
        assert!(v.body_scroll.bounds().size.height > px(100.));
    });

    // Filter settings search to "sync" -> auto-switches to Sync tab and renders SyncStatusView + conflict cards.
    focus_and_type(cx, &search_field, "sync");

    view.read_with(cx, |v, _| {
        assert_eq!(v.tab, ConsumerSettingsTab::Sync);
        assert_eq!(v.conflict_copies.len(), 2);
    });

    // 3. Resize to compact phone width (390x680) + dark theme -> compact section bar toggles navigation drawer.
    set_window_theme(cx, ThemeOptions { dark: true, ui_size: 16, ..Default::default() });
    resize_and_draw(cx, win(390., 680.));

    click_and_draw(cx, point(px(195.), px(24.)));

    view.read_with(cx, |v, _| {
        assert!(v.compact_nav_open, "clicking compact section bar must open compact navigation");
        assert!(v.shell_intents.contains(&SettingsShellIntent::ToggleCompactNav));
    });
}

struct StandaloneSettingsCardsHost {
    version_text: Entity<SelectableText>,
    snippet_text: Entity<SelectableText>,
    scroll: ScrollHandle,
    copied: usize,
    conflict_intents: Vec<SyncConflictIntent>,
}

impl Render for StandaloneSettingsCardsHost {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity_for_card = cx.entity();
        v_flex()
            .id("standalone-settings-cards")
            .size_full()
            .p(px(16.))
            .gap(px(12.))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(AboutHero::new("StandaloneApp", "Version", self.version_text.clone()))
            .child(CopyableCodeBlock::new("mcp-snippet", self.snippet_text.clone()).font_family("Menlo").on_copy(cx.listener(
                |this, _, _, cx| {
                    this.copied += 1;
                    cx.notify();
                },
            )))
            .child(
                LostCopyCard::new(SyncConflictView {
                    index: 7,
                    summary: "Note of Launch Roadmap · 2026-12-14 11:15".into(),
                    excerpt: "Overwritten offline paragraph draft".into(),
                    restore_label: "Restore",
                    dismiss_label: "Dismiss",
                })
                .on_intent(move |intent, _, app| {
                    entity_for_card.update(app, |this, cx| {
                        this.conflict_intents.push(intent);
                        cx.notify();
                    });
                }),
            )
    }
}

#[gpui::test]
fn settings_cards_render_and_emit_copy_and_lost_copy_intents_without_app_host(cx: &mut TestAppContext) {
    assert!(compact_settings_layout(719., 1.));
    assert!(!compact_settings_layout(720., 1.));
    assert_eq!(swatch_columns(1280., 1.), 4);
    assert_eq!(swatch_columns(720., 1.), 3);
    assert_eq!(next_font_index(Some(0), 4, false), Some(1));
    assert_eq!(font_picker_id(FontRole::Ui), "font-ui");
    assert_eq!(font_picker_id(FontRole::Content), "font-content");
    assert_eq!(font_picker_id(FontRole::Heading), "font-heading");
    assert_eq!(font_picker_id(FontRole::Mono), "font-mono");
    assert_eq!(parse_theme_mode_id(theme_mode_id(ThemeMode::Dark)), ThemeMode::Dark);
    assert_eq!(parse_theme_mode_id(theme_mode_id(ThemeMode::Light)), ThemeMode::Light);
    assert_eq!(parse_theme_mode_id("unknown"), ThemeMode::System);

    init_default_theme(cx);

    let (view, cx) = mount_view(cx, win(800., 600.), |_, cx| StandaloneSettingsCardsHost {
        version_text: cx.new(|cx| SelectableText::new("2.4.0 (abc1234)", cx)),
        snippet_text: cx.new(|cx| SelectableText::new("claude mcp add standalone -- /usr/local/bin/standalone mcp", cx)),
        scroll: ScrollHandle::new(),
        copied: 0,
        conflict_intents: Vec::new(),
    });

    let (hero_bounds, code_bounds, card_bounds) = view.read_with(cx, |v, _| {
        (
            v.scroll.bounds_for_item(0).expect("AboutHero laid out"),
            v.scroll.bounds_for_item(1).expect("CopyableCodeBlock laid out"),
            v.scroll.bounds_for_item(2).expect("LostCopyCard laid out"),
        )
    });
    assert!(hero_bounds.size.height > px(16.));
    assert!(code_bounds.size.height > px(24.));
    assert!(card_bounds.size.height > px(60.));

    // Click top-right copy IconButton inside CopyableCodeBlock.
    let copy_pt = point(code_bounds.right() - px(16.), code_bounds.top() + px(16.));
    cx.simulate_click(copy_pt, Default::default());
    cx.run_until_parked();

    // Click Restore and Dismiss link buttons at the bottom-left of LostCopyCard.
    let action_y = card_bounds.bottom() - px(22.);
    let restore_pt = point(card_bounds.left() + px(20.), action_y);
    let dismiss_pt = point(card_bounds.left() + px(84.), action_y);
    cx.simulate_click(restore_pt, Default::default());
    cx.simulate_click(dismiss_pt, Default::default());
    cx.run_until_parked();

    view.read_with(cx, |v, _| {
        assert_eq!(v.copied, 1);
        assert_eq!(v.conflict_intents, vec![SyncConflictIntent::Restore(7), SyncConflictIntent::Dismiss(7)]);
    });
}

/// Pure standalone consumer hosting all projected Settings tabs (`AboutTabProps`,
/// `GeneralTabProps`, `AppearanceTabProps`, `EditorTabProps`, `AgentTabProps`,
/// `SyncTabProps`, plus `ShortcutList`) inside `SettingsShell` with zero `app-host`.
struct StandaloneAllTabsSettingsConsumer {
    tab: ConsumerSettingsTab,
    open_select: Option<&'static str>,
    search_field: Entity<TextField>,
    author_name_field: Entity<TextField>,
    font_search_field: Entity<TextField>,
    sync_server_field: Entity<TextField>,
    sync_token_field: Entity<TextField>,
    agent_instructions_field: Entity<TextField>,
    agent_http_port_field: Entity<TextField>,
    agent_http_enabled: bool,
    agent_http_remote: bool,
    http_endpoint_label: Entity<SelectableText>,
    http_token_label: Entity<SelectableText>,
    version_label: Entity<SelectableText>,
    bullets_label: Entity<SelectableText>,
    author_id_label: Entity<SelectableText>,
    claude_label: Entity<SelectableText>,
    json_label: Entity<SelectableText>,
    nav_scroll: ScrollHandle,
    body_scroll: ScrollHandle,
    font_scroll: ScrollHandle,
    language: SharedString,
    auto_check_updates: bool,
    prereleases: bool,
    close_action: &'static str,
    whats_new: bool,
    paragraph_enter: SharedString,
    content_width: ContentWidth,
    line_spacing: LineSpacing,
    math_align: MathAlign,
    math_font: MathFontChoice,
    typewriter_mode: bool,
    theme_mode: ThemeMode,
    light_theme: &'static str,
    dark_theme: &'static str,
    mono_font_choice: SharedString,
    ui_size: u8,
    content_size: u8,
    agent_mode: &'static str,
    agent_follow: bool,
    has_image_folder: bool,
    sync_mode: (bool, bool),
    about_intents: Vec<AboutTabIntent>,
    general_intents: Vec<GeneralTabIntent>,
    editor_intents: Vec<EditorTabIntent>,
    appearance_intents: Vec<AppearanceTabIntent>,
    agent_intents: Vec<AgentTabIntent>,
    sync_intents: Vec<SyncTabIntent>,
}

impl StandaloneAllTabsSettingsConsumer {
    fn new(cx: &mut Context<Self>) -> Self {
        Self {
            tab: ConsumerSettingsTab::General,
            open_select: None,
            search_field: cx.new(|cx| TextField::new(cx).with_placeholder("Search settings…")),
            author_name_field: cx.new(|cx| TextField::new(cx).with_text("Ada")),
            font_search_field: cx.new(|cx| TextField::new(cx).with_placeholder("Search fonts…")),
            sync_server_field: cx.new(|cx| TextField::new(cx).with_text("https://sync.standalone.dev")),
            sync_token_field: cx.new(|cx| TextField::new(cx).with_text("tok_test").with_secret(true)),
            agent_instructions_field: cx.new(|cx| TextField::new(cx).with_enter_inserts_newline(true).with_min_height(88.)),
            agent_http_port_field: cx.new(|cx| TextField::new(cx).with_text("38123").with_single_line_viewport(true)),
            agent_http_enabled: true,
            agent_http_remote: false,
            http_endpoint_label: cx.new(|cx| SelectableText::new("http://127.0.0.1:38123/mcp", cx)),
            http_token_label: cx.new(|cx| SelectableText::new("0123456789abcdef", cx)),
            version_label: cx.new(|cx| SelectableText::new("1.5.0 (deadbeef)", cx)),
            bullets_label: cx.new(|cx| SelectableText::new("1,024", cx)),
            author_id_label: cx.new(|cx| SelectableText::new("author-uuid-0001", cx)),
            claude_label: cx.new(|cx| SelectableText::new("claude mcp add app", cx)),
            json_label: cx.new(|cx| SelectableText::new("{\"mcpServers\":{}}", cx)),
            nav_scroll: ScrollHandle::new(),
            body_scroll: ScrollHandle::new(),
            font_scroll: ScrollHandle::new(),
            language: "".into(),
            auto_check_updates: true,
            prereleases: false,
            close_action: "ask",
            whats_new: true,
            paragraph_enter: "newline".into(),
            content_width: ContentWidth::Medium,
            line_spacing: LineSpacing::Normal,
            math_align: MathAlign::Center,
            math_font: MathFontChoice::Classic,
            typewriter_mode: false,
            theme_mode: ThemeMode::System,
            light_theme: "flowie-light",
            dark_theme: "flowie-dark",
            mono_font_choice: "JetBrains Mono".into(),
            ui_size: 14,
            content_size: 16,
            agent_mode: "read-only",
            agent_follow: true,
            has_image_folder: true,
            sync_mode: (true, false),
            about_intents: Vec::new(),
            general_intents: Vec::new(),
            editor_intents: Vec::new(),
            appearance_intents: Vec::new(),
            agent_intents: Vec::new(),
            sync_intents: Vec::new(),
        }
    }

    fn set_tab(&mut self, tab: ConsumerSettingsTab, cx: &mut Context<Self>) {
        self.tab = tab;
        self.open_select = None;
        self.body_scroll = ScrollHandle::new();
        cx.notify();
    }

    fn render_active_tab(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let entity = cx.entity();
        match self.tab {
            ConsumerSettingsTab::About => AboutTabProps {
                app_name: "Flowie".into(),
                version_prefix: "Version".into(),
                version_value: self.version_label.clone().into_any_element(),
                bullets_label: "Bullets".into(),
                bullets_value: self.bullets_label.clone().into_any_element(),
                updates: Some(AboutUpdatesProps {
                    title: "Updates".into(),
                    auto_check: AboutToggleRowProps {
                        label: "Check automatically".into(),
                        hint: "Background release checks".into(),
                        on: self.auto_check_updates,
                    },
                    prereleases: Some(AboutToggleRowProps {
                        label: "Include release candidates".into(),
                        hint: "Test upcoming builds".into(),
                        on: self.prereleases,
                    }),
                    nightly: None,
                    status_label: "Update status".into(),
                    status_description: Some("Up to date".into()),
                    status_action: AboutUpdateAction::CheckNow("Check now".into()),
                }),
                contact: AboutContactProps {
                    title: "Contact".into(),
                    feedback_label: "Feedback".into(),
                    feedback_hint: "Send feedback".into(),
                    feedback_button_label: "Write".into(),
                    github_label: "GitHub".into(),
                    github_hint: "Source repository".into(),
                    github_button_label: "Open".into(),
                },
                font_notice: None,
                scroll: &self.body_scroll,
            }
            .paint(cx, move |intent, _, app| {
                entity.update(app, |this, cx| {
                    this.about_intents.push(intent);
                    match intent {
                        AboutTabIntent::ToggleAutoCheckUpdates => this.auto_check_updates = !this.auto_check_updates,
                        AboutTabIntent::TogglePrereleases => this.prereleases = !this.prereleases,
                        _ => {}
                    }
                    cx.notify();
                });
            }),
            ConsumerSettingsTab::General => GeneralTabProps {
                behavior_group_title: "Language & Behavior".into(),
                language_label: "Language".into(),
                language_hint: "Follow macOS or override".into(),
                language_selected: self.language.clone(),
                language_choices: vec![Choice::new("", "System"), Choice::new("en", "English"), Choice::new("zh-CN", "简体中文")],
                open_select: self.open_select,
                close_action: Some(GeneralCloseActionProps {
                    label: "Closing window".into(),
                    description: "Minimize to tray or exit".into(),
                    current: self.close_action,
                    options: vec![("ask", "Ask".into()), ("tray", "Tray".into()), ("quit", "Quit".into())],
                }),
                whats_new_label: "Show What's New".into(),
                whats_new_hint: "Display release highlights after updating".into(),
                whats_new_on: self.whats_new,
                author_group_title: "Author".into(),
                author_name_label: "Author name".into(),
                author_name_hint: "Recorded on shared edits".into(),
                author_name_field: self.author_name_field.clone(),
                author_id_label: "Author ID".into(),
                author_id_hint: "Unique author identifier".into(),
                author_id_value: self.author_id_label.clone().into_any_element(),
                author_id_copy_label: "Copy".into(),
                author_id_paste_label: "Paste".into(),
                mono_font: "Menlo".into(),
                storage_group_title: "Data & Files".into(),
                data_label: "Data folder".into(),
                data_hint: "Local database storage".into(),
                data_control: GeneralDataControl::Reveal { button_label: "Show in Finder".into() },
                settings_file: Some(GeneralFileRowProps {
                    label: "Settings file".into(),
                    hint: "JSON configuration on disk".into(),
                    button_label: "Open".into(),
                }),
                scroll: &self.body_scroll,
            }
            .paint(cx, move |intent, _, app| {
                entity.update(app, |this, cx| {
                    this.general_intents.push(intent.clone());
                    match intent {
                        GeneralTabIntent::ToggleSelect(id) => {
                            this.open_select = (this.open_select != Some(id)).then_some(id);
                        }
                        GeneralTabIntent::DismissSelect => this.open_select = None,
                        GeneralTabIntent::SetLanguage(code) => {
                            this.open_select = None;
                            this.language = code;
                        }
                        GeneralTabIntent::SetCloseAction(a) => this.close_action = a,
                        GeneralTabIntent::ToggleWhatsNew => this.whats_new = !this.whats_new,
                        GeneralTabIntent::CopyAuthorId
                        | GeneralTabIntent::PasteAuthorId
                        | GeneralTabIntent::RevealDataFolder
                        | GeneralTabIntent::OpenSettingsFile => {}
                    }
                    cx.notify();
                });
            }),
            ConsumerSettingsTab::Editor => EditorTabProps {
                writing_group_title: "Writing".into(),
                paragraph_label: "Paragraph Return".into(),
                paragraph_description: "Insert a line break or split".into(),
                paragraph_enter: self.paragraph_enter.clone(),
                paragraph_choices: vec![Choice::new("split", "Split"), Choice::new("newline", "Newline")],
                open_select: self.open_select,
                typewriter_label: "Typewriter mode".into(),
                typewriter_hint: "Keep active line centered".into(),
                typewriter_mode: self.typewriter_mode,
                layout_group_title: "Layout".into(),
                width_label: "Content width".into(),
                width_hint: "Maximum reading column".into(),
                content_width: self.content_width,
                width_options: vec![
                    (ContentWidth::Narrow, "Narrow".into()),
                    (ContentWidth::Medium, "Medium".into()),
                    (ContentWidth::Full, "Full".into()),
                ],
                line_spacing_label: "Line spacing".into(),
                line_spacing_hint: "Vertical rhythm".into(),
                line_spacing: self.line_spacing,
                line_spacing_options: vec![
                    (LineSpacing::Normal, "Normal".into()),
                    (LineSpacing::Wide, "Wide".into()),
                    (LineSpacing::Relaxed, "Relaxed".into()),
                ],
                math_align_label: "Math alignment".into(),
                math_align_hint: "Display equation alignment".into(),
                math_align: self.math_align,
                math_align_options: vec![(MathAlign::Center, "Center".into()), (MathAlign::Left, "Left".into())],
                math_font_label: "Formula font".into(),
                math_font_hint: "Experimental typefaces".into(),
                math_font: self.math_font,
                math_font_choices: vec![
                    Choice::new(MathFontChoice::Classic.id(), "KaTeX Classic"),
                    Choice::new(MathFontChoice::Stix.id(), "STIX Two Math (Experimental)"),
                ],
                math_font_preview_label: "Formula preview".into(),
                scroll: &self.body_scroll,
            }
            .paint(window, cx, move |intent, _, app| {
                entity.update(app, |this, cx| {
                    this.editor_intents.push(intent.clone());
                    match intent {
                        EditorTabIntent::ToggleSelect(id) => this.open_select = (this.open_select != Some(id)).then_some(id),
                        EditorTabIntent::DismissSelect => this.open_select = None,
                        EditorTabIntent::SetParagraphEnter(m) => {
                            this.open_select = None;
                            this.paragraph_enter = m;
                        }
                        EditorTabIntent::SetContentWidth(w) => this.content_width = w,
                        EditorTabIntent::SetLineSpacing(s) => this.line_spacing = s,
                        EditorTabIntent::SetMathAlign(a) => this.math_align = a,
                        EditorTabIntent::SetMathFont(font) => {
                            this.math_font = font;
                            this.open_select = None;
                        }
                        EditorTabIntent::ToggleTypewriterMode => this.typewriter_mode = !this.typewriter_mode,
                    }
                    cx.notify();
                });
            }),
            ConsumerSettingsTab::Appearance => {
                let light_themes = builtin_theme_samples(false, 3, "theme-card-light-", self.light_theme, true);
                let dark_themes = builtin_theme_samples(true, 2, "theme-card-dark-", self.dark_theme, false);
                AppearanceTabProps {
                    theme_group_title: "Theme".into(),
                    theme_mode_label: "Appearance".into(),
                    theme_mode_hint: "Match system or lock".into(),
                    theme_mode: self.theme_mode,
                    theme_mode_choices: vec![Choice::new("system", "System"), Choice::new("light", "Light"), Choice::new("dark", "Dark")],
                    light_theme_label: "Light theme".into(),
                    light_themes,
                    dark_theme_label: "Dark theme".into(),
                    dark_themes,
                    custom_themes: Some(CustomThemesRowProps {
                        label: "Custom themes".into(),
                        hint: "Edit custom palettes in JSON".into(),
                        errors_heading: "Theme warnings:".into(),
                        errors: vec!["custom-1: invalid hex token".to_owned()],
                        new_button_label: "New theme".into(),
                    }),
                    accent_label: "Accent".into(),
                    accent_hint: "Highlight ink".into(),
                    accent_selected: "".into(),
                    accent_choices: vec![Choice::new("", "Theme"), Choice::new("Blue", "Blue")],
                    landscape_label: "Sidebar illustration".into(),
                    landscape_hint: "Landscape below the outline".into(),
                    landscape: true,
                    text_group_title: "Text".into(),
                    ui_font: FontPickerProps {
                        role: FontRole::Ui,
                        label: "Interface font".into(),
                        hint: Some("Menus and panels".into()),
                        chosen: "".into(),
                        trigger_label: "Default (System)".into(),
                        empty_label: "No matching fonts".into(),
                        choices: Vec::new(),
                    },
                    ui_size: SizeStepperProps {
                        label: "Interface size".into(),
                        hint: "Chrome scale".into(),
                        shown: self.ui_size,
                        changed: self.ui_size != 13,
                        range: 12..=18,
                    },
                    content_font: FontPickerProps {
                        role: FontRole::Content,
                        label: "Outline font".into(),
                        hint: Some("Document body".into()),
                        chosen: "".into(),
                        trigger_label: "Default (System)".into(),
                        empty_label: "No matching fonts".into(),
                        choices: Vec::new(),
                    },
                    content_size: SizeStepperProps {
                        label: "Outline size".into(),
                        hint: "Reading text size".into(),
                        shown: self.content_size,
                        changed: self.content_size != 15,
                        range: 12..=24,
                    },
                    heading_font: FontPickerProps {
                        role: FontRole::Heading,
                        label: "Heading font".into(),
                        hint: None,
                        chosen: "".into(),
                        trigger_label: "Default (System)".into(),
                        empty_label: "No matching fonts".into(),
                        choices: Vec::new(),
                    },
                    mono_font: FontPickerProps {
                        role: FontRole::Mono,
                        label: "Monospace font".into(),
                        hint: None,
                        chosen: self.mono_font_choice.clone(),
                        trigger_label: if self.mono_font_choice.is_empty() {
                            "Default (Menlo)".into()
                        } else {
                            self.mono_font_choice.clone()
                        },
                        empty_label: "No matching fonts".into(),
                        choices: vec![Choice::new("", "Default"), Choice::new("JetBrains Mono", "JetBrains Mono")],
                    },
                    open_select: self.open_select,
                    font_search_field: self.font_search_field.clone(),
                    font_cursor: None,
                    font_scroll: &self.font_scroll,
                    scroll: &self.body_scroll,
                }
                .paint(window, cx, move |intent, _, app| {
                    entity.update(app, |this, cx| {
                        this.appearance_intents.push(intent.clone());
                        match intent {
                            AppearanceTabIntent::ToggleSelect(id) => this.open_select = (this.open_select != Some(id)).then_some(id),
                            AppearanceTabIntent::DismissSelect => this.open_select = None,
                            AppearanceTabIntent::SelectLightTheme(id) => this.light_theme = id,
                            AppearanceTabIntent::SelectDarkTheme(id) => this.dark_theme = id,
                            AppearanceTabIntent::ResetFont(FontRole::Mono) => this.mono_font_choice = "".into(),
                            AppearanceTabIntent::SetUiSize(v) => this.ui_size = v,
                            AppearanceTabIntent::ResetUiSize => this.ui_size = 13,
                            _ => {}
                        }
                        cx.notify();
                    });
                })
            }
            ConsumerSettingsTab::Agent => AgentTabProps {
                access_title: "Access & Behavior".into(),
                intro: "Allow local MCP clients to inspect or edit the open outline.".into(),
                mode_label: "Access".into(),
                mode_description: "Read-only access".into(),
                mode: self.agent_mode,
                mode_options: vec![("off", "Off".into()), ("read-only", "Read-only".into()), ("read-write", "Read & write".into())],
                follow_edits_label: "Follow agent edits".into(),
                follow_edits_hint: "Jump to modified nodes".into(),
                follow_edits: self.agent_follow,
                image_folder_label: "Allowed image folder".into(),
                image_folder_description: "/tmp/agent-images".into(),
                image_folder_choose_label: "Choose…".into(),
                has_image_folder: self.has_image_folder,
                instructions_label: "Custom instructions".into(),
                instructions_description: "Shared with connected agents when a session starts.".into(),
                instructions_field: self.agent_instructions_field.clone(),
                http: AgentHttpProps {
                    title: "HTTP transport".into(),
                    description: "Streamable HTTP and legacy SSE.".into(),
                    enabled_label: "Enable HTTP server".into(),
                    enabled_hint: "Binds 127.0.0.1 by default.".into(),
                    enabled: self.agent_http_enabled,
                    endpoint_label: "Endpoint".into(),
                    endpoint_status: "Listening on 127.0.0.1:38123".into(),
                    endpoint_code: self.http_endpoint_label.clone().into_any_element(),
                    port_label: "Port".into(),
                    port_hint: "1024-65535".into(),
                    port_field: self.agent_http_port_field.clone(),
                    remote_label: "Allow remote connections".into(),
                    remote_hint: "Requires Bearer token.".into(),
                    allow_remote: self.agent_http_remote,
                    token_label: "Bearer token".into(),
                    token_hint: "Never logged.".into(),
                    token_code: self.http_token_label.clone().into_any_element(),
                    regenerate_token_label: "Regenerate".into(),
                },
                clients_title: "Clients".into(),
                tools_footer: "Tools: search, read, patch".into(),
                claude_title: "Claude Code".into(),
                claude_code: self.claude_label.clone().into_any_element(),
                other_clients_title: "Other MCP clients".into(),
                json_config: self.json_label.clone().into_any_element(),
                mono_font: "Menlo".into(),
                scroll: &self.body_scroll,
            }
            .paint(cx, move |intent, _, app| {
                entity.update(app, |this, cx| {
                    this.agent_intents.push(intent);
                    match intent {
                        AgentTabIntent::SetMode(m) => this.agent_mode = m,
                        AgentTabIntent::ToggleFollowEdits => this.agent_follow = !this.agent_follow,
                        AgentTabIntent::ClearImageFolder => this.has_image_folder = false,
                        AgentTabIntent::ToggleHttpEnabled => this.agent_http_enabled = !this.agent_http_enabled,
                        AgentTabIntent::ToggleHttpAllowRemote => this.agent_http_remote = !this.agent_http_remote,
                        _ => {}
                    }
                    cx.notify();
                });
            }),
            _ => SyncTabProps {
                connection_title: "Connection".into(),
                intro: "Sync encrypted or self-hosted outlines across devices.".into(),
                mode_label: "Mode".into(),
                modes: vec![
                    SyncModeOption { enabled: false, icloud: false, id: "sync-off", label: "Off".into() },
                    SyncModeOption { enabled: true, icloud: true, id: "sync-icloud", label: "iCloud".into() },
                    SyncModeOption { enabled: true, icloud: false, id: "sync-server", label: "Server".into() },
                ],
                current_mode: self.sync_mode,
                status: SyncStatusView {
                    icon: "refresh-cw",
                    tone: SyncStatusTone::Active,
                    title: "Connected".into(),
                    time: Some("12:30".into()),
                    detail: None,
                    store_action_label: None,
                },
                server_fields: (self.sync_mode == (true, false)).then(|| SyncServerFieldsProps {
                    server_label: "Server URL".into(),
                    server_hint: "HTTPS endpoint".into(),
                    server_field: self.sync_server_field.clone(),
                    token_label: "Token".into(),
                    token_hint: "Bearer secret".into(),
                    token_field: self.sync_token_field.clone(),
                }),
                lost_copies: Some(SyncLostCopiesProps {
                    title: "Overwritten copies".into(),
                    hint: "Recover superseded edits".into(),
                    cards: vec![SyncConflictView {
                        index: 0,
                        summary: "Text of Notes · 2026-12-14".into(),
                        excerpt: "Draft".into(),
                        restore_label: "Restore",
                        dismiss_label: "Dismiss",
                    }],
                }),
                start_over: Some(SyncStartOverProps {
                    title: "Reset".into(),
                    label: "Start over".into(),
                    hint: "Reset local sync cursor".into(),
                    button_label: "Reset".into(),
                }),
                scroll: &self.body_scroll,
            }
            .paint(cx, move |intent, _, app| {
                entity.update(app, |this, cx| {
                    this.sync_intents.push(intent);
                    if let SyncTabIntent::SetMode { enabled, icloud } = intent {
                        this.sync_mode = (enabled, icloud);
                    }
                    cx.notify();
                });
            }),
        }
    }
}

impl Render for StandaloneAllTabsSettingsConsumer {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let sections = vec![
            SettingsNavSection {
                id: "options",
                title: "Options".into(),
                collapsed: None,
                items: vec![
                    SettingsNavItem {
                        tab: ConsumerSettingsTab::About,
                        element_id: "all-tab-about".into(),
                        icon: "info",
                        label: "About".into(),
                        badge: None,
                    },
                    SettingsNavItem {
                        tab: ConsumerSettingsTab::General,
                        element_id: "all-tab-general".into(),
                        icon: "sliders",
                        label: "General".into(),
                        badge: None,
                    },
                    SettingsNavItem {
                        tab: ConsumerSettingsTab::Appearance,
                        element_id: "all-tab-appearance".into(),
                        icon: "sun",
                        label: "Appearance".into(),
                        badge: None,
                    },
                    SettingsNavItem {
                        tab: ConsumerSettingsTab::Editor,
                        element_id: "all-tab-editor".into(),
                        icon: "edit-3",
                        label: "Editor".into(),
                        badge: None,
                    },
                ],
            },
            SettingsNavSection {
                id: "integrations",
                title: "Integrations".into(),
                collapsed: None,
                items: vec![
                    SettingsNavItem {
                        tab: ConsumerSettingsTab::Agent,
                        element_id: "all-tab-agent".into(),
                        icon: "terminal",
                        label: "Agent".into(),
                        badge: None,
                    },
                    SettingsNavItem {
                        tab: ConsumerSettingsTab::Sync,
                        element_id: "all-tab-sync".into(),
                        icon: "refresh-cw",
                        label: "Sync".into(),
                        badge: Some("Beta".into()),
                    },
                ],
            },
        ];
        let content = Some(self.render_active_tab(window, cx));
        let entity = cx.entity();
        let (body, _) = SettingsShell {
            sections,
            active_tab: self.tab,
            active_label: Some(self.tab.as_str().into()),
            heading_label: "Settings",
            back_label: "Back",
            empty_label: "No match",
            side_pad: 16.,
            max_width: Some(1040.),
            compact_navigation_open: false,
            reveal_active: false,
            search_field: self.search_field.clone(),
            navigation_scroll: &self.nav_scroll,
            body_scroll: &self.body_scroll,
            self_scrolling_body: false,
        }
        .paint(content, window, cx, move |intent, _, app| {
            if let SettingsShellIntent::SelectTab(tab) = intent {
                entity.update(app, |this, cx| this.set_tab(tab, cx));
            }
        });
        div().size_full().flex().justify_center().bg(theme.colors.bg).child(body)
    }
}

#[gpui::test]
fn editor_formula_font_selector_updates_real_preview_and_emits_typed_intent(cx: &mut TestAppContext) {
    init_default_theme(cx);
    cx.update(|app| mathglyph::load_fonts(app));
    let (view, cx) = mount_view(cx, win(1100., 1180.), |_, cx| StandaloneAllTabsSettingsConsumer::new(cx));
    view.update(cx, |v, cx| v.set_tab(ConsumerSettingsTab::Editor, cx));
    draw(cx);
    assert!(cx.debug_bounds("math-font-preview").is_some());
    let trigger = cx.debug_bounds("select-trigger-math-font").expect("formula font selector rendered");
    cx.simulate_click(trigger.center(), Default::default());
    draw(cx);
    let menu = cx.debug_bounds("select-menu-math-font").expect("formula font options rendered");
    cx.simulate_click(point(menu.center().x, menu.top() + menu.size.height * 0.75), Default::default());
    draw(cx);
    view.read_with(cx, |v, _| {
        assert_eq!(v.math_font, MathFontChoice::Stix);
        assert!(v.editor_intents.contains(&EditorTabIntent::SetMathFont(MathFontChoice::Stix)));
        assert_eq!(v.open_select, None);
    });
    assert!(cx.debug_bounds("math-font-preview").is_some(), "real preview rerendered");
}

#[gpui::test]
fn settings_all_tab_projections_render_and_emit_typed_intents_without_app_host(cx: &mut TestAppContext) {
    init_default_theme(cx);
    cx.update(|app| mathglyph::load_fonts(app));

    let (view, cx) = mount_view(cx, win(1100., 1180.), |_, cx| StandaloneAllTabsSettingsConsumer::new(cx));

    // 1. General tab: click bottom Settings file button, mutate author_name_field, and open top Language select.
    let col = view.read_with(cx, |v, _| v.body_scroll.bounds_for_item(0).expect("general column laid out"));
    cx.simulate_click(point(col.right() - px(24.), col.bottom() - px(40. + 26.)), Default::default());
    cx.update(|window, cx| {
        let field = view.read(cx).author_name_field.clone();
        field.update(cx, |f, cx| {
            f.focus(window, cx);
            f.replace_text_in_range(None, " Lovelace", window, cx);
        });
    });
    cx.simulate_click(point(col.right() - px(24.), col.top() + px(56.)), Default::default());
    cx.run_until_parked();
    view.read_with(cx, |v, app| {
        assert_eq!(v.open_select, Some("language"));
        assert!(v.general_intents.contains(&GeneralTabIntent::ToggleSelect("language")));
        assert!(v.general_intents.contains(&GeneralTabIntent::OpenSettingsFile));
        assert_eq!(v.author_name_field.read(app).text(), "Ada Lovelace");
    });

    // 2. Editor tab: toggle Typewriter Mode (Row 2 of Writing), then open paragraph-enter select (Row 1 of Writing).
    view.update(cx, |v, cx| v.set_tab(ConsumerSettingsTab::Editor, cx));
    draw(cx);
    let col = view.read_with(cx, |v, _| v.body_scroll.bounds_for_item(0).expect("editor column laid out"));
    cx.simulate_click(point(col.right() - px(16.), col.top() + px(122.)), Default::default());
    cx.simulate_click(point(col.right() - px(24.), col.top() + px(56.)), Default::default());
    cx.run_until_parked();
    view.read_with(cx, |v, _| {
        assert!(v.typewriter_mode);
        assert_eq!(v.open_select, Some("paragraph-enter"));
        assert!(v.editor_intents.contains(&EditorTabIntent::ToggleTypewriterMode));
        assert!(v.editor_intents.contains(&EditorTabIntent::ToggleSelect("paragraph-enter")));
    });

    // 3. Appearance tab: click a light theme swatch card and reset mono font.
    view.update(cx, |v, cx| v.set_tab(ConsumerSettingsTab::Appearance, cx));
    draw(cx);
    let col = view.read_with(cx, |v, _| v.body_scroll.bounds_for_item(0).expect("appearance column laid out"));
    cx.simulate_click(point(col.left() + px(260.), col.top() + px(155.)), Default::default());
    cx.simulate_click(point(col.right() - px(14.), col.bottom() - px(40. + 26.)), Default::default());
    cx.run_until_parked();
    view.read_with(cx, |v, _| {
        assert!(v.appearance_intents.iter().any(|i| matches!(i, AppearanceTabIntent::SelectLightTheme(_))));
        assert!(v.appearance_intents.contains(&AppearanceTabIntent::ResetFont(FontRole::Mono)));
        assert_eq!(v.mono_font_choice.as_ref(), "");
    });

    // 4. About tab: click bottom GitHub Open button and Feedback Write button above it.
    view.update(cx, |v, cx| v.set_tab(ConsumerSettingsTab::About, cx));
    draw(cx);
    let col = view.read_with(cx, |v, _| v.body_scroll.bounds_for_item(0).expect("about column laid out"));
    cx.simulate_click(point(col.right() - px(24.), col.bottom() - px(40. + 26.)), Default::default());
    cx.simulate_click(point(col.right() - px(24.), col.bottom() - px(40. + 91.)), Default::default());
    cx.run_until_parked();
    view.read_with(cx, |v, _| {
        assert!(v.about_intents.contains(&AboutTabIntent::OpenGitHub));
        assert!(v.about_intents.contains(&AboutTabIntent::WriteFeedback));
    });

    // 5. Agent tab: select Read & write mode segment on top row of Access & Behavior.
    view.update(cx, |v, cx| v.set_tab(ConsumerSettingsTab::Agent, cx));
    draw(cx);
    let col = view.read_with(cx, |v, _| v.body_scroll.bounds_for_item(0).expect("agent column laid out"));
    cx.simulate_click(point(col.right() - px(24.), col.top() + px(78.)), Default::default());
    cx.run_until_parked();
    view.read_with(cx, |v, _| {
        assert_eq!(v.agent_mode, "read-write");
        assert!(v.agent_intents.contains(&AgentTabIntent::SetMode("read-write")));
    });

    // 6. Sync tab: click bottom Start Over reset button.
    view.update(cx, |v, cx| v.set_tab(ConsumerSettingsTab::Sync, cx));
    draw(cx);
    let col = view.read_with(cx, |v, _| v.body_scroll.bounds_for_item(0).expect("sync column laid out"));
    cx.simulate_click(point(col.right() - px(24.), col.bottom() - px(40. + 26.)), Default::default());
    cx.run_until_parked();
    view.read_with(cx, |v, _| {
        assert!(v.sync_intents.contains(&SyncTabIntent::StartOver));
    });
}
