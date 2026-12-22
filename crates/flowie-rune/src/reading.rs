//! Reading is a temporary mode of the outline, not a document preference.
//! Explicit checkboxes and folds stay interactive, like the GPUI page.
use crate::{State, overlays::Action};
use rune::Tx;

#[cfg(test)]
mod tests;

impl State {
    pub(crate) fn toggle_reading(&mut self, tx: &mut Tx) {
        // A formula source bar can own an uncommitted draft. Let its own
        // confirm/cancel controls resolve that draft before changing mode.
        if self.blocked || self.math.is_some() {
            return;
        }
        self.reading_mode = !self.reading_mode;
        self.reading_match = None;
        if self.reading_mode {
            // The document already contains the last committed text. Drop
            // the native preedit buffer instead of replaying it as an edit.
            self.settle();
            self.clear_selection();
            self.pressed_markup = None;
            self.lifting = None;
            self.guide = None;
            self.toast = None;
            self.transfers.cancel_import();
            self.copied.cancel_pending();
        }
        tx.instant();
        tx.blur();
    }
}

impl Action {
    // Keep the command palette, menus, custom shortcuts and native key
    // aliases on one policy. Direct todo clicks do not issue Complete.
    pub(crate) fn available_in_reading(self) -> bool {
        use Action::*;
        matches!(
            self,
            Back | Forward
                | ZoomOut
                | FindNext
                | FindPrevious
                | Search
                | FindHere
                | ClearFilter
                | SaveSearch
                | ClearSearchHistory
                | Commands
                | Appearance
                | Help
                | Home
                | Today
                | Calendar
                | MirrorSource
                | ScrollTop
                | ScrollBottom
                | Trash
                | OpenRow
                | Star
                | Copy
                | CopyPlain
                | CopyLink
                | Collapse
                | Expand
                | Levels(_)
                | StepDepth(_)
                | HideCompleted
                | ToggleSidebar
                | ToggleDark
                | TextSize(_)
                | ContentWidth
                | TypewriterMode
                | ReadingMode
                | Flush
                | Export
                | Exchange
                | Save(_)
                | Package
                | Sync
        )
    }
}
