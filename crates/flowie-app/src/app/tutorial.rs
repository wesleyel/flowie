//! The tutorial outline: seeded on first launch and reopened from
//! Help → Flowie Tutorial. Written as Markdown lists in `tutorial/<locale>.md`
//! with a few directives in `{{…}}` at the end of a line (see `flowie_doc::tutorial`, which
//! turns them into bullets; `{{image <name>}}` shows `IMAGES[name]`) and a few placeholders
//! anywhere, filled in here before parsing:
//!
//! - `{{key:<shortcut id>}}`: that shortcut's current keys, as this platform writes them
//! - `{{mod:<modifier>}}`: a modifier's name ("⌥" on macOS, "Alt" elsewhere)
//! - `{{mcp-command}}`: the `claude mcp add` command for this install
//! - `{{today}}`: today's date

use std::collections::HashMap;

use flowie_core::{NodeId, ROOT};
use gpui::{Context, Window};

use crate::outline::{OpenTutorial, Outline};

const TUTORIALS: &[(&str, &str)] = &[("en", include_str!("../../tutorial/en.md")), ("zh-CN", include_str!("../../tutorial/zh-CN.md"))];

/// Pictures the tutorial shows, by `{{image <name>}}` name.
const IMAGES: &[(&str, &[u8])] = &[("icon", include_bytes!("../../../../assets/icon.png"))];

use flowie_doc::tutorial::SAVED_SEARCH;
pub use flowie_doc::tutorial::TUTORIAL_META;

fn source() -> &'static str {
    let code = crate::app::i18n::active();
    TUTORIALS.iter().find(|(c, _)| *c == code).unwrap_or(&TUTORIALS[0]).1
}

/// Fill the placeholders of a tutorial source. Unknown ones are left for
/// the directive pass (and caught by the tests).
fn render(src: &str, keys: &HashMap<String, Vec<String>>, mcp_command: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let mut rest = src;
    while let Some(start) = rest.find("{{") {
        let Some(len) = rest[start..].find("}}") else { break };
        let inner = &rest[start + 2..start + len];
        let value = match inner.split_once(':') {
            Some(("key", id)) => Some(crate::app::keymap::hint(id, keys)),
            Some(("mod", m)) => Some(crate::app::platform::modifier_name(m).to_string()),
            _ => match inner {
                "mcp-command" => Some(mcp_command.to_string()),
                "today" => Some(flowie_core::search::today()),
                _ => None,
            },
        };
        out.push_str(&rest[..start]);
        match value {
            Some(v) => out.push_str(&v),
            None => out.push_str(&rest[start..start + len + 2]),
        }
        rest = &rest[start + len + 2..];
    }
    out.push_str(rest);
    out
}

impl Outline {
    /// Insert the tutorial at `index` under Home; returns its top bullet.
    /// Not committed: the caller decides whether it is an undo step.
    pub fn insert_tutorial(&mut self, index: usize) -> NodeId {
        #[cfg(not(target_family = "wasm"))]
        let mcp_command = crate::agent::mcp::Setup::new(self.db_path.as_deref()).claude_command();
        #[cfg(target_family = "wasm")]
        let mcp_command = "claude mcp add flowie -- flowie mcp".to_string();
        let text = render(source(), &self.config.keys, &mcp_command);
        // The pictures it shows, stored first. Without an image folder (or on a write error)
        // an image bullet stays a plain bullet.
        let stored: HashMap<&str, String> = IMAGES
            .iter()
            .filter(|(name, _)| text.contains(&format!("{{{{image {name}}}}}")))
            .filter_map(|(name, bytes)| Some((*name, self.store_image(bytes).ok()?)))
            .collect();
        let root = flowie_doc::tutorial::insert(&mut self.ws, index, &text, |name| stored.get(name).cloned());
        if !self.saved_searches.iter().any(|s| s == SAVED_SEARCH) {
            self.saved_searches.push(SAVED_SEARCH.to_string());
            self.save_searches();
        }
        self.sync.tutorial_added(root);
        root
    }

    /// Help → Flowie Tutorial: a fresh copy at the end of Home, zoomed into.
    pub fn open_tutorial(&mut self, _: &OpenTutorial, _: &mut Window, cx: &mut Context<Self>) {
        let before = None;
        let id = self.insert_tutorial(self.ws.tree.children(ROOT).len());
        self.commit_structure(before, cx);
        self.zoom_to(id, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::TUTORIALS;

    /// Every locale's tutorial parses into one top bullet, and its links and
    /// mirrors name bullets that exist.
    #[test]
    fn tutorials_are_well_formed() {
        for (code, md) in TUTORIALS {
            let items = flowie_core::io::parse_text(md);
            assert_eq!(items.len(), 1, "{code}: one top bullet");
            let names: Vec<&str> = md.match_indices("{{#").map(|(i, _)| &md[i + 3..i + 3 + md[i + 3..].find("}}").unwrap()]).collect();
            for (i, _) in md.match_indices("(flowie:@") {
                let rest = &md[i + 9..];
                let name = &rest[..rest.find(')').unwrap()];
                assert!(names.contains(&name), "{code}: link to unknown {name}");
            }
            for (i, _) in md.match_indices("{{image ") {
                let rest = &md[i + 8..];
                let name = &rest[..rest.find("}}").unwrap()];
                assert!(super::IMAGES.iter().any(|(n, _)| *n == name), "{code}: unknown image {name}");
            }
            for (i, _) in md.match_indices("{{mirror ") {
                let rest = &md[i + 9..];
                let name = &rest[..rest.find("}}").unwrap()];
                assert!(names.contains(&name), "{code}: mirror of unknown {name}");
            }
        }
        assert_eq!(TUTORIALS[0].1.lines().count(), TUTORIALS[1].1.lines().count(), "translations have the same lines");
    }

    #[test]
    fn placeholders_name_real_shortcuts_and_all_get_filled() {
        let ids: std::collections::HashSet<&str> = crate::app::keymap::BINDINGS.iter().map(|b| b.id).collect();
        for (code, md) in TUTORIALS {
            let mut rest = *md;
            while let Some(at) = rest.find("{{key:") {
                let id = &rest[at + 6..at + rest[at..].find("}}").unwrap()];
                assert!(ids.contains(id), "{code}: unknown shortcut id {id:?}");
                rest = &rest[at + 6..];
            }
            let text = super::render(md, &std::collections::HashMap::new(), "claude mcp add flowie -- flowie mcp");
            for leftover in ["{{key:", "{{mod:", "{{mcp-command}}", "{{today}}"] {
                assert!(!text.contains(leftover), "{code}: {leftover} left unfilled");
            }
            assert!(!text.contains("Mac") && !text.contains("/Applications"), "{code}: macOS-only wording");
        }
    }

    #[test]
    fn render_fills_keys_from_overrides() {
        let mut keys = std::collections::HashMap::new();
        keys.insert("jump".to_string(), vec!["f9".to_string()]);
        assert_eq!(super::render("Press {{key:jump}}.", &keys, ""), "Press F9.");
        assert_eq!(super::render("{{collapsed}} stays", &keys, ""), "{{collapsed}} stays");
    }
}
