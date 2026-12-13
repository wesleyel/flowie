//! OPML 2.0 outline parsing and serialization, including Workflowy inline HTML and pluggable
//! XML extension namespaces.

use std::fmt::Display;

use crate::{BlockKind, Item};

/// Custom XML namespace configuration for preserving node identity, transclusion/mirror targets,
/// block kinds, and fold state in OPML 2.0 documents.
#[derive(Clone, Copy)]
pub struct OpmlNamespace<'a, Id> {
    /// XML namespace prefix written on `<opml>` (for example, `"outline"` or `"flowie"`).
    pub prefix: &'a str,
    /// XML namespace URI matched when reading and declared when writing.
    pub uri: &'a str,
    /// Optional legacy unprefixed attribute name for [`BlockKind`] (for example, `"_flowieKind"`).
    pub legacy_kind_attr: Option<&'a str>,
    /// Parse a serialized node ID attribute into `Id`.
    pub parse_id: fn(&str) -> Option<Id>,
}

fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\n' => out.push_str("&#10;"),
            '\t' => out.push_str("&#9;"),
            '\r' => out.push_str("&#13;"),
            '\0'..='\u{1f}' | '\u{fffe}' | '\u{ffff}' => out.push('\u{fffd}'),
            _ => out.push(c),
        }
    }
    out
}

/// Serialize `items` as standard OPML 2.0 XML (`_note` and `_complete` attributes, no custom XML
/// namespace).
///
/// Use [`to_opml_with_namespace`] to emit application-specific identity, mirror, fold, and block
/// kind extension attributes.
pub fn to_opml<Id: Display>(title: &str, items: &[Item<Id>]) -> String {
    to_opml_with_namespace(title, items, None)
}

/// Serialize `items` as OPML 2.0 XML, optionally emitting attributes under a custom
/// [`OpmlNamespace`].
pub fn to_opml_with_namespace<Id: Display>(title: &str, items: &[Item<Id>], ns: Option<&OpmlNamespace<'_, Id>>) -> String {
    fn walk<Id: Display>(it: &Item<Id>, depth: usize, ns: Option<&OpmlNamespace<'_, Id>>, out: &mut String) {
        let pad = "  ".repeat(depth + 2);
        out.push_str(&format!("{pad}<outline text=\"{}\"", xml_escape(&it.text)));
        if let Some(ns) = ns {
            let p = ns.prefix;
            if let Some(id) = &it.id {
                out.push_str(&format!(" {p}:id=\"{id}\""));
            }
            if let Some(source) = &it.mirror_of {
                out.push_str(&format!(" {p}:mirrorOf=\"{source}\""));
            } else if let Some(source) = &it.tags.mirror {
                // A mirror that arrived as Markdown `[mirror:…]` keeps its target here too.
                out.push_str(&format!(" {p}:mirrorOf=\"{source}\""));
            }
            if !it.note.is_empty() {
                out.push_str(&format!(" {p}:note=\"{}\"", xml_escape(&it.note)));
            }
            if it.completed {
                out.push_str(&format!(" {p}:complete=\"true\""));
            }
            if it.collapsed {
                out.push_str(&format!(" {p}:collapsed=\"true\""));
            }
            if it.kind != BlockKind::Bullet {
                out.push_str(&format!(" {p}:kind=\"{}\"", it.kind.name()));
            }
        } else {
            if !it.note.is_empty() {
                out.push_str(&format!(" _note=\"{}\"", xml_escape(&it.note)));
            }
            if it.completed {
                out.push_str(" _complete=\"true\"");
            }
        }
        if it.children.is_empty() {
            out.push_str("/>\n");
        } else {
            out.push_str(">\n");
            for k in &it.children {
                walk(k, depth + 1, ns, out);
            }
            out.push_str(&format!("{pad}</outline>\n"));
        }
    }

    let mut out = match ns {
        Some(ns) => {
            format!("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<opml version=\"2.0\" xmlns:{}=\"{}\">\n  <head>\n", ns.prefix, ns.uri)
        }
        None => "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<opml version=\"2.0\">\n  <head>\n".to_string(),
    };
    out.push_str(&format!("    <title>{}</title>\n  </head>\n  <body>\n", xml_escape(title)));
    for it in items {
        walk(it, 0, ns, &mut out);
    }
    out.push_str("  </body>\n</opml>\n");
    out
}

fn xml_unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(pos) = rest.find('&') {
        out.push_str(&rest[..pos]);
        rest = &rest[pos..];
        let Some(end) = rest.find(';').filter(|e| *e < 12) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let ent = &rest[1..end];
        let ch = match ent {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some(' '),
            _ if ent.starts_with("#x") || ent.starts_with("#X") => u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32),
            _ if ent.starts_with('#') => ent[1..].parse().ok().and_then(char::from_u32),
            _ => None,
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

fn parse_attrs(tag: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = tag;
    while let Some(eq) = rest.find('=') {
        let name = rest[..eq].trim().rsplit(|c: char| c.is_whitespace()).next().unwrap_or("").to_string();
        let after = rest[eq + 1..].trim_start();
        let Some(q) = after.chars().next().filter(|c| *c == '"' || *c == '\'') else { break };
        let body = &after[1..];
        let Some(close) = body.find(q) else { break };
        out.push((name, xml_unescape(&body[..close])));
        rest = &body[close + 1..];
    }
    out
}

/// Workflowy embeds light inline HTML inside OPML attributes; convert it to Markdown syntax.
fn html_to_markup(s: &str) -> String {
    let mut out = String::new();
    let mut rest = s;
    let mut link_stack: Vec<String> = Vec::new();
    while let Some(lt) = rest.find('<') {
        out.push_str(&rest[..lt]);
        let Some(gt) = rest[lt..].find('>') else {
            out.push_str(&rest[lt..]);
            rest = "";
            break;
        };
        let tag = &rest[lt + 1..lt + gt];
        let lower = tag.to_ascii_lowercase();
        let name = lower.trim_start_matches('/').split_whitespace().next().unwrap_or("").to_string();
        let closing = lower.starts_with('/');
        match name.as_str() {
            "b" | "strong" => out.push_str("**"),
            "i" | "em" => out.push('*'),
            "s" | "strike" | "del" => out.push_str("~~"),
            "code" => out.push('`'),
            "mark" => out.push_str("=="),
            "a" if !closing => {
                let href = parse_attrs(tag).into_iter().find(|(k, _)| k == "href").map(|(_, v)| v).unwrap_or_default();
                out.push('[');
                link_stack.push(href);
            }
            "a" => {
                let href = link_stack.pop().unwrap_or_default();
                out.push_str(&format!("]({href})"));
            }
            "br" => out.push(' '),
            "span" | "u" | "font" => {}
            _ => out.push_str(&rest[lt..lt + gt + 1]),
        }
        rest = &rest[lt + gt + 1..];
    }
    out.push_str(rest);
    out
}

/// Parse standard OPML XML (including Workflowy inline HTML, `_note`, and `_complete`) into a tree
/// of [`Item`]s.
pub fn parse_opml<Id>(xml: &str) -> Vec<Item<Id>> {
    parse_opml_with_namespace(xml, None)
}

/// Parse OPML XML into a tree of [`Item`]s, reading optional identity, mirror, fold, note,
/// completion, and block kind attributes from `ns` when declared on the document.
pub fn parse_opml_with_namespace<Id>(xml: &str, ns: Option<&OpmlNamespace<'_, Id>>) -> Vec<Item<Id>> {
    fn children<Id>(parent: roxmltree::Node<'_, '_>, ns: Option<&OpmlNamespace<'_, Id>>) -> Vec<Item<Id>> {
        parent
            .children()
            .filter(|node| node.has_tag_name("outline") && node.tag_name().namespace().is_none())
            .map(|node| {
                let extension = |name: &str| ns.and_then(|ns| node.attribute((ns.uri, name)));
                let identity = |name: &str| ns.and_then(|ns| node.attribute((ns.uri, name)).and_then(ns.parse_id));
                let has_ns = ns.is_some_and(|ns| node.namespaces().any(|n| n.uri() == ns.uri));
                let raw = node.attribute("text").unwrap_or_default();
                let text = if has_ns { raw.to_owned() } else { html_to_markup(raw).replace('\n', " ") };
                let legacy_kind = ns.and_then(|ns| ns.legacy_kind_attr).and_then(|attr| node.attribute(attr));
                Item {
                    text,
                    id: identity("id"),
                    mirror_of: identity("mirrorOf"),
                    note: extension("note")
                        .map(str::to_owned)
                        .unwrap_or_else(|| html_to_markup(node.attribute("_note").unwrap_or_default())),
                    kind: extension("kind").or(legacy_kind).and_then(BlockKind::from_name).unwrap_or_default(),
                    completed: extension("complete").or_else(|| node.attribute("_complete")) == Some("true"),
                    collapsed: extension("collapsed") == Some("true"),
                    children: children(node, ns),
                    ..Item::default()
                }
            })
            .collect()
    }
    let Ok(document) = roxmltree::Document::parse(xml.trim_start()) else { return Vec::new() };
    let root = document.root_element();
    if root.tag_name().name() == "opml" {
        if let Some(body) = root.children().find(|node| node.has_tag_name("body") && node.tag_name().namespace().is_none()) {
            return children(body, ns);
        }
    }
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_markdown_mirror_keeps_its_target_in_opml() {
        let items: Vec<Item<String>> = crate::parse_text("- 镜像某条  [mirror:abc123]\n");
        let xml = to_opml_with_namespace(
            "Outline",
            &items,
            Some(&OpmlNamespace {
                prefix: "flowie",
                uri: "https://example.invalid/ns",
                legacy_kind_attr: None,
                parse_id: |s| Some(s.to_string()),
            }),
        );
        assert!(xml.contains("flowie:mirrorOf=\"abc123\""), "{xml}");
        let parsed: Vec<Item<String>> = parse_opml_with_namespace(
            &xml,
            Some(&OpmlNamespace {
                prefix: "flowie",
                uri: "https://example.invalid/ns",
                legacy_kind_attr: None,
                parse_id: |s| Some(s.to_string()),
            }),
        );
        assert_eq!(parsed[0].mirror_of.as_deref(), Some("abc123"));
    }

    #[test]
    fn standard_opml_and_workflowy_html_round_trip() {
        let mut root = Item::<String>::new("Project & <Plan>");
        root.note = "Line 1\nLine 2".into();
        let mut child = Item::new("Done item");
        child.completed = true;
        root.children.push(child);

        let xml = to_opml("Outline", std::slice::from_ref(&root));
        assert_eq!(parse_opml::<String>(&xml), vec![root]);

        let wf = r#"<opml><body><outline text="&lt;b&gt;Bold&lt;/b&gt; and &lt;a href=&quot;https://flowie.org&quot;&gt;link&lt;/a&gt;" _complete="true"><outline text="kid"/></outline></body></opml>"#;
        let items: Vec<Item> = parse_opml(wf);
        assert_eq!(items[0].text, "**Bold** and [link](https://flowie.org)");
        assert!(items[0].completed);
        assert_eq!(items[0].children[0].text, "kid");
    }
}
