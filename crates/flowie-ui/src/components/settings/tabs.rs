//! Pure GPUI Settings tab projections (`About`, `General`, `Editor`,
//! `Appearance`, `Agent`, and `Sync`).
//!
//! Each tab takes plain view-model props and emits typed intents so callers own
//! `ConfigStore`, `DocumentSession`, `UpdateService`, `FileService`, and keymap
//! state outside `flowie-ui`.

use std::ops::RangeInclusive;
use std::rc::Rc;

use gpui::{div, prelude::*, px, AnyElement, App, ClickEvent, Entity, ScrollHandle, SharedString, Window};

use super::{
    compact_settings_layout, settings_pane_width, settings_tab_body, AboutHero, CopyableCodeBlock, LostCopyCard, SettingRow, SettingsGroup,
    SettingsPaneWidth, Switch, SyncConflictIntent, SyncConflictView, SyncStatusView, ThemeGallery, ThemePick, ThemeSample,
};
use crate::components::{Button, Choice, IconButton, Segment, Segmented, Select, Stepper, TextField};
use crate::config::{ContentWidth, FontRole, LineSpacing, MathAlign, MathFontChoice, ThemeMode};
use crate::ui::styled::{h_flex, v_flex};
use crate::ui::theme::ActiveTheme;

/// Wire identifier used by `Select` for a [`ThemeMode`].
pub fn theme_mode_id(mode: ThemeMode) -> &'static str {
    match mode {
        ThemeMode::System => "system",
        ThemeMode::Light => "light",
        ThemeMode::Dark => "dark",
    }
}

/// Parse a [`ThemeMode`] from its [`theme_mode_id`] wire identifier.
pub fn parse_theme_mode_id(value: &str) -> ThemeMode {
    match value {
        "light" => ThemeMode::Light,
        "dark" => ThemeMode::Dark,
        _ => ThemeMode::System,
    }
}

/// Stable dropdown `Select` identifier for each [`FontRole`].
pub fn font_picker_id(role: FontRole) -> &'static str {
    match role {
        FontRole::Ui => "font-ui",
        FontRole::Content => "font-content",
        FontRole::Heading => "font-heading",
        FontRole::Mono => "font-mono",
    }
}

/// Theme gallery column count for a viewport width and UI scale, sharing the
/// navigation-rail breakpoint with [`compact_settings_layout`].
pub fn swatch_columns(viewport: f32, scale: f32) -> usize {
    let width = viewport / scale;
    let available = if compact_settings_layout(viewport, scale) { width - 40. } else { width.min(1040.) - 280. };
    if available >= 560. {
        4
    } else if available >= 390. {
        3
    } else if available >= 224. {
        2
    } else {
        1
    }
}

/// Theme gallery column count for a content pane width (excluding any docked sidebar).
pub fn swatch_columns_for_pane(pane_width: f32, scale: f32) -> usize {
    let available = (pane_width / scale).min(760.) - 40.;
    if available >= 560. {
        4
    } else if available >= 390. {
        3
    } else if available >= 224. {
        2
    } else {
        1
    }
}

/// Step forward or backward through a filtered font list, clamping at both ends.
pub fn next_font_index(current: Option<usize>, count: usize, backwards: bool) -> Option<usize> {
    let last = count.checked_sub(1)?;
    Some(match current {
        Some(index) if backwards => index.min(last).saturating_sub(1),
        Some(index) => index.saturating_add(1).min(last),
        None if backwards => last,
        None => 0,
    })
}

fn control_with_reset(
    id: &'static str,
    changed: bool,
    control: impl IntoElement,
    on_reset: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> gpui::Div {
    let button = IconButton::tool(SharedString::from(format!("{id}-reset")), "rotate-ccw").disabled(!changed).on_click(on_reset);
    h_flex().min_w_0().max_w(gpui::relative(1.)).gap_1().child(control).child(button)
}

// ---------------------------------------------------------------------------
// About Tab
// ---------------------------------------------------------------------------

/// Toggle row in the About tab's Updates section.
pub struct AboutToggleRowProps {
    pub label: SharedString,
    pub hint: SharedString,
    pub on: bool,
}

/// Action button state for the About tab's update-status row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AboutUpdateAction {
    Checking(SharedString),
    View(SharedString),
    CheckNow(SharedString),
}

/// Projected Updates group in the About tab.
pub struct AboutUpdatesProps {
    pub title: SharedString,
    pub auto_check: AboutToggleRowProps,
    pub prereleases: Option<AboutToggleRowProps>,
    pub nightly: Option<AboutToggleRowProps>,
    pub status_label: SharedString,
    pub status_description: Option<SharedString>,
    pub status_action: AboutUpdateAction,
}

/// Projected Contact group in the About tab.
pub struct AboutContactProps {
    pub title: SharedString,
    pub feedback_label: SharedString,
    pub feedback_hint: SharedString,
    pub feedback_button_label: SharedString,
    pub github_label: SharedString,
    pub github_hint: SharedString,
    pub github_button_label: SharedString,
}

/// Typed interaction intent emitted by [`AboutTabProps::paint`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AboutTabIntent {
    ToggleAutoCheckUpdates,
    TogglePrereleases,
    ToggleNightly,
    CheckOrViewUpdates,
    WriteFeedback,
    OpenGitHub,
    CopyMathFontLicense,
}

/// An optional bundled third-party font notice.
pub struct AboutFontNoticeProps {
    pub label: SharedString,
    pub hint: SharedString,
    pub copy_label: SharedString,
}

/// Pure view-model projection for the About settings tab.
pub struct AboutTabProps<'a> {
    pub app_name: SharedString,
    pub version_prefix: SharedString,
    pub version_value: AnyElement,
    pub bullets_label: SharedString,
    pub bullets_value: AnyElement,
    pub updates: Option<AboutUpdatesProps>,
    pub contact: AboutContactProps,
    pub font_notice: Option<AboutFontNoticeProps>,
    pub scroll: &'a ScrollHandle,
}

impl AboutTabProps<'_> {
    pub fn paint(self, cx: &App, on_intent: impl Fn(AboutTabIntent, &mut Window, &mut App) + 'static) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.colors.muted;
        let value = move |label: AnyElement| div().text_color(muted).child(label);
        let emit = Rc::new(on_intent);

        let hero = AboutHero::new(self.app_name, self.version_prefix, self.version_value);
        let app = SettingsGroup::new().child(SettingRow::new(self.bullets_label).inline_control(value(self.bullets_value)));
        let main = v_flex().gap(px((6. * theme.ui_scale).round())).child(hero).child(app);

        let updates = self.updates.map(|u| {
            let on_auto = emit.clone();
            let auto_switch = Switch::new("auto-check-updates", u.auto_check.on)
                .on_click(move |_, window, cx| on_auto(AboutTabIntent::ToggleAutoCheckUpdates, window, cx));

            let pre_row = u.prereleases.map(|pre| {
                let on_pre = emit.clone();
                let pre_switch = Switch::new("update-prereleases", pre.on)
                    .on_click(move |_, window, cx| on_pre(AboutTabIntent::TogglePrereleases, window, cx));
                SettingRow::new(pre.label).description(pre.hint).inline_control(pre_switch)
            });

            let nightly_row = u.nightly.map(|nightly| {
                let on_nightly = emit.clone();
                let switch = Switch::new("update-nightly", nightly.on)
                    .on_click(move |_, window, cx| on_nightly(AboutTabIntent::ToggleNightly, window, cx));
                SettingRow::new(nightly.label).description(nightly.hint).inline_control(switch)
            });

            let on_check = emit.clone();
            let status_btn = match u.status_action {
                AboutUpdateAction::Checking(label) => Button::secondary("check-updates", label).disabled(true),
                AboutUpdateAction::View(label) => Button::secondary("view-update", label)
                    .on_click(move |_, window, cx| on_check(AboutTabIntent::CheckOrViewUpdates, window, cx)),
                AboutUpdateAction::CheckNow(label) => Button::secondary("check-updates", label)
                    .on_click(move |_, window, cx| on_check(AboutTabIntent::CheckOrViewUpdates, window, cx)),
            };

            let mut status_row = SettingRow::new(u.status_label).control(status_btn);
            if let Some(desc) = u.status_description {
                status_row = status_row.description(desc);
            }

            SettingsGroup::new()
                .title(u.title)
                .child(SettingRow::new(u.auto_check.label).description(u.auto_check.hint).inline_control(auto_switch))
                .when_some(pre_row, |group, row| group.child(row))
                .when_some(nightly_row, |group, row| group.child(row))
                .child(status_row)
        });

        let on_feedback = emit.clone();
        let on_license = emit.clone();
        let on_github = emit;
        let contact = SettingsGroup::new()
            .title(self.contact.title)
            .child(
                SettingRow::new(self.contact.feedback_label).description(self.contact.feedback_hint).control(
                    Button::secondary("feedback", self.contact.feedback_button_label)
                        .on_click(move |_, window, cx| on_feedback(AboutTabIntent::WriteFeedback, window, cx)),
                ),
            )
            .child(
                SettingRow::new(self.contact.github_label).description(self.contact.github_hint).control(
                    Button::secondary("github", self.contact.github_button_label)
                        .on_click(move |_, window, cx| on_github(AboutTabIntent::OpenGitHub, window, cx)),
                ),
            );

        let mut sections = vec![main.into_any_element()];
        if let Some(updates) = updates {
            sections.push(updates.into_any_element());
        }
        sections.push(contact.into_any_element());
        if let Some(notice) = self.font_notice {
            sections.push(
                SettingsGroup::new()
                    .child(
                        SettingRow::new(notice.label).description(notice.hint).control(
                            Button::secondary("copy-math-font-license", notice.copy_label)
                                .on_click(move |_, window, cx| on_license(AboutTabIntent::CopyMathFontLicense, window, cx)),
                        ),
                    )
                    .into_any_element(),
            );
        }
        settings_tab_body("about", self.scroll, &theme, sections)
    }
}

// ---------------------------------------------------------------------------
// General Tab
// ---------------------------------------------------------------------------

/// Optional close-action segmented setting row on platforms with system tray support.
pub struct GeneralCloseActionProps {
    pub label: SharedString,
    pub description: SharedString,
    pub current: &'static str,
    pub options: Vec<(&'static str, SharedString)>,
}

/// Trailing control for the General tab's Data row (reveal button on desktop,
/// muted storage location label elsewhere).
pub enum GeneralDataControl {
    Reveal { button_label: SharedString },
    Location(SharedString),
}

/// Secondary-button row in the General tab's Data & Files group (e.g. "Settings file -> Open").
pub struct GeneralFileRowProps {
    pub label: SharedString,
    pub hint: SharedString,
    pub button_label: SharedString,
}

/// Typed interaction intent emitted by [`GeneralTabProps::paint`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GeneralTabIntent {
    ToggleSelect(&'static str),
    DismissSelect,
    SetLanguage(SharedString),
    SetCloseAction(&'static str),
    ToggleWhatsNew,
    CopyAuthorId,
    PasteAuthorId,
    RevealDataFolder,
    OpenSettingsFile,
}

/// Pure view-model projection for the General settings tab.
pub struct GeneralTabProps<'a> {
    pub behavior_group_title: SharedString,
    pub language_label: SharedString,
    pub language_hint: SharedString,
    pub language_selected: SharedString,
    pub language_choices: Vec<Choice>,
    pub open_select: Option<&'static str>,
    pub close_action: Option<GeneralCloseActionProps>,
    pub whats_new_label: SharedString,
    pub whats_new_hint: SharedString,
    pub whats_new_on: bool,
    pub author_group_title: SharedString,
    pub author_name_label: SharedString,
    pub author_name_hint: SharedString,
    pub author_name_field: Entity<TextField>,
    pub author_id_label: SharedString,
    pub author_id_hint: SharedString,
    pub author_id_value: AnyElement,
    pub author_id_copy_label: SharedString,
    pub author_id_paste_label: SharedString,
    pub mono_font: SharedString,
    pub storage_group_title: SharedString,
    pub data_label: SharedString,
    pub data_hint: SharedString,
    pub data_control: GeneralDataControl,
    pub settings_file: Option<GeneralFileRowProps>,
    pub scroll: &'a ScrollHandle,
}

impl GeneralTabProps<'_> {
    pub fn paint(self, cx: &App, on_intent: impl Fn(GeneralTabIntent, &mut Window, &mut App) + 'static) -> AnyElement {
        let theme = cx.theme();
        let muted = theme.colors.muted;
        let emit = Rc::new(on_intent);

        let on_lang_toggle = emit.clone();
        let on_lang_dismiss = emit.clone();
        let on_lang_select = emit.clone();
        let language = Select::new("language", self.language_selected)
            .choices(self.language_choices)
            .open(self.open_select == Some("language"))
            .on_toggle(move |window, cx| on_lang_toggle(GeneralTabIntent::ToggleSelect("language"), window, cx))
            .on_dismiss(move |window, cx| on_lang_dismiss(GeneralTabIntent::DismissSelect, window, cx))
            .on_select(move |code, window, cx| on_lang_select(GeneralTabIntent::SetLanguage(code.clone()), window, cx));

        let close_action_field = self.close_action.map(|close| {
            let current = close.current;
            let segmented = Segmented::new().children(close.options.into_iter().map(|(id, opt_label)| {
                let on_pick = emit.clone();
                Segment::new(SharedString::from(format!("close-action-{id}")), id == current)
                    .label(opt_label)
                    .on_click(move |_, window, cx| on_pick(GeneralTabIntent::SetCloseAction(id), window, cx))
            }));
            SettingRow::new(close.label).description(close.description).control(segmented)
        });

        let on_whats_new = emit.clone();
        let whats_new = Switch::new("whats-new-after-updates", self.whats_new_on)
            .on_click(move |_, window, cx| on_whats_new(GeneralTabIntent::ToggleWhatsNew, window, cx));

        let behavior = SettingsGroup::new()
            .title(self.behavior_group_title)
            .child(SettingRow::new(self.language_label).description(self.language_hint).control(language))
            .when_some(close_action_field, |d, f| d.child(f))
            .child(SettingRow::new(self.whats_new_label).description(self.whats_new_hint).inline_control(whats_new));

        let on_copy = emit.clone();
        let on_paste = emit.clone();
        let id_row = h_flex()
            .min_w_0()
            .flex_wrap()
            .gap_2()
            .child(
                div()
                    .min_w_0()
                    .max_w(gpui::relative(1.))
                    .font_family(self.mono_font)
                    .text_size(theme.font_size.caption)
                    .child(self.author_id_value),
            )
            .child(
                Button::link("author-id-copy", self.author_id_copy_label)
                    .on_click(move |_, window, cx| on_copy(GeneralTabIntent::CopyAuthorId, window, cx)),
            )
            .child(
                Button::link("author-id-paste", self.author_id_paste_label)
                    .on_click(move |_, window, cx| on_paste(GeneralTabIntent::PasteAuthorId, window, cx)),
            );

        let author = SettingsGroup::new()
            .title(self.author_group_title)
            .child(
                SettingRow::new(self.author_name_label)
                    .description(self.author_name_hint)
                    .control(div().w(px(240. * theme.ui_scale)).max_w(gpui::relative(1.)).child(self.author_name_field)),
            )
            .child(SettingRow::new(self.author_id_label).description(self.author_id_hint).child(id_row));

        let data_control = match self.data_control {
            GeneralDataControl::Reveal { button_label } => {
                let on_reveal = emit.clone();
                Button::secondary("reveal", button_label)
                    .on_click(move |_, window, cx| on_reveal(GeneralTabIntent::RevealDataFolder, window, cx))
                    .into_any_element()
            }
            GeneralDataControl::Location(loc) => div().text_color(muted).child(loc).into_any_element(),
        };
        let on_open_settings = emit;
        let storage = SettingsGroup::new()
            .title(self.storage_group_title)
            .child(SettingRow::new(self.data_label).description(self.data_hint).control(data_control))
            .when_some(self.settings_file, |d, file| {
                d.child(
                    SettingRow::new(file.label).description(file.hint).control(
                        Button::secondary("open-settings-file", file.button_label)
                            .on_click(move |_, window, cx| on_open_settings(GeneralTabIntent::OpenSettingsFile, window, cx)),
                    ),
                )
            });

        settings_tab_body(
            "general",
            self.scroll,
            &theme,
            [behavior.into_any_element(), author.into_any_element(), storage.into_any_element()],
        )
    }
}

// ---------------------------------------------------------------------------
// Editor Tab
// ---------------------------------------------------------------------------

/// Typed interaction intent emitted by [`EditorTabProps::paint`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EditorTabIntent {
    ToggleSelect(&'static str),
    DismissSelect,
    SetParagraphEnter(SharedString),
    SetContentWidth(ContentWidth),
    SetLineSpacing(LineSpacing),
    SetMathAlign(MathAlign),
    SetMathFont(MathFontChoice),
    ToggleTypewriterMode,
}

/// A representative physics equation exercising actual glyphs, scripts and fraction geometry.
const MATH_FONT_PREVIEW: &str = r"\rho=\frac{m}{V},\quad v^2-v_0^2=2as";

/// Pure view-model projection for the Editor settings tab.
pub struct EditorTabProps<'a> {
    pub writing_group_title: SharedString,
    pub paragraph_label: SharedString,
    pub paragraph_description: SharedString,
    pub paragraph_enter: SharedString,
    pub paragraph_choices: Vec<Choice>,
    pub open_select: Option<&'static str>,
    pub typewriter_label: SharedString,
    pub typewriter_hint: SharedString,
    pub typewriter_mode: bool,
    pub layout_group_title: SharedString,
    pub width_label: SharedString,
    pub width_hint: SharedString,
    pub content_width: ContentWidth,
    pub width_options: Vec<(ContentWidth, SharedString)>,
    pub line_spacing_label: SharedString,
    pub line_spacing_hint: SharedString,
    pub line_spacing: LineSpacing,
    pub line_spacing_options: Vec<(LineSpacing, SharedString)>,
    pub math_align_label: SharedString,
    pub math_align_hint: SharedString,
    pub math_align: MathAlign,
    pub math_align_options: Vec<(MathAlign, SharedString)>,
    pub math_font_label: SharedString,
    pub math_font_hint: SharedString,
    pub math_font: MathFontChoice,
    pub math_font_choices: Vec<Choice>,
    pub math_font_preview_label: SharedString,
    pub scroll: &'a ScrollHandle,
}

impl EditorTabProps<'_> {
    pub fn paint(self, window: &Window, cx: &App, on_intent: impl Fn(EditorTabIntent, &mut Window, &mut App) + 'static) -> AnyElement {
        let theme = cx.theme();
        let k = theme.ui_scale;
        let narrow = settings_pane_width(window, cx) < 580. * k;
        let track = || Segmented::new().when(narrow, |s| s.w_full());
        let segment = |id: SharedString, active| Segment::new(id, active).when(narrow, |s| s.min_h(px(36.)).px(px(6. * k)).flex_grow_1());
        let emit = Rc::new(on_intent);

        let on_para_toggle = emit.clone();
        let on_para_dismiss = emit.clone();
        let on_para_select = emit.clone();
        let paragraph = Select::new("paragraph-enter", self.paragraph_enter)
            .choices(self.paragraph_choices)
            .open(self.open_select == Some("paragraph-enter"))
            .on_toggle(move |window, cx| on_para_toggle(EditorTabIntent::ToggleSelect("paragraph-enter"), window, cx))
            .on_dismiss(move |window, cx| on_para_dismiss(EditorTabIntent::DismissSelect, window, cx))
            .on_select(move |val, window, cx| on_para_select(EditorTabIntent::SetParagraphEnter(val.clone()), window, cx));

        let on_typewriter = emit.clone();
        let typewriter = Switch::new("typewriter-mode", self.typewriter_mode)
            .on_click(move |_, window, cx| on_typewriter(EditorTabIntent::ToggleTypewriterMode, window, cx));

        let writing = SettingsGroup::new()
            .title(self.writing_group_title)
            .child(SettingRow::new(self.paragraph_label).description(self.paragraph_description).control(paragraph))
            .child(SettingRow::new(self.typewriter_label).description(self.typewriter_hint).inline_control(typewriter));

        let width = self.content_width;
        let widths = track().children(self.width_options.into_iter().map(|(w, label)| {
            let on_pick = emit.clone();
            segment(SharedString::from(format!("width-{}", w.id())), w == width)
                .label(label)
                .on_click(move |_, window, cx| on_pick(EditorTabIntent::SetContentWidth(w), window, cx))
        }));

        let spacing = self.line_spacing;
        let spacings = track().children(self.line_spacing_options.into_iter().map(|(s, label)| {
            let on_pick = emit.clone();
            segment(SharedString::from(format!("line-spacing-{}", s.id())), s == spacing)
                .label(label)
                .on_click(move |_, window, cx| on_pick(EditorTabIntent::SetLineSpacing(s), window, cx))
        }));

        let math_align = self.math_align;
        let math_aligns = track().children(self.math_align_options.into_iter().map(|(a, label)| {
            let on_pick = emit.clone();
            segment(SharedString::from(format!("math-align-{}", a.id())), a == math_align)
                .label(label)
                .on_click(move |_, window, cx| on_pick(EditorTabIntent::SetMathAlign(a), window, cx))
        }));

        let on_font_toggle = emit.clone();
        let on_font_dismiss = emit.clone();
        let on_font_select = emit.clone();
        let font_picker = Select::new("math-font", self.math_font.id())
            .choices(self.math_font_choices)
            .open(self.open_select == Some("math-font"))
            .menu_width(px(280. * k))
            .on_toggle(move |window, cx| on_font_toggle(EditorTabIntent::ToggleSelect("math-font"), window, cx))
            .on_dismiss(move |window, cx| on_font_dismiss(EditorTabIntent::DismissSelect, window, cx))
            .on_select(move |val, window, cx| {
                on_font_select(EditorTabIntent::SetMathFont(MathFontChoice::from_id(val.as_ref())), window, cx)
            });
        // This is the real formula renderer, not a text imitation. The setting
        // preview changes immediately and exercises the same fallback policy.
        let preview = v_flex()
            .gap_1()
            .child(div().text_size(theme.font_size.caption).text_color(theme.colors.muted).child(self.math_font_preview_label))
            .child(
                div()
                    .id("math-font-preview")
                    .debug_selector(|| "math-font-preview".into())
                    .w_full()
                    .overflow_x_scroll()
                    .flex()
                    .items_center()
                    .p_2()
                    .rounded(theme.radius.md)
                    .bg(theme.colors.control_fill)
                    .child(
                        mathglyph::math(MATH_FONT_PREVIEW, false)
                            .font_choice(self.math_font)
                            .font_size(px(theme.content.body.size * 1.25))
                            .color(theme.colors.text),
                    ),
            );
        let layout = SettingsGroup::new()
            .title(self.layout_group_title)
            .child(SettingRow::new(self.width_label).description(self.width_hint).control(widths))
            .child(SettingRow::new(self.line_spacing_label).description(self.line_spacing_hint).control(spacings))
            .child(SettingRow::new(self.math_align_label).description(self.math_align_hint).control(math_aligns))
            .child(
                SettingRow::new(self.math_font_label)
                    .description(self.math_font_hint)
                    .stacked()
                    .control(v_flex().w_full().gap_2().child(font_picker).child(preview)),
            );

        settings_tab_body("editor", self.scroll, &theme, [writing.into_any_element(), layout.into_any_element()])
    }
}

// ---------------------------------------------------------------------------
// Appearance Tab
// ---------------------------------------------------------------------------

/// Custom-themes row projection (shown when file-manager access is supported).
pub struct CustomThemesRowProps {
    pub label: SharedString,
    pub hint: SharedString,
    pub errors_heading: SharedString,
    pub errors: Vec<String>,
    pub new_button_label: SharedString,
}

/// Font-family picker row projection for one [`FontRole`].
pub struct FontPickerProps {
    pub role: FontRole,
    pub label: SharedString,
    pub hint: Option<SharedString>,
    pub chosen: SharedString,
    pub trigger_label: SharedString,
    pub empty_label: SharedString,
    pub choices: Vec<Choice>,
}

/// Font-size stepper row projection (`− 13 px +` with reset button).
pub struct SizeStepperProps {
    pub label: SharedString,
    pub hint: SharedString,
    pub shown: u8,
    pub changed: bool,
    pub range: RangeInclusive<u8>,
}

/// Typed interaction intent emitted by [`AppearanceTabProps::paint`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AppearanceTabIntent {
    ToggleSelect(&'static str),
    DismissSelect,
    SetThemeMode(ThemeMode),
    SelectLightTheme(&'static str),
    SelectDarkTheme(&'static str),
    NewCustomTheme,
    SetAccent(SharedString),
    ToggleLandscape,
    SetFont(FontRole, SharedString),
    ResetFont(FontRole),
    SetUiSize(u8),
    ResetUiSize,
    SetContentSize(u8),
    ResetContentSize,
}

/// Pure view-model projection for the Appearance settings tab.
pub struct AppearanceTabProps<'a> {
    pub theme_group_title: SharedString,
    pub theme_mode_label: SharedString,
    pub theme_mode_hint: SharedString,
    pub theme_mode: ThemeMode,
    pub theme_mode_choices: Vec<Choice>,
    pub light_theme_label: SharedString,
    pub light_themes: Vec<ThemeSample>,
    pub dark_theme_label: SharedString,
    pub dark_themes: Vec<ThemeSample>,
    pub custom_themes: Option<CustomThemesRowProps>,
    pub accent_label: SharedString,
    pub accent_hint: SharedString,
    pub accent_selected: SharedString,
    pub accent_choices: Vec<Choice>,
    pub landscape_label: SharedString,
    pub landscape_hint: SharedString,
    pub landscape: bool,
    pub text_group_title: SharedString,
    pub ui_font: FontPickerProps,
    pub ui_size: SizeStepperProps,
    pub content_font: FontPickerProps,
    pub content_size: SizeStepperProps,
    pub heading_font: FontPickerProps,
    pub mono_font: FontPickerProps,
    pub open_select: Option<&'static str>,
    pub font_search_field: Entity<TextField>,
    pub font_cursor: Option<usize>,
    pub font_scroll: &'a ScrollHandle,
    pub scroll: &'a ScrollHandle,
}

impl AppearanceTabProps<'_> {
    pub fn paint(self, window: &Window, cx: &App, on_intent: impl Fn(AppearanceTabIntent, &mut Window, &mut App) + 'static) -> AnyElement {
        let theme = cx.theme();
        let columns = match cx.try_global::<SettingsPaneWidth>() {
            Some(SettingsPaneWidth(pane_w)) => swatch_columns_for_pane(*pane_w, theme.ui_scale),
            None => swatch_columns(f32::from(window.viewport_size().width), theme.ui_scale),
        };
        let emit = Rc::new(on_intent);

        let on_mode_toggle = emit.clone();
        let on_mode_dismiss = emit.clone();
        let on_mode_select = emit.clone();
        let mode = Select::new("theme-mode", theme_mode_id(self.theme_mode))
            .choices(self.theme_mode_choices)
            .open(self.open_select == Some("theme-mode"))
            .on_toggle(move |window, cx| on_mode_toggle(AppearanceTabIntent::ToggleSelect("theme-mode"), window, cx))
            .on_dismiss(move |window, cx| on_mode_dismiss(AppearanceTabIntent::DismissSelect, window, cx))
            .on_select(move |val, window, cx| on_mode_select(AppearanceTabIntent::SetThemeMode(parse_theme_mode_id(val)), window, cx));

        let light_gallery = ThemeGallery::new(&theme, columns).render(self.light_themes, |ThemePick(id)| {
            let on_pick = emit.clone();
            move |_, window, cx| on_pick(AppearanceTabIntent::SelectLightTheme(id), window, cx)
        });
        let dark_gallery = ThemeGallery::new(&theme, columns).render(self.dark_themes, |ThemePick(id)| {
            let on_pick = emit.clone();
            move |_, window, cx| on_pick(AppearanceTabIntent::SelectDarkTheme(id), window, cx)
        });

        let custom_row = self.custom_themes.map(|custom| {
            let on_new = emit.clone();
            SettingRow::new(custom.label)
                .description(custom.hint)
                .when(!custom.errors.is_empty(), |d| {
                    d.child(
                        v_flex()
                            .gap_1()
                            .text_size(theme.font_size.caption)
                            .text_color(theme.colors.danger)
                            .child(custom.errors_heading)
                            .children(custom.errors.into_iter().map(|e| div().pl_2().child(e))),
                    )
                })
                .control(
                    Button::secondary("new-theme", custom.new_button_label)
                        .on_click(move |_, window, cx| on_new(AppearanceTabIntent::NewCustomTheme, window, cx)),
                )
        });

        let on_accent_toggle = emit.clone();
        let on_accent_dismiss = emit.clone();
        let on_accent_select = emit.clone();
        let accent = Select::new("accent", self.accent_selected)
            .choices(self.accent_choices)
            .open(self.open_select == Some("accent"))
            .on_toggle(move |window, cx| on_accent_toggle(AppearanceTabIntent::ToggleSelect("accent"), window, cx))
            .on_dismiss(move |window, cx| on_accent_dismiss(AppearanceTabIntent::DismissSelect, window, cx))
            .on_select(move |val, window, cx| on_accent_select(AppearanceTabIntent::SetAccent(val.clone()), window, cx));

        let on_landscape = emit.clone();
        let landscape = Switch::new("sidebar-landscape", self.landscape)
            .on_click(move |_, window, cx| on_landscape(AppearanceTabIntent::ToggleLandscape, window, cx));

        let colors = SettingsGroup::new()
            .title(self.theme_group_title)
            .child(SettingRow::new(self.theme_mode_label).description(self.theme_mode_hint).control(mode))
            .child(SettingRow::new(self.light_theme_label).stacked().control(light_gallery))
            .child(SettingRow::new(self.dark_theme_label).stacked().control(dark_gallery))
            .child(SettingRow::new(self.accent_label).description(self.accent_hint).control(accent))
            .child(SettingRow::new(self.landscape_label).description(self.landscape_hint).inline_control(landscape))
            .when_some(custom_row, |d, row| d.child(row));

        let open_select = self.open_select;
        let font_search_field = self.font_search_field;
        let font_cursor = self.font_cursor;
        let font_scroll = self.font_scroll;
        let ui_scale = theme.ui_scale;
        let build_font_row = |font: FontPickerProps| {
            let role = font.role;
            let id = font_picker_id(role);
            let open = open_select == Some(id);
            let changed = !font.chosen.is_empty();
            let on_toggle = emit.clone();
            let on_dismiss = emit.clone();
            let on_select = emit.clone();
            let on_reset = emit.clone();
            let mut select = Select::new(id, font.chosen)
                .choices(font.choices)
                .label(font.trigger_label)
                .menu_width(px(280. * ui_scale))
                .empty_label(font.empty_label)
                .open(open)
                .on_toggle(move |window, cx| on_toggle(AppearanceTabIntent::ToggleSelect(id), window, cx))
                .on_dismiss(move |window, cx| on_dismiss(AppearanceTabIntent::DismissSelect, window, cx))
                .on_select(move |family, window, cx| on_select(AppearanceTabIntent::SetFont(role, family.clone()), window, cx));
            if open {
                select = select.search(font_search_field.clone()).preview(font_cursor, font_scroll);
            }
            let control = control_with_reset(id, changed, select, move |_, window, cx| {
                on_reset(AppearanceTabIntent::ResetFont(role), window, cx);
            });
            let mut row = SettingRow::new(font.label);
            if let Some(hint) = font.hint {
                row = row.description(hint);
            }
            row.control(control)
        };

        let build_size_row =
            |id: &'static str, spec: SizeStepperProps, make_set: fn(u8) -> AppearanceTabIntent, reset_intent: AppearanceTabIntent| {
                let (lo, hi) = (*spec.range.start(), *spec.range.end());
                let shown = spec.shown;
                let on_dec = emit.clone();
                let on_inc = emit.clone();
                let on_reset = emit.clone();
                let stepper = Stepper::new(id, format!("{shown} px"))
                    .can_decrement(shown > lo)
                    .can_increment(shown < hi)
                    .on_decrement(move |_, window, cx| {
                        let next = (i16::from(shown) - 1).clamp(i16::from(lo), i16::from(hi)) as u8;
                        on_dec(make_set(next), window, cx);
                    })
                    .on_increment(move |_, window, cx| {
                        let next = (i16::from(shown) + 1).clamp(i16::from(lo), i16::from(hi)) as u8;
                        on_inc(make_set(next), window, cx);
                    });
                let control = control_with_reset(id, spec.changed, stepper, move |_, window, cx| {
                    on_reset(reset_intent.clone(), window, cx);
                });
                SettingRow::new(spec.label).description(spec.hint).control(control)
            };

        let text = SettingsGroup::new()
            .title(self.text_group_title)
            .child(build_font_row(self.ui_font))
            .child(build_size_row("ui-size", self.ui_size, AppearanceTabIntent::SetUiSize, AppearanceTabIntent::ResetUiSize))
            .child(build_font_row(self.content_font))
            .child(build_size_row(
                "content-size",
                self.content_size,
                AppearanceTabIntent::SetContentSize,
                AppearanceTabIntent::ResetContentSize,
            ))
            .child(build_font_row(self.heading_font))
            .child(build_font_row(self.mono_font));

        settings_tab_body("appearance", self.scroll, &theme, [colors.into_any_element(), text.into_any_element()])
    }
}

// ---------------------------------------------------------------------------
// Agent Tab
// ---------------------------------------------------------------------------

/// Typed interaction intent emitted by [`AgentTabProps::paint`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AgentTabIntent {
    SetMode(&'static str),
    ToggleFollowEdits,
    ChooseImageFolder,
    ClearImageFolder,
    ToggleHttpEnabled,
    ToggleHttpAllowRemote,
    CopyHttpEndpoint,
    CopyHttpToken,
    RegenerateHttpToken,
    CopyClaudeCommand,
    CopyJsonConfig,
}

/// Pure view-model projection for the HTTP Transport group inside the Agent settings tab.
pub struct AgentHttpProps {
    pub title: SharedString,
    pub description: SharedString,
    pub enabled_label: SharedString,
    pub enabled_hint: SharedString,
    pub enabled: bool,
    pub endpoint_label: SharedString,
    pub endpoint_status: SharedString,
    pub endpoint_code: AnyElement,
    pub port_label: SharedString,
    pub port_hint: SharedString,
    pub port_field: Entity<TextField>,
    pub remote_label: SharedString,
    pub remote_hint: SharedString,
    pub allow_remote: bool,
    pub token_label: SharedString,
    pub token_hint: SharedString,
    pub token_code: AnyElement,
    pub regenerate_token_label: SharedString,
}

/// Pure view-model projection for the desktop Agent (MCP) settings tab.
pub struct AgentTabProps<'a> {
    pub access_title: SharedString,
    pub intro: SharedString,
    pub mode_label: SharedString,
    pub mode_description: SharedString,
    pub mode: &'static str,
    pub mode_options: Vec<(&'static str, SharedString)>,
    pub follow_edits_label: SharedString,
    pub follow_edits_hint: SharedString,
    pub follow_edits: bool,
    pub image_folder_label: SharedString,
    pub image_folder_description: SharedString,
    pub image_folder_choose_label: SharedString,
    pub has_image_folder: bool,
    pub instructions_label: SharedString,
    pub instructions_description: SharedString,
    pub instructions_field: Entity<TextField>,
    pub http: AgentHttpProps,
    pub clients_title: SharedString,
    pub tools_footer: SharedString,
    pub claude_title: SharedString,
    pub claude_code: AnyElement,
    pub other_clients_title: SharedString,
    pub json_config: AnyElement,
    pub mono_font: SharedString,
    pub scroll: &'a ScrollHandle,
}

impl AgentTabProps<'_> {
    pub fn paint(self, cx: &App, on_intent: impl Fn(AgentTabIntent, &mut Window, &mut App) + 'static) -> AnyElement {
        let theme = cx.theme();
        let emit = Rc::new(on_intent);

        let mode = self.mode;
        let segmented = Segmented::new().max_w(gpui::relative(1.)).children(self.mode_options.into_iter().map(|(id, label)| {
            let on_pick = emit.clone();
            Segment::new(id, id == mode).label(label).on_click(move |_, window, cx| on_pick(AgentTabIntent::SetMode(id), window, cx))
        }));

        let on_follow = emit.clone();
        let follow_toggle = Switch::new("agent-follow-edits", self.follow_edits)
            .on_click(move |_, window, cx| on_follow(AgentTabIntent::ToggleFollowEdits, window, cx));

        let on_choose = emit.clone();
        let choose = Button::secondary("agent-image-folder", self.image_folder_choose_label)
            .on_click(move |_, window, cx| on_choose(AgentTabIntent::ChooseImageFolder, window, cx));
        let on_clear = emit.clone();
        let clear = self.has_image_folder.then(|| {
            IconButton::new("agent-image-folder-clear", "x")
                .on_click(move |_, window, cx| on_clear(AgentTabIntent::ClearImageFolder, window, cx))
        });
        let folder_row = SettingRow::new(self.image_folder_label)
            .description(self.image_folder_description)
            .control(div().flex().flex_wrap().items_center().gap(px(4.)).children(clear).child(choose));

        let instructions_row =
            SettingRow::new(self.instructions_label).description(self.instructions_description).control(self.instructions_field).stacked();

        let access = SettingsGroup::new()
            .title(self.access_title)
            .description(self.intro)
            .child(SettingRow::new(self.mode_label).description(self.mode_description).control(segmented))
            .child(folder_row)
            .child(SettingRow::new(self.follow_edits_label).description(self.follow_edits_hint).inline_control(follow_toggle))
            .child(instructions_row);

        let http_cfg = self.http;
        let on_http_toggle = emit.clone();
        let http_toggle = Switch::new("agent-http-enabled", http_cfg.enabled)
            .on_click(move |_, window, cx| on_http_toggle(AgentTabIntent::ToggleHttpEnabled, window, cx));

        let mut http_group = SettingsGroup::new()
            .title(http_cfg.title)
            .description(http_cfg.description)
            .child(SettingRow::new(http_cfg.enabled_label).description(http_cfg.enabled_hint).inline_control(http_toggle));

        if http_cfg.enabled {
            let on_copy_ep = emit.clone();
            let ep_block = CopyableCodeBlock::new("mcp-http-endpoint", http_cfg.endpoint_code)
                .font_family(self.mono_font.clone())
                .on_copy(move |_, window, cx| on_copy_ep(AgentTabIntent::CopyHttpEndpoint, window, cx));

            let on_remote = emit.clone();
            let remote_toggle = Switch::new("agent-http-remote", http_cfg.allow_remote)
                .on_click(move |_, window, cx| on_remote(AgentTabIntent::ToggleHttpAllowRemote, window, cx));

            let on_copy_tok = emit.clone();
            let tok_block = CopyableCodeBlock::new("mcp-http-token", http_cfg.token_code)
                .font_family(self.mono_font.clone())
                .on_copy(move |_, window, cx| on_copy_tok(AgentTabIntent::CopyHttpToken, window, cx));

            let on_regen = emit.clone();
            let regen_btn = Button::secondary("agent-http-regen-token", http_cfg.regenerate_token_label)
                .on_click(move |_, window, cx| on_regen(AgentTabIntent::RegenerateHttpToken, window, cx));

            http_group = http_group
                .child(SettingRow::new(http_cfg.endpoint_label).description(http_cfg.endpoint_status).control(ep_block).stacked())
                .child(
                    SettingRow::new(http_cfg.port_label)
                        .description(http_cfg.port_hint)
                        .control(div().w(px(110.)).child(http_cfg.port_field)),
                )
                .child(SettingRow::new(http_cfg.remote_label).description(http_cfg.remote_hint).inline_control(remote_toggle))
                .child(
                    SettingRow::new(http_cfg.token_label)
                        .description(http_cfg.token_hint)
                        .control(
                            div()
                                .w_full()
                                .flex()
                                .flex_col()
                                .gap(px(6.))
                                .child(tok_block)
                                .child(div().flex().justify_end().child(regen_btn)),
                        )
                        .stacked(),
                );
        }

        let on_copy_claude = emit.clone();
        let on_copy_json = emit;
        let claude_block = CopyableCodeBlock::new("mcp-claude", self.claude_code)
            .font_family(self.mono_font.clone())
            .on_copy(move |_, window, cx| on_copy_claude(AgentTabIntent::CopyClaudeCommand, window, cx));
        let json_block = CopyableCodeBlock::new("mcp-json", self.json_config)
            .font_family(self.mono_font)
            .on_copy(move |_, window, cx| on_copy_json(AgentTabIntent::CopyJsonConfig, window, cx));

        let clients = SettingsGroup::new()
            .title(self.clients_title)
            .footer(self.tools_footer)
            .child(SettingRow::new(self.claude_title).control(claude_block).stacked())
            .child(SettingRow::new(self.other_clients_title).control(json_block).stacked());

        settings_tab_body(
            "agent",
            self.scroll,
            &theme,
            [access.into_any_element(), http_group.into_any_element(), clients.into_any_element()],
        )
    }
}

// ---------------------------------------------------------------------------
// Sync Tab
// ---------------------------------------------------------------------------

/// One mode option in the Sync mode segmented control (Off / iCloud / Server).
pub struct SyncModeOption {
    pub enabled: bool,
    pub icloud: bool,
    pub id: &'static str,
    pub label: SharedString,
}

/// Self-hosted sync server URL + token inputs (shown when self-hosted mode is active).
pub struct SyncServerFieldsProps {
    pub server_label: SharedString,
    pub server_hint: SharedString,
    pub server_field: Entity<TextField>,
    pub token_label: SharedString,
    pub token_hint: SharedString,
    pub token_field: Entity<TextField>,
}

/// Projected overwritten sync conflict copies section rendered via [`LostCopyCard`].
pub struct SyncLostCopiesProps {
    pub title: SharedString,
    pub hint: SharedString,
    pub cards: Vec<SyncConflictView>,
}

/// Projected "Start over" destructive reset row for an active self-hosted sync session.
pub struct SyncStartOverProps {
    pub title: SharedString,
    pub label: SharedString,
    pub hint: SharedString,
    pub button_label: SharedString,
}

/// Typed interaction intent emitted by [`SyncTabProps::paint`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncTabIntent {
    SetMode { enabled: bool, icloud: bool },
    OpenAppStore,
    Conflict(SyncConflictIntent),
    StartOver,
}

/// Pure view-model projection for the Sync settings tab.
pub struct SyncTabProps<'a> {
    pub connection_title: SharedString,
    pub intro: SharedString,
    pub mode_label: SharedString,
    pub modes: Vec<SyncModeOption>,
    pub current_mode: (bool, bool),
    pub status: SyncStatusView,
    pub server_fields: Option<SyncServerFieldsProps>,
    pub lost_copies: Option<SyncLostCopiesProps>,
    pub start_over: Option<SyncStartOverProps>,
    pub scroll: &'a ScrollHandle,
}

impl SyncTabProps<'_> {
    pub fn paint(self, cx: &App, on_intent: impl Fn(SyncTabIntent, &mut Window, &mut App) + 'static) -> AnyElement {
        let theme = cx.theme();
        let emit = Rc::new(on_intent);
        let current = self.current_mode;

        let toggle = Segmented::new().children(self.modes.into_iter().map(|opt| {
            let on_pick = emit.clone();
            let (enabled, icloud) = (opt.enabled, opt.icloud);
            Segment::new(opt.id, (enabled, icloud) == current)
                .label(opt.label)
                .on_click(move |_, window, cx| on_pick(SyncTabIntent::SetMode { enabled, icloud }, window, cx))
        }));

        let on_store = emit.clone();
        let status = self.status.paint(&theme, move |_, window, cx| on_store(SyncTabIntent::OpenAppStore, window, cx));

        let mut connection = SettingsGroup::new()
            .title(self.connection_title)
            .description(self.intro)
            .child(SettingRow::new(self.mode_label).control(toggle))
            .child(SettingRow::untitled().control(status).stacked());

        if let Some(fields) = self.server_fields {
            connection = connection
                .child(SettingRow::new(fields.server_label).description(fields.server_hint).control(fields.server_field).stacked())
                .child(SettingRow::new(fields.token_label).description(fields.token_hint).control(fields.token_field).stacked());
        }

        let mut groups = vec![connection.into_any_element()];

        if let Some(lost) = self.lost_copies {
            if !lost.cards.is_empty() {
                let cards = lost.cards.into_iter().map(|view| {
                    let on_conflict = emit.clone();
                    LostCopyCard::new(view).on_intent(move |intent, window, cx| on_conflict(SyncTabIntent::Conflict(intent), window, cx))
                });
                groups.push(SettingsGroup::new().title(lost.title).description(lost.hint).children(cards).into_any_element());
            }
        }

        if let Some(start_over) = self.start_over {
            let on_reset = emit;
            groups.push(
                SettingsGroup::new()
                    .title(start_over.title)
                    .child(
                        SettingRow::new(start_over.label).description(start_over.hint).control(
                            Button::secondary("sync-start-over", start_over.button_label)
                                .on_click(move |_, window, cx| on_reset(SyncTabIntent::StartOver, window, cx)),
                        ),
                    )
                    .into_any_element(),
            );
        }

        settings_tab_body("sync", self.scroll, &theme, groups)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swatches_respect_large_type_and_the_navigation_column() {
        assert_eq!(swatch_columns(320., 18. / 13.), 1);
        assert_eq!(swatch_columns(320., 1.), 2);
        assert_eq!(swatch_columns(390., 18. / 13.), 2);
        assert_eq!(swatch_columns(720., 1.), 3);
        assert_eq!(swatch_columns(1280., 1.), 4);
    }

    #[test]
    fn formula_preview_exercises_available_font_backends() {
        for choice in MathFontChoice::ALL {
            let expected = if choice.available() { choice } else { MathFontChoice::Classic };
            assert_eq!(mathglyph::layout_with_font(MATH_FONT_PREVIEW, false, choice).unwrap().font_choice(), expected);
        }
    }

    #[test]
    fn font_navigation_is_bounded_even_after_filtering() {
        assert_eq!(next_font_index(None, 0, false), None);
        assert_eq!(next_font_index(None, 3, true), Some(2));
        assert_eq!(next_font_index(Some(8), 1, true), Some(0));
        assert_eq!(next_font_index(Some(1), 3, false), Some(2));
        assert_eq!(next_font_index(Some(2), 3, false), Some(2));
    }
}
