//! Saved queries use the shared, synced preference. Recent searches stay in
//! the device's notebook settings, separate from the Back and Forward stacks.
use crate::State;

impl State {
    /// Called on confirmation, before navigation saves local preferences.
    pub(crate) fn remember_search(&mut self, raw: &str) -> bool {
        let query = raw.trim();
        let recent = &mut self.prefs.recent_searches;
        if self.blocked || query.is_empty() || query.contains(['\r', '\n']) || recent.first().is_some_and(|q| q == query) {
            return false;
        }
        recent.retain(|q| q != query);
        recent.insert(0, query.to_owned());
        recent.truncate(12);
        true
    }

    pub(crate) fn clear_search_history(&mut self) {
        self.prefs.recent_searches.clear();
        self.save_preferences();
    }

    pub(crate) fn search_saved(&self, raw: &str) -> bool {
        let query = raw.trim();
        !query.is_empty() && self.doc.ws.pref("saved_searches").is_some_and(|saved| saved.lines().any(|q| q.trim() == query))
    }

    pub(crate) fn search_star(&self, raw: &str) -> (&'static str, &'static str) {
        if self.search_saved(raw) {
            (self.tr("Unsave search", "取消收藏搜索"), "star-filled")
        } else {
            (self.tr("Save search", "收藏搜索"), "star")
        }
    }

    pub(crate) fn toggle_saved_search(&mut self, raw: &str) {
        let query = raw.trim();
        if self.blocked || query.is_empty() || query.contains(['\r', '\n']) {
            return;
        }
        let mut saved = self.doc.saved_searches();
        let old_len = saved.len();
        saved.retain(|q| q.trim() != query);
        if saved.len() == old_len {
            saved.push(query.to_owned());
        }
        self.doc.ws.set_pref("saved_searches", &saved.join("\n"));
        self.persist();
    }
}
