//! Inline capsules (links, tags, mentions, dates, highlights, code, math) found in a bullet's
//! raw text, plus an image bullet's caption: what each can be edited into, and the actions its
//! menu offers.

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
        /// ` "title"` as written after the address, or empty.
        title: String,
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
    /// Highlights and inline code are ordinary text with a look, with nothing hidden to edit.
    pub fn is_styled_text(&self) -> bool {
        matches!(self, CapsuleKind::Highlight(_) | CapsuleKind::Code(_))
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
                    let title = sp.close.clone().map_or("", |close| markup::link_title(&raw[close])).to_string();
                    CapsuleKind::ExternalLink { url, label: raw[label.clone()].to_string(), bare: false, title }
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
                    kind: CapsuleKind::ExternalLink {
                        url: url.clone(),
                        label: raw[run.range.clone()].to_string(),
                        bare: true,
                        title: String::new(),
                    },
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

/// What a link's or a tag's card edits: the part the text hides, or a name used in many places.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CapsuleField {
    /// The words a page link or a bare address shows.
    Label,
    /// The page an internal link goes to.
    Target,
    Url,
    /// A `#tag` (hierarchical `#parent/child` supported), sigil included.
    Tag,
    /// An `@mention`, sigil included.
    Mention,
}

/// An action of a capsule's card or right-click menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CapsuleAction {
    /// Navigate to the linked page / open URL / open journal day.
    Open,
    /// Search the outline for related bullets.
    FindRelated,
    /// Edit this field in the card.
    Edit(CapsuleField),
    /// Show the calendar.
    PickDate,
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
    /// Put the caret in an image's caption.
    EditCaption,
    ReplaceImage,
    CopyImage,
    SaveImage,
    /// The image bullet's own menu.
    More,
}

impl CapsuleAction {
    /// Actions that leave the text alone, which reading mode keeps.
    pub fn reads_only(self) -> bool {
        use CapsuleAction::*;
        matches!(self, Open | FindRelated | CopyUrl | CopyRaw | CopyPlain | CopyImage | SaveImage)
    }
}

/// Why a card's value cannot be written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CapsuleError {
    InvalidUrl,
    InvalidTag,
    InvalidMention,
    TargetNotFound,
}

/// What committing a card does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CapsuleWrite {
    /// Replace the capsule's raw range with this markup.
    Replace(String),
    /// Rename a tag or a mention throughout the outline.
    Rename { old: String, new: String },
}

impl CapsuleKind {
    /// What F2 edits in the card. Everything else is edited in the text, or in the calendar.
    pub fn field(&self) -> Option<CapsuleField> {
        match self {
            Self::ExternalLink { bare: false, .. } => Some(CapsuleField::Url),
            Self::ExternalLink { bare: true, .. } => Some(CapsuleField::Label),
            Self::InternalLink { .. } => Some(CapsuleField::Target),
            Self::Tag(_) => Some(CapsuleField::Tag),
            Self::Mention(_) => Some(CapsuleField::Mention),
            _ => None,
        }
    }

    /// The value `field` starts with. A page link's target is the caller's to name.
    pub fn value(&self, field: CapsuleField) -> &str {
        match (self, field) {
            (Self::ExternalLink { bare: true, .. }, CapsuleField::Label) | (_, CapsuleField::Target) => "",
            (Self::ExternalLink { url, .. }, CapsuleField::Url) => url,
            _ => self.plain_text(),
        }
    }

    /// The actions of its right-click menu, in groups.
    pub fn menu(&self) -> Vec<Vec<CapsuleAction>> {
        use CapsuleAction::*;
        match self {
            Self::ExternalLink { bare: false, .. } => vec![vec![Open, CopyUrl], vec![Edit(CapsuleField::Url), Unlink]],
            Self::ExternalLink { bare: true, .. } => vec![vec![Open, CopyUrl], vec![Edit(CapsuleField::Label)]],
            Self::InternalLink { .. } => {
                vec![vec![Open, CopyRaw], vec![Edit(CapsuleField::Target), Edit(CapsuleField::Label), Unlink]]
            }
            Self::Tag(_) => vec![vec![FindRelated, CopyPlain], vec![Edit(CapsuleField::Tag)]],
            Self::Mention(_) => vec![vec![FindRelated, CopyPlain], vec![Edit(CapsuleField::Mention)]],
            Self::Date(_) => vec![vec![Open, FindRelated, CopyPlain], vec![PickDate]],
            Self::Highlight(_) => vec![vec![CopyPlain, FindRelated], vec![RemoveHighlight]],
            Self::Code(_) | Self::Math { .. } => vec![vec![CopyPlain, CopyRaw], vec![Unwrap]],
            Self::Image { .. } => vec![vec![CopyImage, SaveImage], vec![EditCaption, ReplaceImage], vec![More]],
        }
    }

    /// The buttons of the card a link or a date shows.
    pub fn buttons(&self) -> Vec<CapsuleAction> {
        use CapsuleAction::*;
        match self {
            Self::ExternalLink { bare: false, .. } => vec![Open, CopyUrl, Unlink],
            Self::ExternalLink { bare: true, .. } => vec![Open, CopyUrl],
            Self::InternalLink { .. } => vec![Open, CopyRaw, Edit(CapsuleField::Label), Unlink],
            Self::Date(_) => vec![Open, FindRelated],
            _ => Vec::new(),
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

    /// What committing `entered` as `field` writes. `title` is the title of the page an internal
    /// link goes to, which an emptied label falls back to.
    pub fn apply(&self, field: CapsuleField, entered: &str, title: Option<&str>) -> Result<CapsuleWrite, CapsuleError> {
        match (self, field) {
            (Self::InternalLink { target, .. }, CapsuleField::Label) => {
                let label = Some(sanitize_alias_label(entered))
                    .filter(|l| !l.is_empty())
                    .or_else(|| title.map(page_label).filter(|l| !l.is_empty()))
                    .unwrap_or_else(|| target.to_string());
                Ok(CapsuleWrite::Replace(format!("[{label}](flowie:{target})")))
            }
            (Self::ExternalLink { url, bare, title, .. }, CapsuleField::Label) => {
                let label = sanitize_alias_label(entered);
                Ok(CapsuleWrite::Replace(match label.is_empty() {
                    true if *bare => url.clone(),
                    true => format!("[{}]({url}{title})", sanitize_alias_label(url)),
                    false => format!("[{label}]({}{title})", escape_url(url)),
                }))
            }
            (Self::ExternalLink { label, title, .. }, CapsuleField::Url) => {
                Ok(CapsuleWrite::Replace(format!("[{label}]({}{title})", normalize_url(entered)?)))
            }
            (Self::Tag(old), CapsuleField::Tag) => {
                let entered = entered.trim();
                let body = entered.strip_prefix(['#', '@']).unwrap_or(entered);
                if !markup::is_valid_tag_body(body) {
                    return Err(CapsuleError::InvalidTag);
                }
                Ok(CapsuleWrite::Rename { old: old.clone(), new: format!("#{body}") })
            }
            (Self::Mention(old), CapsuleField::Mention) => {
                let entered = entered.trim();
                let body = entered.strip_prefix(['@', '#']).unwrap_or(entered);
                if body.contains('/') || !markup::is_valid_tag_body(body) {
                    return Err(CapsuleError::InvalidMention);
                }
                Ok(CapsuleWrite::Rename { old: old.clone(), new: format!("@{body}") })
            }
            _ => Err(CapsuleError::TargetNotFound),
        }
    }

    /// The link sent to `page` instead. Words of its own stay; the old page's title goes.
    pub fn retarget(&self, page: NodeId, page_title: &str, old_title: Option<&str>) -> Option<String> {
        let Self::InternalLink { label, .. } = self else { return None };
        let full = page_title.replace(['[', ']'], "");
        let from_title =
            label.trim().is_empty() || old_title.is_some_and(|old| *label == old.replace(['[', ']'], "") || *label == page_label(old));
        let next = if !from_title { label.clone() } else { Some(page_label(page_title)).filter(|l| !l.is_empty()).unwrap_or(full) };
        Some(format!("[{next}](flowie:{page})"))
    }
}

/// The label a link to the page titled `title` gets.
fn page_label(title: &str) -> String {
    markup::default_link_label(&title.replace(['[', ']'], ""))
}

fn escape_url(url: &str) -> String {
    url.replace('(', "%28").replace(')', "%29")
}

/// A URL as a link writes it: trimmed, `https://` added to a bare host, and parentheses
/// escaped so they cannot end the link early.
fn normalize_url(raw: &str) -> Result<String, CapsuleError> {
    let url = raw.trim();
    if url.is_empty() || url.chars().any(char::is_whitespace) {
        return Err(CapsuleError::InvalidUrl);
    }
    let has_scheme = url.contains("://") || ["mailto:", "tel:", "flowie:"].iter().any(|s| url.starts_with(s));
    if has_scheme {
        Ok(escape_url(url))
    } else if url.contains('.') && !url.starts_with('.') {
        Ok(escape_url(&format!("https://{url}")))
    } else {
        Err(CapsuleError::InvalidUrl)
    }
}

/// An address as a card shows it, without the part every address starts with.
pub fn short_url(url: &str) -> &str {
    let short = url.strip_prefix("https://").or_else(|| url.strip_prefix("http://")).unwrap_or(url);
    let short = short.strip_prefix("www.").unwrap_or(short);
    short.strip_suffix('/').filter(|s| !s.is_empty()).unwrap_or(short)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn replaced(text: &str) -> Result<CapsuleWrite, CapsuleError> {
        Ok(CapsuleWrite::Replace(text.into()))
    }

    #[test]
    fn links_write_their_address_and_their_words() {
        let link = CapsuleKind::ExternalLink { url: "https://a.com".into(), label: "A **b**".into(), bare: false, title: String::new() };
        assert_eq!(link.field(), Some(CapsuleField::Url));
        assert_eq!(link.value(CapsuleField::Url), "https://a.com");
        let url = |entered| link.apply(CapsuleField::Url, entered, None);
        assert_eq!(url("example.com/x(1)"), replaced("[A **b**](https://example.com/x%281%29)"));
        assert_eq!(url(" mailto:x@y.z "), replaced("[A **b**](mailto:x@y.z)"));
        for wrong in ["not a url", "nodot", "", ".com"] {
            assert_eq!(url(wrong), Err(CapsuleError::InvalidUrl), "{wrong:?}");
        }

        // The address of a bare link is text already, so its card gives it words.
        let bare =
            CapsuleKind::ExternalLink { url: "https://a.com".into(), label: "https://a.com".into(), bare: true, title: String::new() };
        assert_eq!(bare.field(), Some(CapsuleField::Label));
        assert_eq!(bare.value(CapsuleField::Label), "");
        assert_eq!(bare.apply(CapsuleField::Label, "A [1]", None), replaced("[A 1](https://a.com)"));
        assert_eq!(bare.apply(CapsuleField::Label, " ", None), replaced("https://a.com"));

        assert_eq!(short_url("https://www.a.com/"), "a.com");
        assert_eq!(short_url("mailto:x@y.z"), "mailto:x@y.z");
    }

    #[test]
    fn a_page_link_keeps_words_of_its_own_when_its_page_changes() {
        let (old, new) = (NodeId(7), NodeId(99));
        let link = |label: &str| CapsuleKind::InternalLink { target: old, label: label.into() };
        assert_eq!(link("Old").apply(CapsuleField::Label, "", Some("Target page")), replaced(&format!("[Target page](flowie:{old})")));
        assert_eq!(link("Old").action_replacement(CapsuleAction::Unlink).as_deref(), Some("Old"));
        let to = |label: &str| link(label).retarget(new, "Beta: more", Some("Alpha: details")).unwrap();
        assert_eq!(to("Alpha"), format!("[Beta](flowie:{new})"));
        assert_eq!(to("Alpha: details"), format!("[Beta](flowie:{new})"));
        assert_eq!(to("mine"), format!("[mine](flowie:{new})"));
    }

    #[test]
    fn tags_and_mentions_rename_with_their_sigil() {
        let tag = CapsuleKind::Tag("#work".into());
        let rename = |old: &str, new: &str| Ok(CapsuleWrite::Rename { old: old.into(), new: new.into() });
        assert_eq!(tag.apply(CapsuleField::Tag, "job", None), rename("#work", "#job"));
        assert_eq!(tag.apply(CapsuleField::Tag, "@job", None), rename("#work", "#job"));
        assert_eq!(tag.apply(CapsuleField::Tag, "#父/子", None), rename("#work", "#父/子"));
        for wrong in ["two words", "#", "#work/", "#/work", "#work//sub"] {
            assert_eq!(tag.apply(CapsuleField::Tag, wrong, None), Err(CapsuleError::InvalidTag), "{wrong:?}");
        }
        let mention = CapsuleKind::Mention("@sam".into());
        assert_eq!(mention.apply(CapsuleField::Mention, "alex", None), rename("@sam", "@alex"));
        assert_eq!(mention.apply(CapsuleField::Mention, "@李明", None), rename("@sam", "@李明"));
        for wrong in ["a/b", "two words"] {
            assert_eq!(mention.apply(CapsuleField::Mention, wrong, None), Err(CapsuleError::InvalidMention), "{wrong:?}");
        }
    }

    #[test]
    fn capsules_are_found_by_what_shows_under_the_pointer() {
        let kind =
            |raw: &str, needle: &str| capsule_at_raw(raw, Target::Text(NodeId(1)), raw.find(needle).unwrap(), false, false).map(|c| c.kind);
        let raw = "see ==重点 2026-12-20== and @sam `x + 1`";
        let highlight = kind(raw, "重点").unwrap();
        assert_eq!(highlight, CapsuleKind::Highlight("重点 2026-12-20".into()));
        assert_eq!(highlight.action_replacement(CapsuleAction::RemoveHighlight).as_deref(), Some("重点 2026-12-20"));
        assert_eq!(kind(raw, "2026-12-20"), Some(CapsuleKind::Date("2026-12-20".into())));
        assert_eq!(kind(raw, "@sam"), Some(CapsuleKind::Mention("@sam".into())));
        let code = kind(raw, "x + 1").unwrap();
        assert_eq!(code.action_replacement(CapsuleAction::Unwrap).as_deref(), Some("x + 1"));

        let raw = "前 $x^2$ 中 $$y$$ 后 $5 and $6 $unclosed";
        let inline = kind(raw, "x^2").unwrap();
        assert_eq!(inline, CapsuleKind::Math { source: "x^2".into(), display: false });
        assert_eq!(inline.action_replacement(CapsuleAction::Unwrap).as_deref(), Some("x^2"));
        assert_eq!(kind(raw, "y$$"), Some(CapsuleKind::Math { source: "y".into(), display: true }));
        assert_eq!(kind(raw, "$5"), None);
        assert_eq!(kind(raw, "$unclosed"), None);
        assert!(capsule_at_raw(raw, Target::Text(NodeId(1)), raw.find("$x").unwrap(), true, false).is_none());
    }
}
