//! Back/forward navigation history of pages.

use crate::page::{PageRoute, PageViewState};

#[derive(Clone, Debug)]
pub struct HistoryEntry {
    pub route: PageRoute,
    pub view_state: PageViewState,
}

#[derive(Clone, Debug, Default)]
pub struct PageHistory {
    back: Vec<HistoryEntry>,
    forward: Vec<HistoryEntry>,
}

impl PageHistory {
    pub fn can_back(&self) -> bool {
        !self.back.is_empty()
    }

    pub fn can_forward(&self) -> bool {
        !self.forward.is_empty()
    }

    pub fn push(&mut self, from_route: PageRoute, from_state: PageViewState) {
        self.back.push(HistoryEntry { route: from_route, view_state: from_state });
        self.forward.clear();
    }

    pub fn go_back(&mut self, current_route: PageRoute, current_state: PageViewState) -> Option<HistoryEntry> {
        let entry = self.back.pop()?;
        self.forward.push(HistoryEntry { route: current_route, view_state: current_state });
        Some(entry)
    }

    pub fn go_forward(&mut self, current_route: PageRoute, current_state: PageViewState) -> Option<HistoryEntry> {
        let entry = self.forward.pop()?;
        self.back.push(HistoryEntry { route: current_route, view_state: current_state });
        Some(entry)
    }

    pub fn clear(&mut self) {
        self.back.clear();
        self.forward.clear();
    }
}
