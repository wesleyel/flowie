//! One scroll position shared by the scrollbar and the keyboard. The logical
//! result count can be much larger than the set of rows built for a frame.
use gpui::{App, Context, ScrollStrategy, UniformListScrollHandle};

use flowie_ui::components::palette::{CommandLine, LineKind, PaletteLayout, PaletteRow, SaveSearchAction};
use flowie_ui::components::search::{SearchResultKind, SearchResultRow};
use flowie_ui::components::ScrollArea;
use flowie_ui::i18n::t;

use super::{icons, PaletteChoice, PaletteModal, PaletteMode};

pub(super) struct PaletteIndex {
    pub handle: UniformListScrollHandle,
    // Replacing a query can change what is under a pending pointer click.
    pub revision: u64,
    #[cfg(test)]
    pub largest_slice: usize,
}

impl PaletteIndex {
    pub fn new() -> Self {
        Self {
            handle: UniformListScrollHandle::new(),
            revision: 0,
            #[cfg(test)]
            largest_slice: 0,
        }
    }

    pub fn follow(&self, cursor: usize) {
        self.handle.scroll_to_item(cursor, ScrollStrategy::Nearest);
    }
}

impl PaletteModal {
    pub(super) fn project_row(&self, position: usize, commands: bool, cx: &App) -> Option<PaletteRow<'_>> {
        let entry = self.entries.get(position)?;
        let active = self.selected == position;
        let revision = self.index.revision;
        if commands || matches!(entry.choice, PaletteChoice::Command(_)) {
            return Some(PaletteRow::Command(CommandLine {
                position,
                revision,
                active,
                disabled: entry.disabled,
                checked: entry.checked,
                kind: LineKind::Caption,
                icon: entry.icon,
                label: &entry.label,
                detail: &entry.detail,
                shortcut: entry.shortcut.as_deref(),
            }));
        }
        let kind = match &entry.choice {
            PaletteChoice::Node(_) => SearchResultKind::Node { starred: entry.icon == icons::STAR },
            PaletteChoice::Search(_) if entry.icon == icons::SAVED_SEARCH => SearchResultKind::SavedSearch,
            _ => SearchResultKind::Action,
        };
        let save_star = if self.mode == PaletteMode::Jump {
            match &entry.choice {
                PaletteChoice::Search(query) if !query.trim().is_empty() => {
                    let trimmed = query.trim();
                    let saved = self.session.read(cx).saved_searches.iter().any(|s| s == trimmed);
                    Some(SaveSearchAction { saved, label: if saved { t!("palette.unsave_search") } else { t!("palette.save_search") } })
                }
                _ => None,
            }
        } else {
            None
        };
        Some(PaletteRow::Search(SearchResultRow {
            position,
            revision,
            active,
            disabled: entry.disabled,
            checked: entry.checked,
            kind,
            icon: entry.icon,
            label: &entry.label,
            detail: &entry.detail,
            ancestors: &entry.ancestors,
            highlight_terms: &self.highlight_terms,
            shortcut: entry.shortcut.as_deref(),
            save_star,
        }))
    }

    pub(super) fn paint_index(&self, layout: PaletteLayout, commands: bool, cx: &mut Context<Self>) -> ScrollArea {
        let count = self.entries.len();
        let status = (count == 0).then(|| {
            if self.search_task.is_some() {
                t!("outline.searching")
            } else if self.mode == PaletteMode::NewPage {
                t!("palette.on_home")
            } else if commands {
                t!("palette.no_commands")
            } else if self.query_field.read(cx).text().trim().is_empty() {
                t!("outline.query_empty")
            } else {
                t!("outline.query_no_matches")
            }
        });
        let modal = cx.entity();
        layout.results_list(
            "palette-list",
            "palette-bar",
            count,
            status,
            &self.index.handle,
            &self.scroll,
            move |visible, layout, _, app| {
                modal.update(app, |palette, cx| {
                    #[cfg(test)]
                    {
                        palette.index.largest_slice = palette.index.largest_slice.max(visible.len());
                    }
                    visible
                        .filter_map(|position| {
                            let row = palette.project_row(position, commands, cx)?;
                            Some(row.paint_with_command_terms(layout, &palette.command_terms, cx, cx.listener(Self::on_palette_intent)))
                        })
                        .collect()
                })
            },
        )
    }
}
