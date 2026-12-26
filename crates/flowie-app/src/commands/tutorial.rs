//! The tutorial outline: seeded on first launch and reopened from
//! Help -> Flowie Tutorial. Written in Outline MD (`crates/outlinemd/SPEC.md`) in
//! `tutorial/<locale>.md`, with placeholders filled in before parsing:
//!
//! - `{{key:<shortcut id>}}`: that shortcut's current keys, as this platform writes them
//! - `{{mod:<modifier>}}`: a modifier's name ("⌥" on macOS, "Alt" elsewhere)
//! - `{{mcp-command}}`: the `claude mcp add` command for this install
//! - `{{day:today}}` and `{{day:tomorrow}}`: live examples in ordinary tasks and notes.
//!
//! Unqualified date tokens belong to the template lesson, including code
//! samples like `{{today}}`. Leave those and inline queries intact.

use std::collections::HashMap;

use flowie_core::{NodeId, ROOT};
pub use flowie_doc::tutorial::{SAVED_SEARCH, TUTORIAL_META};

use crate::config::AppConfig;
use crate::services::session::DocumentSession;
use flowie_ui::i18n;
use flowie_ui::platform;

const TUTORIALS: &[(&str, &str)] = &[("en", include_str!("../../tutorial/en.md")), ("zh-CN", include_str!("../../tutorial/zh-CN.md"))];

/// Pictures the tutorial shows, by `[image:<name>]`.
const IMAGES: &[(&str, &[u8])] = &[("icon", include_bytes!("../../../../assets/icon.png"))];

fn source() -> &'static str {
    let code = i18n::active();
    TUTORIALS.iter().find(|(c, _)| *c == code).unwrap_or(&TUTORIALS[0]).1
}

/// Fill the placeholders of a tutorial source using custom key overrides (or `AppConfig`).
/// Unknown placeholders are left intact for the directive pass.
pub fn render(src: &str, config: &AppConfig, mcp_command: &str) -> String {
    let global_capture = config
        .effective_quick_capture_hotkey(platform::key_os())
        .map(|k| platform::key_text(&k))
        .unwrap_or_else(|| crate::actions::keymap::hint("quick-capture", config));
    render_with_key_hint_and_capture(src, &|id| crate::actions::keymap::hint(id, config), &global_capture, mcp_command)
}

fn render_with_key_hint_and_capture(src: &str, key_hint: &impl Fn(&str) -> String, global_capture: &str, mcp_command: &str) -> String {
    render_at(src, key_hint, global_capture, mcp_command, chrono::Local::now().date_naive())
}

fn render_at(src: &str, key_hint: &impl Fn(&str) -> String, global_capture: &str, mcp_command: &str, today: chrono::NaiveDate) -> String {
    let mut out = String::with_capacity(src.len());
    let mut rest = src;
    while let Some(start) = rest.find("{{") {
        let Some(len) = rest[start..].find("}}") else { break };
        let inner = &rest[start + 2..start + len];
        let value = match inner.split_once(':') {
            Some(("key", id)) => Some(key_hint(id)),
            Some(("mod", m)) => Some(platform::modifier_name(m).to_string()),
            Some(("day", "today")) => Some(today.to_string()),
            Some(("day", "tomorrow")) => today.succ_opt().map(|day| day.to_string()),
            _ => match inner {
                "global-capture" => Some(global_capture.to_string()),
                "mcp-command" => Some(mcp_command.to_string()),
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

/// The shell command that registers `flowie mcp` with Claude Code. The browser build has
/// no `agent` module and shows the generic command.
fn mcp_command(db_path: Option<&std::path::Path>) -> String {
    #[cfg(not(target_family = "wasm"))]
    return crate::agent::mcp::Setup::new(db_path).claude_command();
    #[cfg(target_family = "wasm")]
    {
        let _ = db_path;
        "claude mcp add flowie -- flowie mcp".to_string()
    }
}

/// Insert the tutorial at `index` under Home inside `session`, returning its top bullet id.
/// Does not commit an undo step on `session` so callers choose whether seeding or reopening
/// is undoable.
pub fn insert_tutorial(session: &mut DocumentSession, config: &AppConfig, index: usize) -> NodeId {
    let mcp_command = mcp_command(session.db_path.as_deref());
    let text = render(source(), config, &mcp_command);
    let stored: HashMap<&str, String> = IMAGES
        .iter()
        .filter(|(name, _)| text.contains(&format!("[image:{name}]")))
        .filter_map(|(name, bytes)| Some((*name, session.store_image_bytes(bytes).ok()?)))
        .collect();
    let root = flowie_doc::tutorial::insert(&mut session.ws, index, &text, |name| stored.get(name).cloned());
    if !session.saved_searches.iter().any(|s| s == SAVED_SEARCH) {
        session.saved_searches.push(SAVED_SEARCH.to_string());
        session.save_searches_raw();
    }
    session.sync.tutorial_added(root);
    root
}

/// Insert a fresh tutorial at the end of Home and commit it as one undo step.
pub fn append_and_commit_tutorial(session: &mut DocumentSession, config: &AppConfig, cx: &mut gpui::Context<DocumentSession>) -> NodeId {
    let index = session.ws.tree.children(ROOT).len();
    let id = insert_tutorial(session, config, index);
    session.commit_structure(None, None, None, true, true, cx);
    id
}

#[cfg(test)]
mod tests {
    use super::TUTORIALS;
    use crate::config::AppConfig;

    #[test]
    fn tutorials_are_well_formed() {
        for (code, md) in TUTORIALS {
            let items = flowie_doc::tutorial::parse_source(md).items;
            assert_eq!(items.len(), 1, "{code}: one top bullet");
            let names: Vec<&str> = md
                .match_indices("id:")
                .map(|(i, _)| {
                    let rest = &md[i + 3..];
                    let end = rest.find([',', ']']).unwrap_or(rest.len());
                    rest[..end].trim()
                })
                .collect();
            for (i, _) in md.match_indices("(flowie:@") {
                let rest = &md[i + 9..];
                let name = &rest[..rest.find(')').unwrap()];
                assert!(names.contains(&name), "{code}: link to unknown {name}");
            }
            for (i, _) in md.match_indices("image:") {
                let rest = &md[i + 6..];
                let end = rest.find([',', ']']).unwrap_or(rest.len());
                let name = rest[..end].trim();
                assert!(super::IMAGES.iter().any(|(n, _)| *n == name), "{code}: unknown image {name}");
            }
            for (i, _) in md.match_indices("mirror:") {
                let rest = &md[i + 7..];
                let end = rest.find([',', ']']).unwrap_or(rest.len());
                let name = rest[..end].trim();
                assert!(names.contains(&name), "{code}: mirror of unknown {name}");
            }
        }
        assert_eq!(TUTORIALS[0].1.lines().count(), TUTORIALS[1].1.lines().count(), "translations have the same lines");
    }

    #[test]
    fn placeholders_name_real_shortcuts_and_all_get_filled() {
        let ids: std::collections::HashSet<&str> = crate::actions::actions::shortcut_actions().filter_map(|a| a.shortcut_id).collect();
        let cfg = AppConfig::default();
        for (code, md) in TUTORIALS {
            let mut rest = *md;
            while let Some(at) = rest.find("{{key:") {
                let id = &rest[at + 6..at + rest[at..].find("}}").unwrap()];
                assert!(ids.contains(id), "{code}: unknown shortcut id {id:?}");
                rest = &rest[at + 6..];
            }
            let text = super::render(md, &cfg, "claude mcp add flowie -- flowie mcp");
            for leftover in ["{{key:", "{{mod:", "{{global-capture}}", "{{mcp-command}}", "{{day:"] {
                assert!(!text.contains(leftover), "{code}: {leftover} left unfilled");
            }
            assert!(!text.contains("Mac") && !text.contains("/Applications"), "{code}: macOS-only wording");
        }
    }

    #[test]
    fn live_tutorial_days_do_not_expand_the_template_lesson() {
        let today = chrono::NaiveDate::from_ymd_opt(2028, 2, 28).unwrap();
        for (code, md) in TUTORIALS {
            let text = super::render_at(md, &|id| id.to_string(), "capture", "", today);
            assert_eq!(text.matches("2028-02-28").count(), 2, "{code}: coffee task and meeting");
            assert!(text.contains("2028-02-29  [id:task]"), "{code}: project deadline");
            assert!(text.contains("{{query is:todo is:open}}"), "{code}: live query");
            assert!(text.contains("`{{today}}`"), "{code}: literal date reference");
            assert!(text.contains("`{{tomorrow}}`"), "{code}: literal next day");
            assert!(text.lines().any(|line| line.contains("{{date}}") && line.ends_with("{{tomorrow}}")), "{code}: template");
        }
    }

    #[test]
    fn render_fills_keys_from_overrides() {
        let mut cfg = AppConfig::default();
        cfg.set_shortcut_override("jump", vec!["f9".to_string()]);
        assert_eq!(super::render("Press {{key:jump}}.", &cfg, ""), "Press F9.");
        assert_eq!(super::render("{{collapsed}} stays", &cfg, ""), "{{collapsed}} stays");
    }

    #[test]
    fn rendered_and_inserted_tutorials_preserve_template_date_variables() {
        let cfg = AppConfig::default();
        for (code, md) in TUTORIALS {
            let rendered = super::render(md, &cfg, "claude mcp add flowie -- flowie mcp");
            let mut ws = flowie_doc::Workspace::new(flowie_core::Tree::new());
            let root = flowie_doc::tutorial::insert(&mut ws, 0, &rendered, |name| (name == "icon").then(|| "icon.png".to_string()));
            let mut all = vec![root];
            all.extend(ws.tree.descendants(root));
            let combined: String = all.iter().map(|&id| ws.tree.node(id).text.as_str()).collect::<Vec<_>>().join("\n");

            for var in ["{{date}}", "{{time}}", "{{datetime}}", "{{tomorrow}}", "{{weekday}}"] {
                assert!(combined.contains(var), "{code}: tutorial lost template variable {var}");
            }
            for directive in ["[collapsed]", "[kind:", "[star]", "[id:", "[mirror:", "[image:", "(flowie:@"] {
                assert!(!combined.contains(directive), "{code}: tutorial left directive {directive} unstripped");
            }
            assert!(ws.tree.is_starred(root), "{code}: tutorial root should be starred");
            assert!(all.iter().any(|&id| ws.tree.node(id).mirror != flowie_core::ROOT), "{code}: expected mirror bullet");
            assert!(all.iter().any(|&id| ws.tree.node(id).kind == flowie_core::BlockKind::Image), "{code}: expected image bullet");
        }
    }
}
