//! Editor settings tab: projects paragraph Enter behavior, content width, line
//! spacing, math alignment, and typewriter mode into
//! [`flowie_ui::components::settings::EditorTabProps`].

use gpui::{AnyElement, Context, SharedString, Window};

use crate::actions::keymap;
use crate::config::ParagraphEnter;
use crate::settings::SettingsPage;
use flowie_ui::components::settings::{EditorTabIntent, EditorTabProps};
use flowie_ui::components::Choice;
use flowie_ui::config::{math_font_label, ContentWidth, LineSpacing, MathAlign, MathFontChoice, MATH_FONT_CHOICES};
use flowie_ui::i18n::t;

impl SettingsPage {
    pub(super) fn render_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let cfg = self.config.read(cx).config().clone();
        let current_para = cfg.paragraph_enter;

        let width_hint: SharedString = match keymap::shortcut_text("content-width", &cfg) {
            Some(shortcut) => t!("settings.editor.width.hint", shortcut = shortcut).into(),
            None => t!("settings.editor.width.hint_plain").into(),
        };
        let typewriter_hint: SharedString = match keymap::shortcut_text("typewriter-mode", &cfg) {
            Some(shortcut) => t!("settings.editor.typewriter_mode.hint", shortcut = shortcut).into(),
            None => t!("settings.editor.typewriter_mode.hint_plain").into(),
        };

        let math_font_available = cfg.math_font.available();
        let math_font = if math_font_available { cfg.math_font } else { MathFontChoice::Classic };
        let math_font_hint = if math_font_available {
            t!("settings.editor.math_font.hint").into()
        } else {
            format!(
                "{}\n{}",
                t!("settings.editor.math_font.hint"),
                t!("settings.editor.math_font.unavailable", font = math_font_label(cfg.math_font))
            )
            .into()
        };

        let entity = cx.entity();
        EditorTabProps {
            writing_group_title: t!("settings.editor.group.writing").into(),
            paragraph_label: t!("settings.editor.paragraph_enter.label").into(),
            paragraph_description: current_para.description().into(),
            paragraph_enter: current_para.id().into(),
            paragraph_choices: ParagraphEnter::ALL.into_iter().map(|mode| Choice::new(mode.id(), mode.label())).collect(),
            open_select: self.open_select,
            typewriter_label: t!("settings.editor.typewriter_mode.label").into(),
            typewriter_hint,
            typewriter_mode: cfg.typewriter_mode,
            layout_group_title: t!("settings.editor.group.layout").into(),
            width_label: t!("settings.editor.width.label").into(),
            width_hint,
            content_width: cfg.content_width,
            width_options: ContentWidth::ALL.into_iter().map(|w| (w, w.label().into())).collect(),
            line_spacing_label: t!("settings.editor.line_spacing.label").into(),
            line_spacing_hint: t!("settings.editor.line_spacing.hint").into(),
            line_spacing: cfg.line_spacing,
            line_spacing_options: LineSpacing::ALL.into_iter().map(|s| (s, s.label().into())).collect(),
            math_align_label: t!("settings.editor.math_align.label").into(),
            math_align_hint: t!("settings.editor.math_align.hint").into(),
            math_align: cfg.math_align,
            math_align_options: MathAlign::ALL.into_iter().map(|a| (a, a.label().into())).collect(),
            math_font_label: t!("settings.editor.math_font.label").into(),
            math_font_hint,
            math_font,
            math_font_choices: MATH_FONT_CHOICES
                .into_iter()
                .filter(|font| font.available())
                .map(|font| Choice::new(font.id(), math_font_label(font)))
                .collect(),
            math_font_preview_label: t!("settings.editor.math_font.preview").into(),
            scroll: &self.scroll,
        }
        .paint(window, cx, move |intent, window, app| {
            entity.update(app, |this, cx| this.on_editor_intent(intent, window, cx));
        })
    }

    fn on_editor_intent(&mut self, intent: EditorTabIntent, window: &mut Window, cx: &mut Context<Self>) {
        match intent {
            EditorTabIntent::ToggleSelect(id) => self.toggle_select(id, window, cx),
            EditorTabIntent::DismissSelect => {
                self.open_select = None;
                cx.notify();
            }
            EditorTabIntent::SetParagraphEnter(id) => {
                self.open_select = None;
                let mode = ParagraphEnter::parse_id(id.as_ref());
                self.config.update(cx, |store, cx| store.update_mut(cx, |c| c.paragraph_enter = mode));
                cx.notify();
            }
            EditorTabIntent::SetContentWidth(w) => {
                self.config.update(cx, |store, cx| store.update_mut(cx, |c| c.content_width = w));
            }
            EditorTabIntent::SetLineSpacing(s) => {
                self.config.update(cx, |store, cx| store.update_mut(cx, |c| c.line_spacing = s));
            }
            EditorTabIntent::SetMathAlign(a) => {
                self.config.update(cx, |store, cx| store.update_mut(cx, |c| c.math_align = a));
            }
            EditorTabIntent::SetMathFont(font) => {
                self.open_select = None;
                if font.available() {
                    self.config.update(cx, |store, cx| store.update_mut(cx, |c| c.math_font = font));
                }
                cx.notify();
            }
            EditorTabIntent::ToggleTypewriterMode => {
                self.config.update(cx, |store, cx| store.update_mut(cx, |c| c.typewriter_mode = !c.typewriter_mode));
            }
        }
    }
}
