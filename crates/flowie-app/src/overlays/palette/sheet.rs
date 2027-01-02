//! The modal owns query semantics, focus, motion and result identity. The
//! reusable sheet only receives a translated header and the existing field.
use gpui::{prelude::*, App, Context, Render, Window};

use flowie_ui::components::palette::{PaletteIntent, PaletteLayout, PaletteSheet, SaveSearchAction};
use flowie_ui::components::Scrim;
use flowie_ui::i18n::t;
use flowie_ui::ui::theme::ActiveTheme;

use super::{PaletteChoice, PaletteEvent, PaletteModal, PaletteMode};

impl PaletteModal {
    pub(super) fn on_palette_intent(&mut self, intent: &PaletteIntent, window: &mut Window, cx: &mut Context<Self>) {
        match *intent {
            PaletteIntent::Pick { position, revision } => {
                // A query change can recycle a visible slot before pointer-up.
                if revision == self.index.revision && position < self.entries.len() {
                    self.selected = position;
                    self.confirm(cx);
                }
            }
            PaletteIntent::ToggleSaveSearch => {
                let query = self.query(cx);
                self.toggle_save_query(&query, window, cx);
            }
            PaletteIntent::ToggleSavedSearchRow { position, revision } => {
                if revision == self.index.revision {
                    if let Some(PaletteChoice::Search(query)) = self.entries.get(position).map(|e| e.choice.clone()) {
                        self.toggle_save_query(&query, window, cx);
                    }
                }
            }
            PaletteIntent::Switch => self.toggle_jump_mode(window, cx),
            PaletteIntent::Dismiss => cx.emit(PaletteEvent::Closed),
            PaletteIntent::Focus => self.focus(window, cx),
        }
    }

    fn sheet_data(&self, commands: bool, cx: &App) -> PaletteSheet {
        let title = match &self.mode {
            PaletteMode::Commands => t!("palette.title.commands"),
            PaletteMode::Jump if commands => t!("palette.title.commands"),
            PaletteMode::NewPage => t!("shortcut.new-page"),
            PaletteMode::Jump => t!("palette.title.jump"),
            PaletteMode::MoveTo(_) => t!("palette.title.move"),
            PaletteMode::MirrorTo(_) => t!("palette.title.mirror_to"),
            PaletteMode::LinkTo { .. } => t!("palette.title.link"),
            PaletteMode::Mirror { .. } => t!("palette.title.mirror"),
            PaletteMode::ImportTo => t!("palette.title.import_to"),
        };
        let can_switch = self.mode == PaletteMode::Jump && !self.commands.is_empty();
        let save_search = (self.mode == PaletteMode::Jump && !commands).then(|| {
            let query = self.query(cx);
            let trimmed = query.trim();
            if trimmed.is_empty() {
                return None;
            }
            let saved = self.session.read(cx).saved_searches.iter().any(|s| s == trimmed);
            Some(SaveSearchAction { saved, label: if saved { t!("palette.unsave_search") } else { t!("palette.save_search") } })
        });
        PaletteSheet {
            title,
            switch_label: can_switch.then(|| if commands { t!("palette.bullets") } else { t!("palette.title.commands") }),
            input_icon: if self.mode == PaletteMode::NewPage {
                "plus"
            } else if commands {
                "command"
            } else {
                "search"
            }
            .into(),
            save_search: save_search.flatten(),
            selected: self.selected,
            count: self.entries.len(),
        }
    }
}

impl Render for PaletteModal {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let layout = PaletteLayout::measure(window.viewport_size(), theme.ui_scale);
        self.page_rows = layout.page_rows();
        let commands = self.command_query(self.query_field.read(cx).text()).is_some();
        let motion = self.entrance.sample(window, cx);
        let results = self.paint_index(layout, commands, cx);
        let sheet = self
            .sheet_data(commands, cx)
            .paint(layout, self.query_field.clone(), results, cx, cx.listener(Self::on_palette_intent))
            .motion(motion);
        Scrim::new()
            .motion(motion)
            .items_start()
            .track_focus(&self.focus)
            .on_left_mouse_down(cx.listener(|_, _, _, cx| cx.emit(PaletteEvent::Closed)))
            .child(sheet)
    }
}
