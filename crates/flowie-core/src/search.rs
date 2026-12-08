//! Search queries: every whitespace-separated term must match (AND).
//! Terms: plain words (substring, case-insensitive, in text or note),
//! `"quoted phrases"`, `#tag` / `@mention` (whole-token), `-term` (exclude),
//! `is:done` / `is:open`, `is:todo` / `is:heading` / `is:quote` / `is:code`,
//! `has:note`, `has:image`, `is:template`, `is:new` (imported roots not looked at yet), `changed:7d` (also `h`, `m`, `w`), and date filters over the
//! dates written in bullets: `date:2026-11`, `date:today`, `before:2026-12-01`,
//! `after:today`.

use crate::tree::{BlockKind, Node, NodeIdSet};

mod cursor;
pub use cursor::OutlineCursor;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MatchMode {
    /// Exact UTF-8 bytes: every scalar is caseless and no other Unicode scalar lowercases to it.
    Caseless,
    /// Lowercase ASCII needle; `has_i` / `has_k` guard U+0130 (`İ`) and U+212A (`K`) on non-ASCII haystacks.
    Ascii { has_i: bool, has_k: bool },
    /// General lowercased Unicode needle.
    Unicode,
}

#[inline]
fn is_caseless_char(c: char) -> bool {
    (c.is_ascii() && !c.is_ascii_alphabetic())
        || ('\u{3040}'..='\u{30FF}').contains(&c)
        || ('\u{3400}'..='\u{4DBF}').contains(&c)
        || ('\u{4E00}'..='\u{9FFF}').contains(&c)
        || ('\u{AC00}'..='\u{D7AF}').contains(&c)
        || ('\u{20000}'..='\u{2FA1F}').contains(&c)
}

#[inline]
fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    let m = needle.len();
    if m == 0 {
        return true;
    }
    if haystack.len() < m {
        return false;
    }
    if m == 1 {
        return haystack.contains(&needle[0]);
    }
    let last = m - 1;
    let b0 = needle[0];
    let blast = needle[last];
    let mid = &needle[1..last];
    let mut offset = 0;
    while offset + m <= haystack.len() {
        let Some(rel) = haystack[offset + last..].iter().position(|&b| b == blast) else {
            return false;
        };
        let pos = offset + rel;
        if haystack[pos] == b0 && &haystack[pos + 1..pos + last] == mid {
            return true;
        }
        offset = pos + 1;
    }
    false
}

#[inline]
fn contains_ascii_ci(haystack: &[u8], needle_lower: &[u8]) -> bool {
    let m = needle_lower.len();
    if m == 0 {
        return true;
    }
    if haystack.len() < m {
        return false;
    }
    let blast = needle_lower[m - 1];
    let last_alpha = blast.is_ascii_lowercase();
    if m == 1 {
        return if last_alpha { haystack.iter().any(|&b| (b | 0x20) == blast) } else { haystack.contains(&blast) };
    }
    let last = m - 1;
    let b0 = needle_lower[0];
    let m0 = if b0.is_ascii_lowercase() { 0x20 } else { 0 };
    let mid = &needle_lower[1..last];
    let mut offset = 0;
    if last_alpha {
        while offset + m <= haystack.len() {
            let Some(rel) = haystack[offset + last..].iter().position(|&b| (b | 0x20) == blast) else {
                return false;
            };
            let pos = offset + rel;
            if (haystack[pos] | m0) == b0 && haystack[pos + 1..pos + last].eq_ignore_ascii_case(mid) {
                return true;
            }
            offset = pos + 1;
        }
    } else {
        while offset + m <= haystack.len() {
            let Some(rel) = haystack[offset + last..].iter().position(|&b| b == blast) else {
                return false;
            };
            let pos = offset + rel;
            if (haystack[pos] | m0) == b0 && haystack[pos + 1..pos + last].eq_ignore_ascii_case(mid) {
                return true;
            }
            offset = pos + 1;
        }
    }
    false
}

/// Pre-classified case-insensitive needle that avoids per-node `String` allocations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextMatcher {
    needle: String,
    mode: MatchMode,
}

impl TextMatcher {
    pub fn new(raw: &str) -> Self {
        Self::from_folded(fold(raw))
    }

    pub fn from_folded(needle: String) -> Self {
        let mode = if needle.chars().all(is_caseless_char) {
            MatchMode::Caseless
        } else if needle.is_ascii() {
            let bytes = needle.as_bytes();
            MatchMode::Ascii { has_i: bytes.contains(&b'i'), has_k: bytes.contains(&b'k') }
        } else {
            MatchMode::Unicode
        };
        Self { needle, mode }
    }

    #[inline]
    pub fn as_str(&self) -> &str {
        &self.needle
    }

    /// Whether `fold(haystack)` contains `self.needle`, reusing `scratch` at most once per `haystack`.
    #[inline]
    pub fn contains_in(&self, haystack: &str, scratch: &mut String, folded: &mut bool) -> bool {
        if *folded {
            return contains_bytes(scratch.as_bytes(), self.needle.as_bytes());
        }
        match self.mode {
            MatchMode::Caseless => contains_bytes(haystack.as_bytes(), self.needle.as_bytes()),
            MatchMode::Ascii { has_i, has_k } => {
                if contains_ascii_ci(haystack.as_bytes(), self.needle.as_bytes()) {
                    return true;
                }
                if !haystack.is_ascii() && ((has_i && haystack.contains('\u{0130}')) || (has_k && haystack.contains('\u{212A}'))) {
                    fold_into(haystack, scratch);
                    *folded = true;
                    return contains_bytes(scratch.as_bytes(), self.needle.as_bytes());
                }
                false
            }
            MatchMode::Unicode => {
                if haystack.is_ascii() {
                    return false;
                }
                fold_into(haystack, scratch);
                *folded = true;
                contains_bytes(scratch.as_bytes(), self.needle.as_bytes())
            }
        }
    }

    /// Whether `fold(haystack)` starts with `self.needle`, reusing `scratch` if needed.
    #[inline]
    pub fn starts_with_in(&self, haystack: &str, scratch: &mut String, folded: &mut bool) -> bool {
        if *folded {
            return scratch.starts_with(&self.needle);
        }
        let n = self.needle.as_bytes();
        match self.mode {
            MatchMode::Caseless => haystack.starts_with(&self.needle),
            MatchMode::Ascii { has_i, has_k } => {
                if haystack.len() >= n.len() && haystack.as_bytes()[..n.len()].eq_ignore_ascii_case(n) {
                    return true;
                }
                if !haystack.is_ascii() && ((has_i && haystack.contains('\u{0130}')) || (has_k && haystack.contains('\u{212A}'))) {
                    fold_into(haystack, scratch);
                    *folded = true;
                    return scratch.starts_with(&self.needle);
                }
                false
            }
            MatchMode::Unicode => {
                if haystack.is_ascii() {
                    return false;
                }
                fold_into(haystack, scratch);
                *folded = true;
                scratch.starts_with(&self.needle)
            }
        }
    }

    /// Whether `fold(haystack) == self.needle`, reusing `scratch` only when required.
    #[inline]
    pub fn equals_in(&self, haystack: &str, scratch: &mut String) -> bool {
        let n = self.needle.as_bytes();
        match self.mode {
            MatchMode::Caseless => haystack.as_bytes() == n,
            MatchMode::Ascii { has_k, .. } => {
                if haystack.is_ascii() {
                    return haystack.len() == n.len() && haystack.as_bytes().eq_ignore_ascii_case(n);
                }
                if !has_k || haystack.len() > n.len().saturating_mul(3) || !haystack.contains('\u{212A}') {
                    return false;
                }
                fold_into(haystack, scratch);
                scratch.as_bytes() == n
            }
            MatchMode::Unicode => {
                if haystack.is_ascii() || haystack.len().saturating_mul(3) < n.len() || haystack.len() > n.len().saturating_mul(4) {
                    return false;
                }
                fold_into(haystack, scratch);
                scratch.as_bytes() == n
            }
        }
    }

    /// Fast exact comparison against `markup::plain_text_cow(text).trim()`, rejecting mismatches
    /// before stripping markup or allocating.
    #[inline]
    pub fn matches_plain_label(&self, text: &str, scratch: &mut String) -> bool {
        let raw = text.trim();
        if self.needle.is_empty() {
            return crate::markup::plain_text_cow(text).trim().is_empty();
        }
        if raw.is_empty() {
            return false;
        }
        let b0 = raw.as_bytes()[0];
        if !matches!(b0, b'\\' | b'`' | b'[' | b'*' | b'_' | b'~' | b'=' | b'{') {
            let eb0 = self.needle.as_bytes()[0];
            match self.mode {
                MatchMode::Caseless => {
                    if b0 != eb0 {
                        return false;
                    }
                }
                MatchMode::Ascii { has_i, has_k } => {
                    if b0 < 0x80 {
                        let m0 = if eb0.is_ascii_lowercase() { 0x20 } else { 0 };
                        if (b0 | m0) != eb0 {
                            return false;
                        }
                    } else if !((has_i && eb0 == b'i' && raw.starts_with('\u{0130}'))
                        || (has_k && eb0 == b'k' && raw.starts_with('\u{212A}')))
                    {
                        return false;
                    }
                }
                MatchMode::Unicode => {
                    if b0 < 0x80 && eb0 >= 0x80 {
                        return false;
                    }
                }
            }
        }
        let label = crate::markup::plain_text_cow(text);
        self.equals_in(label.trim(), scratch)
    }
}

/// Reusable scratch buffers for multi-node [`Query`] evaluation.
#[derive(Debug, Default)]
pub struct SearchScratch {
    text: String,
    note: String,
}

#[derive(Debug, Clone, PartialEq)]
enum Term {
    Text(TextMatcher),
    Tag(TextMatcher),
    Done(bool),
    Kinds(Vec<BlockKind>),
    HasNote,
    HasImage,
    /// Saved as a template (see `Query::set_templates`).
    Template,
    /// An imported root not seen yet (see `Query::set_new`).
    New,
    /// Modified within this many milliseconds.
    Changed(i64),
    DatePrefix(String),
    Before(String),
    After(String),
}

/// Today's local date as `YYYY-MM-DD`.
pub fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

fn resolve_date(s: &str) -> String {
    use chrono::{Duration, Local};
    match s {
        "today" => today(),
        "tomorrow" => (Local::now() + Duration::days(1)).format("%Y-%m-%d").to_string(),
        "yesterday" => (Local::now() - Duration::days(1)).format("%Y-%m-%d").to_string(),
        _ => s.to_string(),
    }
}

fn parse_span(s: &str) -> Option<i64> {
    let (num, unit) = s.split_at(s.find(|c: char| !c.is_ascii_digit())?);
    let n: i64 = num.parse().ok()?;
    let ms = match unit {
        "m" | "min" => 60_000,
        "h" => 3_600_000,
        "d" => 86_400_000,
        "w" => 7 * 86_400_000,
        _ => return None,
    };
    Some(n * ms)
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Query {
    terms: Vec<(bool, Term)>, // (negated, term)
    raw: String,
    /// What `is:new` matches: the tree doesn't know which roots are unread.
    new: NodeIdSet,
    /// What `is:template` matches: template IDs live in workspace preferences.
    templates: NodeIdSet,
}

impl Query {
    pub fn parse(input: &str) -> Query {
        let mut terms = Vec::new();
        let mut chars = input.trim().chars().peekable();
        while chars.peek().is_some() {
            while chars.peek().is_some_and(|c| c.is_whitespace()) {
                chars.next();
            }
            let mut neg = false;
            if chars.peek() == Some(&'-') {
                neg = true;
                chars.next();
            }
            let mut word = String::new();
            if chars.peek() == Some(&'"') {
                chars.next();
                for c in chars.by_ref() {
                    if c == '"' {
                        break;
                    }
                    word.push(c);
                }
            } else {
                while let Some(&c) = chars.peek() {
                    if c.is_whitespace() {
                        break;
                    }
                    word.push(c);
                    chars.next();
                }
            }
            if word.is_empty() {
                continue;
            }
            let lower = fold(&word);
            let term = match lower.as_str() {
                "is:done" | "is:completed" => Term::Done(true),
                "is:open" | "is:undone" => Term::Done(false),
                "is:todo" => Term::Kinds(vec![BlockKind::Todo]),
                "is:heading" => Term::Kinds(vec![BlockKind::H1, BlockKind::H2, BlockKind::H3]),
                "is:quote" => Term::Kinds(vec![BlockKind::Quote]),
                "is:code" => Term::Kinds(vec![BlockKind::Code]),
                "is:paragraph" => Term::Kinds(vec![BlockKind::Paragraph]),
                "has:note" => Term::HasNote,
                "has:image" | "is:image" => Term::HasImage,
                "is:template" => Term::Template,
                "is:new" => Term::New,
                _ if lower.starts_with("changed:") && parse_span(&lower[8..]).is_some() => Term::Changed(parse_span(&lower[8..]).unwrap()),
                _ if lower.starts_with("date:") && lower.len() > 5 => Term::DatePrefix(resolve_date(&lower[5..])),
                _ if lower.starts_with("before:") && lower.len() > 7 => Term::Before(resolve_date(&lower[7..])),
                _ if lower.starts_with("after:") && lower.len() > 6 => Term::After(resolve_date(&lower[6..])),
                _ if (lower.starts_with('#') || lower.starts_with('@')) && lower.chars().count() > 1 => {
                    Term::Tag(TextMatcher::from_folded(lower))
                }
                _ => Term::Text(TextMatcher::from_folded(lower)),
            };
            terms.push((neg, term));
        }
        Query { terms, raw: input.to_string(), new: Default::default(), templates: Default::default() }
    }

    /// Whether any positive or negated term tests `is:new`.
    pub fn needs_new(&self) -> bool {
        self.terms.iter().any(|(_, t)| matches!(t, Term::New))
    }

    /// The bullets `is:new` matches.
    pub fn set_new(&mut self, ids: std::collections::HashSet<crate::tree::NodeId>) {
        self.new = ids.into_iter().collect();
    }

    /// Whether any positive or negated term tests `is:template`.
    pub fn needs_templates(&self) -> bool {
        self.terms.iter().any(|(_, t)| matches!(t, Term::Template))
    }

    /// The source bullets `is:template` matches.
    pub fn set_templates<I: IntoIterator<Item = crate::tree::NodeId>>(&mut self, ids: I) {
        self.templates = ids.into_iter().collect();
    }

    pub fn is_empty(&self) -> bool {
        self.terms.is_empty()
    }

    pub fn raw(&self) -> &str {
        &self.raw
    }

    /// Lowercased plain terms, for highlighting matches.
    pub fn highlight_terms(&self) -> Vec<String> {
        self.terms
            .iter()
            .filter(|(neg, _)| !neg)
            .filter_map(|(_, t)| match t {
                Term::Text(m) | Term::Tag(m) => Some(m.as_str().to_string()),
                Term::DatePrefix(d) => Some(d.clone()),
                _ => None,
            })
            .collect()
    }

    /// Whether the query explicitly asks for completed items (`is:done` / `is:completed` / `-is:open`).
    pub fn wants_completed(&self) -> bool {
        self.terms.iter().any(|(neg, t)| matches!((neg, t), (false, Term::Done(true)) | (true, Term::Done(false))))
    }

    pub fn matches(&self, node: &Node) -> bool {
        if self.terms.is_empty() {
            return true;
        }
        let mut scratch = SearchScratch::default();
        self.matches_with(node, crate::tree::now_millis(), &mut scratch)
    }

    /// Evaluate a whole scan against one instant, including when it spans several frames.
    pub fn matches_at(&self, node: &Node, now: i64) -> bool {
        let mut scratch = SearchScratch::default();
        self.matches_with(node, now, &mut scratch)
    }

    /// Evaluate against `now`, reusing `scratch` across nodes so Unicode case-folding allocates at most once.
    pub fn matches_with(&self, node: &Node, now: i64, scratch: &mut SearchScratch) -> bool {
        if self.terms.is_empty() {
            return true;
        }
        let mut text_folded = false;
        let mut note_folded = false;
        let mut dates: Option<Vec<&str>> = None;
        for (neg, term) in &self.terms {
            let hit = match term {
                Term::Text(m) => {
                    m.contains_in(&node.text, &mut scratch.text, &mut text_folded)
                        || (!node.note.is_empty() && m.contains_in(&node.note, &mut scratch.note, &mut note_folded))
                }
                Term::Tag(m) => {
                    has_tag_in(&node.text, m, &mut scratch.text, &mut text_folded)
                        || (!node.note.is_empty() && has_tag_in(&node.note, m, &mut scratch.note, &mut note_folded))
                }
                Term::Done(d) => node.completed == *d,
                Term::Kinds(k) => k.contains(&node.kind),
                Term::HasNote => !node.note.trim().is_empty(),
                Term::HasImage => !node.image.is_empty(),
                Term::Template => {
                    let id = if node.mirror != crate::tree::ROOT { node.mirror } else { node.id };
                    self.templates.contains(&id)
                }
                Term::New => self.new.contains(&node.id),
                Term::Changed(ms) => now - node.modified <= *ms,
                Term::DatePrefix(p) => dates.get_or_insert_with(|| node_dates(node)).iter().any(|d| d.starts_with(p.as_str())),
                Term::Before(b) => dates.get_or_insert_with(|| node_dates(node)).iter().any(|d| *d < b.as_str()),
                Term::After(a) => dates.get_or_insert_with(|| node_dates(node)).iter().any(|d| *d > a.as_str()),
            };
            if hit == *neg {
                return false;
            }
        }
        true
    }
}

fn node_dates(node: &Node) -> Vec<&str> {
    let mut out = crate::markup::dates(&node.text);
    if !node.note.is_empty() {
        out.extend(crate::markup::dates(&node.note));
    }
    out
}

/// Case folding for matching (lowercase; good enough for CJK, which has no case).
pub fn fold(s: &str) -> String {
    s.to_lowercase()
}

/// Case-fold `s` into `out`, reusing its heap allocation.
pub fn fold_into(s: &str, out: &mut String) {
    out.clear();
    if s.is_ascii() {
        out.push_str(s);
        out.make_ascii_lowercase();
        return;
    }
    if s.contains('Σ') {
        out.push_str(&s.to_lowercase());
        return;
    }
    out.reserve(s.len());
    for c in s.chars() {
        if c.is_ascii() {
            out.push(c.to_ascii_lowercase());
        } else {
            out.extend(c.to_lowercase());
        }
    }
}

#[inline]
fn has_tag_in(haystack: &str, m: &TextMatcher, scratch: &mut String, folded: &mut bool) -> bool {
    let tag = m.as_str();
    let Some(&sigil) = tag.as_bytes().first() else { return false };
    if !haystack.as_bytes().contains(&sigil) {
        return false;
    }
    if !*folded {
        fold_into(haystack, scratch);
        *folded = true;
    }
    has_tag(scratch, tag)
}

fn has_tag(haystack: &str, tag: &str) -> bool {
    let mut start = 0;
    while let Some(pos) = haystack[start..].find(tag) {
        let begin = start + pos;
        let end = begin + tag.len();
        let before_ok = haystack[..begin].chars().next_back().is_none_or(|c| !crate::markup::is_tag_char(c));
        let after_ok = haystack[end..].chars().next().is_none_or(|c| !crate::markup::is_tag_char(c));
        if before_ok && after_ok {
            return true;
        }
        start = end;
    }
    false
}

/// Byte ranges of `terms` inside `text` (case-insensitive), sorted, non-overlapping.
pub fn find_highlights(text: &str, terms: &[String]) -> Vec<std::ops::Range<usize>> {
    let mut out: Vec<std::ops::Range<usize>> = Vec::new();
    if terms.is_empty() {
        return out;
    }
    // Lowercasing may change byte lengths for some scripts; map via char boundaries.
    let lower = fold(text);
    if lower.len() != text.len() {
        return out;
    }
    for term in terms {
        let mut start = 0;
        while let Some(pos) = lower[start..].find(term.as_str()) {
            let s = start + pos;
            out.push(s..s + term.len());
            start = s + term.len().max(1);
        }
    }
    out.sort_by_key(|r| r.start);
    let mut merged: Vec<std::ops::Range<usize>> = Vec::new();
    for r in out {
        if let Some(last) = merged.last_mut() {
            if r.start <= last.end {
                last.end = last.end.max(r.end);
                continue;
            }
        }
        merged.push(r);
    }
    merged
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tree::{NodeId, NodeIdHasher};
    use std::hash::{Hash, Hasher};

    #[test]
    fn unicode_case_classification_invariants_hold_for_every_scalar() {
        for ch in '\0'..=char::MAX {
            if is_caseless_char(ch) {
                assert!(ch.to_lowercase().eq([ch]), "caseless scalar {ch:?} changed on lowercase");
            }
            let lower_bytes: usize = ch.to_lowercase().map(char::len_utf8).sum();
            assert!(lower_bytes >= 1 && lower_bytes <= ch.len_utf8() * 3, "unexpected expansion on {ch:?}");
            assert!(ch.len_utf8() <= lower_bytes * 4, "unexpected shrinkage on {ch:?}");
            for lc in ch.to_lowercase() {
                if lc != ch {
                    assert!(!is_caseless_char(lc), "{ch:?} lowercased into caseless scalar {lc:?}");
                    if lc.is_ascii() {
                        let expected = (ch.is_ascii_uppercase() && lc == ch.to_ascii_lowercase())
                            || (ch == '\u{0130}' && lc == 'i')
                            || (ch == '\u{212A}' && lc == 'k');
                        assert!(expected, "unexpected non-ASCII -> ASCII lowercase mapping: {ch:?} -> {lc:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn text_matcher_agrees_with_std_lowercase_across_edge_cases() {
        let haystacks = [
            "",
            "Whale Ocean",
            "另外维基百科大纲",
            "İstanbul city",
            "300 \u{212A}elvin",
            "ΟΔΥΣΣΕΥΣ sigma",
            "**Été** en ville",
            "  **É**té  ",
            "[Whale](https://example.com/very/long/path/that/strips/away)",
        ];
        let needles = ["", "w", "wh", "whale", "另", "另外", "i", "is", "istanbul", "k", "kelvin", "ς", "οδυσσευς", "été"];
        let mut scratch = String::new();
        for raw_needle in needles {
            let m = TextMatcher::new(raw_needle);
            let want = fold(raw_needle);
            for h in haystacks {
                let h_low = fold(h);
                let mut folded = false;
                assert_eq!(m.contains_in(h, &mut scratch, &mut folded), h_low.contains(&want), "contains({h:?}, {raw_needle:?})");
                assert_eq!(m.starts_with_in(h, &mut scratch, &mut folded), h_low.starts_with(&want), "starts_with({h:?}, {raw_needle:?})");
                let plain = fold(crate::markup::plain_text_cow(h).trim());
                assert_eq!(m.matches_plain_label(h, &mut scratch), plain == want, "label({h:?}, {raw_needle:?})");
            }
        }
    }

    #[test]
    fn node_id_hasher_spreads_sequential_and_random_ids_into_top_and_bottom_bits() {
        let mut h2_tags = std::collections::HashSet::new();
        let mut low_buckets = std::collections::HashSet::new();
        for i in 1..=256u128 {
            let mut h = NodeIdHasher::default();
            NodeId(i).hash(&mut h);
            let v = h.finish();
            h2_tags.insert(v >> 57);
            low_buckets.insert(v & 0xFF);
        }
        assert!(h2_tags.len() >= 64, "top 7 H2 bits must vary for sequential NodeIds: {}", h2_tags.len());
        assert!(low_buckets.len() >= 128, "low bucket bits must vary for sequential NodeIds: {}", low_buckets.len());
    }

    #[test]
    fn is_template_matches_positive_negated_and_mirrors() {
        let mut tree = crate::tree::Tree::new();
        let tpl = tree.create_at(crate::tree::ROOT, 0, "Equation template");
        let plain = tree.create_at(crate::tree::ROOT, 1, "Ordinary bullet");
        let mirror = tree.create_mirror(tpl, crate::tree::ROOT, 2).unwrap();

        let mut q = Query::parse("is:template");
        assert!(q.needs_templates());
        q.set_templates([tpl]);
        assert!(q.matches(tree.node(tpl)));
        assert!(q.matches(tree.node(mirror)));
        assert!(!q.matches(tree.node(plain)));

        let mut neg = Query::parse("-is:template");
        assert!(neg.needs_templates());
        neg.set_templates([tpl]);
        assert!(!neg.matches(tree.node(tpl)));
        assert!(neg.matches(tree.node(plain)));
    }
}
