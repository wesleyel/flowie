//! Inline capsules (links, tags, dates, code) found in a bullet's raw text.

use std::ops::Range;

use flowie_core::{markup, NodeId};

use crate::state::Target;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CapsuleKind {
    InternalLink { target: NodeId, label: String },
    ExternalLink { url: String, label: String, bare: bool },
    Tag(String),
    Date(String),
    Code(String),
}

impl CapsuleKind {
    pub fn is_navigable(&self) -> bool {
        !matches!(self, Self::Code(_))
    }

    pub fn plain_text(&self) -> &str {
        match self {
            Self::InternalLink { label, .. } | Self::ExternalLink { label, .. } => label,
            Self::Tag(s) | Self::Date(s) | Self::Code(s) => s,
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
            markup::Kind::Tag | markup::Kind::Mention => {
                return Some(CapsuleSpan {
                    target,
                    raw_range: run.range.clone(),
                    kind: CapsuleKind::Tag(raw[run.range.clone()].to_string()),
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
    None
}

pub fn sanitize_alias_label(raw: &str) -> String {
    raw.replace(['[', ']'], "").replace(['\n', '\r'], " ").trim().to_string()
}

pub fn format_alias_replacement(kind: &CapsuleKind, new_label: &str, fallback_title: Option<&str>) -> Option<String> {
    let clean = sanitize_alias_label(new_label);
    match kind {
        CapsuleKind::InternalLink { target, .. } => {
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
