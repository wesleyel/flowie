//! Inline capsules (links, tags, mentions, dates, highlights, code, math) found in a bullet's
//! raw text, plus an image bullet's caption, and the fields and actions the capsule panel offers
//! for each.

use std::ops::Range;

use flowie_core::{markup, NodeId};

use crate::state::Target;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CapsuleKind {
    InternalLink {
        target: NodeId,
        label: String,
    },
    ExternalLink {
        url: String,
        label: String,
        bare: bool,
    },
    Tag(String),
    Mention(String),
    Date(String),
    Highlight(String),
    Code(String),
    Math {
        source: String,
        display: bool,
    },
    /// An image bullet; its caption is the bullet's whole text.
    Image {
        caption: String,
    },
}

impl CapsuleKind {
    /// Highlights and inline code are ordinary text with a look: clicking, Return and F2 edit
    /// them in place instead of opening the capsule panel.
    pub fn is_styled_text(&self) -> bool {
        matches!(self, CapsuleKind::Highlight(_) | CapsuleKind::Code(_))
    }

    pub fn is_navigable(&self) -> bool {
        !matches!(self, Self::Highlight(_) | Self::Code(_) | Self::Math { .. } | Self::Image { .. })
    }

    pub fn plain_text(&self) -> &str {
        match self {
            Self::InternalLink { label, .. } | Self::ExternalLink { label, .. } => label,
            Self::Tag(s) | Self::Mention(s) | Self::Date(s) | Self::Highlight(s) | Self::Code(s) => s,
            Self::Math { source, .. } => source,
            Self::Image { caption } => caption,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CapsuleSpan {
    pub target: Target,
    pub raw_range: Range<usize>,
    pub kind: CapsuleKind,
}

impl CapsuleSpan {
    pub fn is_navigable(&self) -> bool {
        self.kind.is_navigable()
    }

    pub fn plain_text(&self) -> &str {
        self.kind.plain_text()
    }

    pub fn is_link(&self) -> bool {
        matches!(self.kind, CapsuleKind::InternalLink { .. } | CapsuleKind::ExternalLink { .. })
    }
}

/// Locate the inline capsule containing `raw_ix` (byte offset strictly inside `[start, end)`).
pub fn capsule_at_raw(raw: &str, target: Target, raw_ix: usize, code_block: bool, journal_title: bool) -> Option<CapsuleSpan> {
    if code_block || raw_ix >= raw.len() {
        return None;
    }
    let parsed = markup::parse_markup(raw);
    for sp in &parsed.spans {
        if !sp.range.contains(&raw_ix) {
            continue;
        }
        match &sp.kind {
            markup::SpanKind::Link { label, internal } => {
                let url = parsed.runs.iter().find_map(|r| match &r.kind {
                    markup::Kind::Link { url } if r.range == *label => Some(url.clone()),
                    _ => None,
                })?;
                let kind = if *internal {
                    let id = url.strip_prefix("flowie:").and_then(|s| s.parse::<NodeId>().ok())?;
                    CapsuleKind::InternalLink { target: id, label: raw[label.clone()].to_string() }
                } else {
                    CapsuleKind::ExternalLink { url, label: raw[label.clone()].to_string(), bare: false }
                };
                return Some(CapsuleSpan { target, raw_range: sp.range.clone(), kind });
            }
            markup::SpanKind::Code => {
                let inner = sp.open.end..sp.close.as_ref().map_or(sp.range.end, |c| c.start);
                return Some(CapsuleSpan { target, raw_range: sp.range.clone(), kind: CapsuleKind::Code(raw[inner].to_string()) });
            }
            markup::SpanKind::Math { source, display } => {
                let inner = &raw[source.clone()];
                if !inner.trim().is_empty() {
                    return Some(CapsuleSpan {
                        target,
                        raw_range: sp.range.clone(),
                        kind: CapsuleKind::Math { source: inner.to_string(), display: *display },
                    });
                }
            }
            _ => {}
        }
    }
    for run in &parsed.runs {
        if !run.range.contains(&raw_ix) {
            continue;
        }
        match &run.kind {
            markup::Kind::Link { url } => {
                return Some(CapsuleSpan {
                    target,
                    raw_range: run.range.clone(),
                    kind: CapsuleKind::ExternalLink { url: url.clone(), label: raw[run.range.clone()].to_string(), bare: true },
                });
            }
            markup::Kind::Tag => {
                return Some(CapsuleSpan {
                    target,
                    raw_range: run.range.clone(),
                    kind: CapsuleKind::Tag(raw[run.range.clone()].to_string()),
                });
            }
            markup::Kind::Mention => {
                return Some(CapsuleSpan {
                    target,
                    raw_range: run.range.clone(),
                    kind: CapsuleKind::Mention(raw[run.range.clone()].to_string()),
                });
            }
            markup::Kind::Date if !journal_title => {
                return Some(CapsuleSpan {
                    target,
                    raw_range: run.range.clone(),
                    kind: CapsuleKind::Date(raw[run.range.clone()].to_string()),
                });
            }
            _ => {}
        }
    }
    for sp in &parsed.spans {
        if !sp.range.contains(&raw_ix) {
            continue;
        }
        if sp.kind == markup::SpanKind::Style && raw.get(sp.open.clone()) == Some("==") {
            if let Some(close) = sp.close.as_ref() {
                let inner = sp.open.end..close.start;
                return Some(CapsuleSpan { target, raw_range: sp.range.clone(), kind: CapsuleKind::Highlight(raw[inner].to_string()) });
            }
        }
    }
    None
}

pub fn sanitize_alias_label(raw: &str) -> String {
    raw.replace(['[', ']'], "").replace(['\n', '\r'], " ").trim().to_string()
}

pub fn format_alias_replacement(kind: &CapsuleKind, new_label: &str, fallback_title: Option<&str>) -> Option<String> {
    format_alias_replacement_for_target(kind, new_label, None, fallback_title)
}

pub fn format_alias_replacement_for_target(
    kind: &CapsuleKind,
    new_label: &str,
    new_target: Option<NodeId>,
    fallback_title: Option<&str>,
) -> Option<String> {
    let clean = sanitize_alias_label(new_label);
    match kind {
        CapsuleKind::InternalLink { target, .. } => {
            let target = new_target.unwrap_or(*target);
            let label = if clean.is_empty() {
                fallback_title.map(markup::default_link_label).filter(|s| !s.is_empty()).unwrap_or_else(|| target.to_string())
            } else {
                clean
            };
            Some(format!("[{label}](flowie:{target})"))
        }
        CapsuleKind::ExternalLink { url, .. } => {
            let label = if clean.is_empty() { sanitize_alias_label(url) } else { clean };
            Some(format!("[{label}]({url})"))
        }
        _ => None,
    }
}

/// An editable field of the capsule panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CapsuleField {
    /// A link's display text.
    Label,
    /// An internal link's target page search.
    Target,
    Url,
    /// A `#tag` (hierarchical `#parent/child` supported), sigil included.
    Tag,
    /// An `@mention`, sigil included.
    Mention,
    Date,
    /// Highlighted text (`==...==`), without markers.
    Highlight,
    /// Inline code's content, without the backticks.
    Code,
    /// LaTeX formula source, without `$` or `$$` delimiters.
    Formula,
    Caption,
}

/// A secondary action of the capsule panel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CapsuleAction {
    /// Navigate to the linked page / open URL / open journal day.
    Open,
    /// Search the outline for related bullets.
    FindRelated,
    CopyUrl,
    /// The capsule's markup as written (a link, code with its backticks).
    CopyRaw,
    CopyPlain,
    /// Keep a link's display text, drop the link.
    Unlink,
    /// Keep highlighted text, drop `==` markers.
    RemoveHighlight,
    /// Keep inline code's content, drop the backticks.
    Unwrap,
    Today,
    ReplaceImage,
    CopyImage,
    SaveImage,
    /// The image bullet's own menu.
    More,
}

/// Why the panel's values cannot be written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CapsuleError {
    InvalidUrl,
    InvalidTag,
    InvalidMention,
    InvalidDate,
    TargetNotFound,
    /// Inline code cannot hold a backtick.
    Backtick,
    /// A formula cannot be empty.
    EmptyFormula,
    /// Formula content would break its `$…$` or `$$…$$` delimiters.
    InvalidFormulaDelimiter {
        display: bool,
    },
}

/// What committing the panel does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CapsuleWrite {
    /// Replace the capsule's raw range with this markup.
    Replace(String),
    /// Rename a tag throughout the outline.
    RenameTag { old: String, new: String },
}

impl CapsuleKind {
    /// The panel's fields, in order, with their current values.
    pub fn fields(&self) -> Vec<(CapsuleField, String)> {
        match self {
            Self::InternalLink { label, .. } => vec![(CapsuleField::Label, label.clone()), (CapsuleField::Target, String::new())],
            Self::ExternalLink { url, label, bare: false } => {
                vec![(CapsuleField::Label, label.clone()), (CapsuleField::Url, url.clone())]
            }
            Self::ExternalLink { url, bare: true, .. } => vec![(CapsuleField::Label, String::new()), (CapsuleField::Url, url.clone())],
            Self::Tag(tag) => vec![(CapsuleField::Tag, tag.clone())],
            Self::Mention(mention) => vec![(CapsuleField::Mention, mention.clone())],
            Self::Date(date) => vec![(CapsuleField::Date, date.clone())],
            Self::Highlight(text) => vec![(CapsuleField::Highlight, text.clone())],
            Self::Code(code) => vec![(CapsuleField::Code, code.clone())],
            Self::Math { source, .. } => vec![(CapsuleField::Formula, source.clone())],
            Self::Image { caption } => vec![(CapsuleField::Caption, caption.clone())],
        }
    }

    /// The panel's secondary actions, in order.
    pub fn actions(&self) -> Vec<CapsuleAction> {
        use CapsuleAction::*;
        match self {
            Self::InternalLink { .. } => vec![Open, Unlink, CopyRaw],
            Self::ExternalLink { bare: false, .. } => vec![Open, Unlink, CopyUrl, CopyRaw],
            Self::ExternalLink { bare: true, .. } => vec![Open, CopyUrl],
            Self::Tag(_) | Self::Mention(_) => vec![FindRelated, CopyPlain],
            Self::Date(_) => vec![Today, Open, FindRelated, CopyPlain],
            Self::Highlight(_) => vec![RemoveHighlight, FindRelated, CopyPlain],
            Self::Code(_) | Self::Math { .. } => vec![Unwrap, CopyPlain, CopyRaw],
            Self::Image { .. } => vec![ReplaceImage, CopyImage, SaveImage, More],
        }
    }

    /// The markup that replaces the capsule for an action that rewrites it in place.
    pub fn action_replacement(&self, action: CapsuleAction) -> Option<String> {
        match (self, action) {
            (Self::InternalLink { label, .. } | Self::ExternalLink { label, bare: false, .. }, CapsuleAction::Unlink) => {
                Some(label.clone())
            }
            (Self::Highlight(text), CapsuleAction::RemoveHighlight) => Some(text.clone()),
            (Self::Code(code), CapsuleAction::Unwrap) => Some(code.clone()),
            (Self::Math { source, .. }, CapsuleAction::Unwrap) => Some(source.clone()),
            _ => None,
        }
    }

    /// What committing `values` (as edited from [`Self::fields`]) writes. `target_title` is
    /// an internal link's target title, the label an emptied one falls back to.
    pub fn apply(&self, values: &[(CapsuleField, String)], target_title: Option<&str>) -> Result<CapsuleWrite, CapsuleError> {
        self.apply_with_target(values, None, target_title)
    }

    /// Like [`Self::apply`], optionally retargeting an internal link to `new_target`.
    pub fn apply_with_target(
        &self,
        values: &[(CapsuleField, String)],
        new_target: Option<NodeId>,
        target_title: Option<&str>,
    ) -> Result<CapsuleWrite, CapsuleError> {
        let value = |field: CapsuleField| values.iter().find(|(f, _)| *f == field).map(|(_, v)| v.as_str());
        match self {
            Self::InternalLink { .. } => {
                let label = value(CapsuleField::Label).unwrap_or_default();
                Ok(CapsuleWrite::Replace(format_alias_replacement_for_target(self, label, new_target, target_title).unwrap_or_default()))
            }
            Self::ExternalLink { url, .. } => {
                let url = normalize_url(value(CapsuleField::Url).unwrap_or(url))?;
                let label = sanitize_alias_label(value(CapsuleField::Label).unwrap_or_default());
                let bare_ok = url.starts_with("http://") || url.starts_with("https://");
                Ok(CapsuleWrite::Replace(if label.is_empty() && bare_ok {
                    url
                } else if label.is_empty() {
                    format!("[{}]({url})", sanitize_alias_label(&url))
                } else {
                    format!("[{label}]({url})")
                }))
            }
            Self::Tag(old) => {
                let entered = value(CapsuleField::Tag).unwrap_or(old).trim();
                let body = entered.strip_prefix(['#', '@']).unwrap_or(entered);
                if !markup::is_valid_tag_body(body) {
                    return Err(CapsuleError::InvalidTag);
                }
                Ok(CapsuleWrite::RenameTag { old: old.clone(), new: format!("#{body}") })
            }
            Self::Mention(old) => {
                let entered = value(CapsuleField::Mention).unwrap_or(old).trim();
                let body = entered.strip_prefix(['@', '#']).unwrap_or(entered);
                if body.contains('/') || !markup::is_valid_tag_body(body) {
                    return Err(CapsuleError::InvalidMention);
                }
                Ok(CapsuleWrite::Replace(format!("@{body}")))
            }
            Self::Date(date) => {
                let entered = value(CapsuleField::Date).unwrap_or(date).trim();
                if !flowie_core::journal::is_date(entered) {
                    return Err(CapsuleError::InvalidDate);
                }
                Ok(CapsuleWrite::Replace(entered.to_string()))
            }
            Self::Highlight(text) => {
                let clean = value(CapsuleField::Highlight).unwrap_or(text).replace(['\n', '\r'], " ").replace("==", "");
                let trimmed = clean.trim();
                Ok(CapsuleWrite::Replace(if trimmed.is_empty() { String::new() } else { format!("=={trimmed}==") }))
            }
            Self::Code(code) => {
                let entered = value(CapsuleField::Code).unwrap_or(code).replace(['\n', '\r'], " ");
                if entered.contains('`') {
                    return Err(CapsuleError::Backtick);
                }
                Ok(CapsuleWrite::Replace(if entered.is_empty() { entered } else { format!("`{entered}`") }))
            }
            Self::Math { source, display } => {
                let entered = value(CapsuleField::Formula).unwrap_or(source);
                let (_, wrapped) = normalize_math_formula(entered, *display)?;
                Ok(CapsuleWrite::Replace(wrapped))
            }
            Self::Image { caption } => {
                Ok(CapsuleWrite::Replace(value(CapsuleField::Caption).unwrap_or(caption).replace(['\n', '\r'], " ")))
            }
        }
    }
}

/// Normalize, validate, and wrap `entered` in `$...$` or `$$...$$`, returning `(trimmed, wrapped)`.
pub fn normalize_math_formula(entered: &str, display: bool) -> Result<(String, String), CapsuleError> {
    let normalized =
        if display { entered.replace("\r\n", "\n").replace('\r', "\n") } else { entered.replace("\r\n", " ").replace(['\n', '\r'], " ") };
    let trimmed = normalized.trim();
    if trimmed.is_empty() {
        return Err(CapsuleError::EmptyFormula);
    }
    let candidate = if display { format!("$${trimmed}$$") } else { format!("${trimmed}$") };
    if !is_single_math_span(&candidate, display) {
        return Err(CapsuleError::InvalidFormulaDelimiter { display });
    }
    Ok((trimmed.to_string(), candidate))
}

fn is_single_math_span(candidate: &str, display: bool) -> bool {
    let parsed = markup::parse_markup(candidate);
    parsed.spans.len() == 1
        && parsed.spans[0].range == (0..candidate.len())
        && matches!(parsed.spans[0].kind, markup::SpanKind::Math { display: d, .. } if d == display)
}

/// A URL as a link writes it: trimmed, `https://` added to a bare host, and parentheses
/// escaped so they cannot end the link early.
fn normalize_url(raw: &str) -> Result<String, CapsuleError> {
    let url = raw.trim();
    if url.is_empty() || url.chars().any(char::is_whitespace) {
        return Err(CapsuleError::InvalidUrl);
    }
    let has_scheme = url.contains("://") || ["mailto:", "tel:", "flowie:"].iter().any(|s| url.starts_with(s));
    let url = if has_scheme {
        url.to_string()
    } else if url.contains('.') && !url.starts_with('.') {
        format!("https://{url}")
    } else {
        return Err(CapsuleError::InvalidUrl);
    };
    Ok(url.replace('(', "%28").replace(')', "%29"))
}

#[cfg(test)]
mod panel_tests {
    use super::*;

    fn apply(kind: &CapsuleKind, values: &[(CapsuleField, &str)]) -> Result<CapsuleWrite, CapsuleError> {
        let owned: Vec<_> = values.iter().map(|(f, v)| (*f, v.to_string())).collect();
        kind.apply(&owned, Some("Target page"))
    }

    #[test]
    fn links_write_label_and_url() {
        let link = CapsuleKind::ExternalLink { url: "https://a.com".into(), label: "A".into(), bare: false };
        assert_eq!(
            apply(&link, &[(CapsuleField::Label, "Docs"), (CapsuleField::Url, "example.com/x(1)")]),
            Ok(CapsuleWrite::Replace("[Docs](https://example.com/x%281%29)".into()))
        );
        assert_eq!(
            apply(&link, &[(CapsuleField::Label, ""), (CapsuleField::Url, "https://b.com")]),
            Ok(CapsuleWrite::Replace("https://b.com".into()))
        );
        assert_eq!(
            apply(&link, &[(CapsuleField::Label, ""), (CapsuleField::Url, "mailto:x@y.z")]),
            Ok(CapsuleWrite::Replace("[mailto:x@y.z](mailto:x@y.z)".into()))
        );
        assert_eq!(apply(&link, &[(CapsuleField::Url, "not a url")]), Err(CapsuleError::InvalidUrl));
        assert_eq!(apply(&link, &[(CapsuleField::Url, "nodot")]), Err(CapsuleError::InvalidUrl));

        let bare = CapsuleKind::ExternalLink { url: "https://a.com".into(), label: "https://a.com".into(), bare: true };
        assert_eq!(bare.fields()[0], (CapsuleField::Label, String::new()));
        assert_eq!(
            apply(&bare, &[(CapsuleField::Label, "A"), (CapsuleField::Url, "https://a.com")]),
            Ok(CapsuleWrite::Replace("[A](https://a.com)".into()))
        );

        let id = NodeId(7);
        let internal = CapsuleKind::InternalLink { target: id, label: "Old".into() };
        assert_eq!(apply(&internal, &[(CapsuleField::Label, "")]), Ok(CapsuleWrite::Replace(format!("[Target page](flowie:{id})"))));
        assert_eq!(internal.action_replacement(CapsuleAction::Unlink).as_deref(), Some("Old"));
        assert!(!internal.actions().contains(&CapsuleAction::CopyUrl));
    }

    #[test]
    fn tags_rename_with_their_sigil() {
        let tag = CapsuleKind::Tag("#work".into());
        assert_eq!(apply(&tag, &[(CapsuleField::Tag, "job")]), Ok(CapsuleWrite::RenameTag { old: "#work".into(), new: "#job".into() }));
        assert_eq!(apply(&tag, &[(CapsuleField::Tag, "@job")]), Ok(CapsuleWrite::RenameTag { old: "#work".into(), new: "#job".into() }));
        assert_eq!(apply(&tag, &[(CapsuleField::Tag, "two words")]), Err(CapsuleError::InvalidTag));
        assert_eq!(apply(&tag, &[(CapsuleField::Tag, "#")]), Err(CapsuleError::InvalidTag));
        assert_eq!(apply(&tag, &[(CapsuleField::Tag, "#work/")]), Err(CapsuleError::InvalidTag));
        assert_eq!(apply(&tag, &[(CapsuleField::Tag, "#/work")]), Err(CapsuleError::InvalidTag));
        assert_eq!(apply(&tag, &[(CapsuleField::Tag, "#work//sub")]), Err(CapsuleError::InvalidTag));
        assert_eq!(
            apply(&tag, &[(CapsuleField::Tag, "#父/子")]),
            Ok(CapsuleWrite::RenameTag { old: "#work".into(), new: "#父/子".into() })
        );
    }

    #[test]
    fn dates_code_and_captions() {
        let date = CapsuleKind::Date("2026-12-10".into());
        assert_eq!(apply(&date, &[(CapsuleField::Date, " 2024-02-29 ")]), Ok(CapsuleWrite::Replace("2024-02-29".into())));
        assert_eq!(apply(&date, &[(CapsuleField::Date, "2025-02-29")]), Err(CapsuleError::InvalidDate));

        let code = CapsuleKind::Code("x + 1".into());
        assert_eq!(apply(&code, &[(CapsuleField::Code, "y")]), Ok(CapsuleWrite::Replace("`y`".into())));
        assert_eq!(apply(&code, &[(CapsuleField::Code, "")]), Ok(CapsuleWrite::Replace(String::new())));
        assert_eq!(apply(&code, &[(CapsuleField::Code, "a`b")]), Err(CapsuleError::Backtick));
        assert_eq!(code.action_replacement(CapsuleAction::Unwrap).as_deref(), Some("x + 1"));

        let mention = CapsuleKind::Mention("@sam".into());
        assert_eq!(apply(&mention, &[(CapsuleField::Mention, "alex")]), Ok(CapsuleWrite::Replace("@alex".into())));
        assert_eq!(apply(&mention, &[(CapsuleField::Mention, "@李明")]), Ok(CapsuleWrite::Replace("@李明".into())));
        assert_eq!(apply(&mention, &[(CapsuleField::Mention, "a/b")]), Err(CapsuleError::InvalidMention));
        assert_eq!(apply(&mention, &[(CapsuleField::Mention, "two words")]), Err(CapsuleError::InvalidMention));

        let hl = CapsuleKind::Highlight("important".into());
        assert_eq!(apply(&hl, &[(CapsuleField::Highlight, "urgent")]), Ok(CapsuleWrite::Replace("==urgent==".into())));
        assert_eq!(apply(&hl, &[(CapsuleField::Highlight, "  ")]), Ok(CapsuleWrite::Replace(String::new())));
        assert_eq!(hl.action_replacement(CapsuleAction::RemoveHighlight).as_deref(), Some("important"));

        let new_id = NodeId(99);
        let internal = CapsuleKind::InternalLink { target: NodeId(7), label: "Old".into() };
        assert_eq!(
            internal.apply_with_target(&[(CapsuleField::Label, "New".into())], Some(new_id), Some("Target page")),
            Ok(CapsuleWrite::Replace(format!("[New](flowie:{new_id})")))
        );

        let raw = "see ==重点 2026-12-20== and @sam";
        let hl_ix = raw.find("重点").unwrap();
        let date_ix = raw.find("2026-12-20").unwrap();
        let mention_ix = raw.find("@sam").unwrap();
        assert_eq!(
            capsule_at_raw(raw, Target::Text(NodeId(1)), hl_ix, false, false).unwrap().kind,
            CapsuleKind::Highlight("重点 2026-12-20".into())
        );
        assert_eq!(
            capsule_at_raw(raw, Target::Text(NodeId(1)), date_ix, false, false).unwrap().kind,
            CapsuleKind::Date("2026-12-20".into())
        );
        assert_eq!(
            capsule_at_raw(raw, Target::Text(NodeId(1)), mention_ix, false, false).unwrap().kind,
            CapsuleKind::Mention("@sam".into())
        );

        let image = CapsuleKind::Image { caption: "old".into() };
        assert_eq!(apply(&image, &[(CapsuleField::Caption, "a\nb")]), Ok(CapsuleWrite::Replace("a b".into())));
        assert!(!image.is_navigable());
    }

    #[test]
    fn math_capsules_preserve_delimiters_and_reject_delimiter_conflicts() {
        let inline = CapsuleKind::Math { source: "x^2".into(), display: false };
        assert!(!inline.is_navigable());
        assert_eq!(inline.plain_text(), "x^2");
        assert_eq!(inline.fields(), vec![(CapsuleField::Formula, "x^2".into())]);
        assert_eq!(inline.action_replacement(CapsuleAction::Unwrap).as_deref(), Some("x^2"));
        assert_eq!(apply(&inline, &[(CapsuleField::Formula, "  \\frac{a}{b}  ")]), Ok(CapsuleWrite::Replace("$\\frac{a}{b}$".into())));
        assert_eq!(apply(&inline, &[(CapsuleField::Formula, "a + \\$1")]), Ok(CapsuleWrite::Replace("$a + \\$1$".into())));
        assert_eq!(apply(&inline, &[(CapsuleField::Formula, "x\\\\")]), Ok(CapsuleWrite::Replace("$x\\\\$".into())));
        assert_eq!(apply(&inline, &[(CapsuleField::Formula, "   ")]), Err(CapsuleError::EmptyFormula));
        assert_eq!(apply(&inline, &[(CapsuleField::Formula, "a + $b")]), Err(CapsuleError::InvalidFormulaDelimiter { display: false }));
        assert_eq!(apply(&inline, &[(CapsuleField::Formula, "x\\")]), Err(CapsuleError::InvalidFormulaDelimiter { display: false }));
        assert_eq!(apply(&inline, &[(CapsuleField::Formula, "$a$")]), Err(CapsuleError::InvalidFormulaDelimiter { display: false }));

        let block = CapsuleKind::Math { source: "y".into(), display: true };
        assert_eq!(apply(&block, &[(CapsuleField::Formula, "a = 1\r\nb = 2")]), Ok(CapsuleWrite::Replace("$$a = 1\nb = 2$$".into())));
        assert_eq!(apply(&block, &[(CapsuleField::Formula, "a $$ b")]), Err(CapsuleError::InvalidFormulaDelimiter { display: true }));
        assert_eq!(apply(&block, &[(CapsuleField::Formula, "")]), Err(CapsuleError::EmptyFormula));

        let raw = "前 $x^2$ 中 $$y$$ 后 $5 and $6 $unclosed";
        let m1 = raw.find("$x^2$").unwrap();
        let m2 = raw.find("$$y$$").unwrap();
        let price = raw.find("$5").unwrap();
        let unclosed = raw.find("$unclosed").unwrap();
        assert_eq!(
            capsule_at_raw(raw, Target::Text(NodeId(1)), m1 + 2, false, false).unwrap().kind,
            CapsuleKind::Math { source: "x^2".into(), display: false }
        );
        assert_eq!(
            capsule_at_raw(raw, Target::Text(NodeId(1)), m2 + 2, false, false).unwrap().kind,
            CapsuleKind::Math { source: "y".into(), display: true }
        );
        assert!(capsule_at_raw(raw, Target::Text(NodeId(1)), price, false, false).is_none());
        assert!(capsule_at_raw(raw, Target::Text(NodeId(1)), unclosed, false, false).is_none());
        assert!(capsule_at_raw(raw, Target::Text(NodeId(1)), m1, true, false).is_none());
    }
}
