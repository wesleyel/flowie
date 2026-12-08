//! Fault-tolerant LaTeX layout (`layout_tolerant`) built on RaTeX's native
//! `throwOnError: false` parser mode (`ratex_parser::parse_tolerant`).
//!
//! Recovery happens inside RaTeX's own `Lexer` / `MacroExpander` / `Parser` in a single pass,
//! mirroring KaTeX's `throwOnError: false`: a broken fragment becomes a colored literal node and a
//! byte-spanned diagnostic, while the rest of the formula keeps its normal typesetting. This module
//! only adds the Flowie-facing API: diagnostic mapping and the two-tier cache.

use std::collections::{HashMap, VecDeque};
use std::ops::Range;
use std::sync::{Arc, Mutex, OnceLock};

use ratex_parser::{ParseOptions, RecoveryKind};

use crate::{layout_cache, layout_nodes, lock_unpoisoned, LayoutLookup, MathLayout};

/// How [`layout_tolerant`] produced its [`MathLayout`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToleranceStatus {
    /// `source` parsed and laid out strictly without any repair.
    Exact,
    /// `source` had incomplete or invalid syntax that was repaired with colored placeholders.
    Repaired,
}

/// Structured recovery code describing one automatic repair applied by [`layout_tolerant`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RecoveryCode {
    /// `E-REC-01`: An unclosed `{` group was closed automatically at a synchronization boundary or EOF.
    UnclosedBrace,
    /// `E-REC-02`: An unmatched `}` was rendered as a colored literal delimiter.
    UnmatchedCloseBrace,
    /// `E-REC-03`: A missing or invalid command argument was filled with a placeholder.
    MissingCommandArg,
    /// `E-REC-04`: An unknown or partially typed control sequence (or unterminated `\verb`) was rendered as colored literal text.
    UnknownCommand,
    /// `E-REC-05`: A command or character invalid in the current `Math` / `Text` mode was isolated.
    ModeIncompatible,
    /// `E-REC-06`: A dangling or duplicate `^` / `_` script was given a base or target placeholder.
    InvalidScript,
    /// `E-REC-07`: An unclosed `\left` delimiter was paired with `\right.`.
    UnclosedLeftDelim,
    /// `E-REC-08`: An unmatched `\right` or `\middle` delimiter was rendered as colored literal text.
    UnmatchedRightDelim,
    /// `E-REC-09`: An unclosed or incomplete `\begin{env}` was completed with arguments and `\end{env}`.
    UnclosedEnvironment,
    /// `E-REC-10`: An excess `&` column tab, misplaced `&` / `\hline`, or mismatched `\end{env}` was isolated.
    TableStructure,
    /// `E-REC-11`: A misplaced `\limits` / `\nolimits` or duplicate infix operator was isolated.
    MisplacedModifier,
    /// `E-REC-12`: Parser-guided token isolation recovered a residual syntax error.
    SurgicalFallback,
}

impl RecoveryCode {
    /// Stable short diagnostic code (`"E-REC-01"` .. `"E-REC-12"`).
    pub const fn code(self) -> &'static str {
        match self {
            Self::UnclosedBrace => "E-REC-01",
            Self::UnmatchedCloseBrace => "E-REC-02",
            Self::MissingCommandArg => "E-REC-03",
            Self::UnknownCommand => "E-REC-04",
            Self::ModeIncompatible => "E-REC-05",
            Self::InvalidScript => "E-REC-06",
            Self::UnclosedLeftDelim => "E-REC-07",
            Self::UnmatchedRightDelim => "E-REC-08",
            Self::UnclosedEnvironment => "E-REC-09",
            Self::TableStructure => "E-REC-10",
            Self::MisplacedModifier => "E-REC-11",
            Self::SurgicalFallback => "E-REC-12",
        }
    }
}

/// One syntax repair diagnostic anchored to a byte range in the input `source` string.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepairDiagnostic {
    /// Category of structural or parser-guided recovery performed.
    pub code: RecoveryCode,
    /// Human-readable parser diagnostic message (`ParseError` description) for this repair.
    pub message: String,
    /// UTF-8 byte offset range (`start..end`) in the original `source` passed to [`layout_tolerant`].
    pub span: Range<usize>,
}

/// Output of [`layout_tolerant`].
#[derive(Debug, Clone)]
pub struct TolerantLayout {
    /// Laid-out vector display list in `em` units.
    pub layout: Arc<MathLayout>,
    /// Whether `source` rendered strictly (`Exact`) or required recovery (`Repaired`).
    pub status: ToleranceStatus,
    /// Ordered diagnostics for every repair applied (empty when `status == ToleranceStatus::Exact`).
    pub diagnostics: Arc<[RepairDiagnostic]>,
}

impl TolerantLayout {
    /// `O(1)` check returning `true` when one or more syntax repairs were applied.
    pub fn has_repairs(&self) -> bool {
        self.status == ToleranceStatus::Repaired
    }
}

fn empty_diagnostics() -> Arc<[RepairDiagnostic]> {
    static EMPTY: OnceLock<Arc<[RepairDiagnostic]>> = OnceLock::new();
    Arc::clone(EMPTY.get_or_init(|| Arc::from([])))
}

// ── Isolated Zero-Allocation Live-Editing Ring Cache (Tier 2) ───────────────

const TOLERANT_CACHE_CAP: usize = 128;

#[derive(Clone, PartialEq, Eq)]
struct TolerantKey {
    source: Box<str>,
    display: bool,
    color: Box<str>,
}

trait TolerantLookup {
    fn as_key(&self) -> (&str, bool, &str);
}

impl TolerantLookup for TolerantKey {
    fn as_key(&self) -> (&str, bool, &str) {
        (&self.source, self.display, &self.color)
    }
}

impl TolerantLookup for (&str, bool, &str) {
    fn as_key(&self) -> (&str, bool, &str) {
        *self
    }
}

impl std::hash::Hash for TolerantKey {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.as_key().hash(state);
    }
}

impl std::hash::Hash for dyn TolerantLookup + '_ {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.as_key().hash(state);
    }
}

impl PartialEq for dyn TolerantLookup + '_ {
    fn eq(&self, other: &Self) -> bool {
        self.as_key() == other.as_key()
    }
}

impl Eq for dyn TolerantLookup + '_ {}

impl<'a> std::borrow::Borrow<dyn TolerantLookup + 'a> for TolerantKey {
    fn borrow(&self) -> &(dyn TolerantLookup + 'a) {
        self
    }
}

#[derive(Default)]
struct TolerantRingCache {
    map: HashMap<TolerantKey, Result<TolerantLayout, String>>,
    order: VecDeque<TolerantKey>,
}

impl TolerantRingCache {
    fn get(&self, source: &str, display: bool, color: &str) -> Option<Result<TolerantLayout, String>> {
        let lookup = (source, display, color);
        self.map.get(&lookup as &dyn TolerantLookup).cloned()
    }

    fn insert(&mut self, key: TolerantKey, val: Result<TolerantLayout, String>) {
        if !self.map.contains_key(&key) {
            if self.order.len() >= TOLERANT_CACHE_CAP {
                if let Some(old) = self.order.pop_front() {
                    self.map.remove(&old);
                }
            }
            self.order.push_back(key.clone());
        }
        self.map.insert(key, val);
    }
}

fn tolerant_cache() -> &'static Mutex<TolerantRingCache> {
    static CACHE: OnceLock<Mutex<TolerantRingCache>> = OnceLock::new();
    CACHE.get_or_init(Default::default)
}

fn sanitize_error_color(raw: &str) -> &str {
    let s = raw.trim();
    if let Some(hex) = s.strip_prefix('#') {
        if matches!(hex.len(), 3 | 4 | 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return s;
        }
    }
    "#dc2626"
}

/// Parse and lay out LaTeX `source` (without `$` delimiters), repairing incomplete or partially
/// typed syntax with visual placeholders colored by `error_color_hex`.
///
/// # Examples
///
/// ```
/// let partial = mathglyph::layout_tolerant(r"\frac{x^2 + 1}{", true, "#dc2626").unwrap();
/// assert_eq!(partial.status, mathglyph::ToleranceStatus::Repaired);
/// assert!(partial.has_repairs());
/// assert!(!partial.diagnostics.is_empty());
/// assert!(!partial.diagnostics[0].message.is_empty());
/// assert!(partial.layout.width > 0.0);
/// ```
pub fn layout_tolerant(source: &str, display: bool, error_color_hex: &str) -> Result<TolerantLayout, String> {
    let lookup = (source, display);
    if let Some(Ok(layout)) = lock_unpoisoned(layout_cache()).get_cloned(&lookup as &dyn LayoutLookup) {
        return Ok(TolerantLayout { layout, status: ToleranceStatus::Exact, diagnostics: empty_diagnostics() });
    }

    let color = sanitize_error_color(error_color_hex);
    if let Some(hit) = lock_unpoisoned(tolerant_cache()).get(source, display, color) {
        return hit;
    }

    let computed = compute_tolerant_uncached(source, display, color);
    let key = TolerantKey { source: source.into(), display, color: color.into() };
    lock_unpoisoned(tolerant_cache()).insert(key, computed.clone());
    computed
}

fn map_kind(kind: RecoveryKind) -> RecoveryCode {
    match kind {
        RecoveryKind::UnclosedBrace => RecoveryCode::UnclosedBrace,
        RecoveryKind::UnmatchedCloseBrace => RecoveryCode::UnmatchedCloseBrace,
        RecoveryKind::MissingArgument => RecoveryCode::MissingCommandArg,
        RecoveryKind::UnknownCommand => RecoveryCode::UnknownCommand,
        RecoveryKind::ModeIncompatible => RecoveryCode::ModeIncompatible,
        RecoveryKind::InvalidScript => RecoveryCode::InvalidScript,
        RecoveryKind::UnclosedLeftDelim => RecoveryCode::UnclosedLeftDelim,
        RecoveryKind::UnmatchedRightDelim => RecoveryCode::UnmatchedRightDelim,
        RecoveryKind::UnclosedEnvironment => RecoveryCode::UnclosedEnvironment,
        RecoveryKind::TableStructure => RecoveryCode::TableStructure,
        RecoveryKind::MisplacedModifier => RecoveryCode::MisplacedModifier,
        RecoveryKind::FallbackLiteral => RecoveryCode::SurgicalFallback,
    }
}

fn compute_tolerant_uncached(source: &str, display: bool, color: &str) -> Result<TolerantLayout, String> {
    let options = ParseOptions { throw_on_error: false, error_color: color.to_owned() };
    let out = ratex_parser::parse_tolerant(source, &options).map_err(|e| e.to_string())?;
    let layout = layout_nodes(&out.nodes, display)?;
    if out.diagnostics.is_empty() {
        return Ok(TolerantLayout { layout, status: ToleranceStatus::Exact, diagnostics: empty_diagnostics() });
    }
    let diagnostics: Arc<[RepairDiagnostic]> =
        out.diagnostics.into_iter().map(|d| RepairDiagnostic { code: map_kind(d.kind), message: d.message, span: d.span }).collect();
    Ok(TolerantLayout { layout, status: ToleranceStatus::Repaired, diagnostics })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_formulas_stay_exact_and_share_the_primary_cache() {
        for valid in [r"^2", r"\begin{cases} x & y & z \end{cases}", r"x \limits_1^2", r"\frac{a}{b}"] {
            let strict = crate::layout(valid, true).unwrap();
            let tol = layout_tolerant(valid, true, "#dc2626").unwrap();
            assert_eq!(tol.status, ToleranceStatus::Exact, "`{valid}`");
            assert!(tol.diagnostics.is_empty());
            assert!(Arc::ptr_eq(&strict, &tol.layout));
        }
    }

    #[test]
    fn valid_symbols_survive_a_later_incomplete_token() {
        let partial = layout_tolerant(r"\theta + \lambda + \frac{1}{", true, "#dc2626").unwrap();
        assert_eq!(partial.status, ToleranceStatus::Repaired);
        assert!(partial.diagnostics.iter().all(|d| d.code != RecoveryCode::UnknownCommand));
    }

    #[test]
    fn maps_every_recovery_kind_and_keeps_utf8_spans() {
        let cases: &[(&str, RecoveryCode)] = &[
            (r"a + \fr", RecoveryCode::UnknownCommand),
            (r"\frac{1", RecoveryCode::UnclosedBrace),
            (r"a + } + b", RecoveryCode::UnmatchedCloseBrace),
            (r"\sqrt[", RecoveryCode::MissingCommandArg),
            (r"\text{\frac{1}{2}}", RecoveryCode::ModeIncompatible),
            (r"x^", RecoveryCode::InvalidScript),
            (r"\left(\frac{a}{b}", RecoveryCode::UnclosedLeftDelim),
            (r"x + \right)", RecoveryCode::UnmatchedRightDelim),
            (r"\begin{aligned} a &= 1 \\ b &=", RecoveryCode::UnclosedEnvironment),
            (r"\begin{array}{cc} 1 & 2 & 3 \end{array}", RecoveryCode::TableStructure),
            (r"a \over b \over c", RecoveryCode::MisplacedModifier),
            ("中文 \\foo 😀", RecoveryCode::UnknownCommand),
        ];
        for &(src, code) in cases {
            let res = layout_tolerant(src, true, "#dc2626").unwrap_or_else(|e| panic!("`{src}`: {e}"));
            assert_eq!(res.status, ToleranceStatus::Repaired, "`{src}`");
            assert!(res.layout.width > 0.0);
            assert!(res.diagnostics.iter().any(|d| d.code == code), "`{src}`: {:?}", res.diagnostics);
            for d in res.diagnostics.iter() {
                assert!(src.is_char_boundary(d.span.start) && src.is_char_boundary(d.span.end) && d.span.end <= src.len());
                assert!(!d.message.trim().is_empty(), "`{src}`: empty message on {d:?}");
            }
        }
    }

    #[test]
    fn hard_resource_limits_still_error() {
        let deep = format!("{}x{}", "{".repeat(40), "}".repeat(40));
        assert!(layout_tolerant(&deep, true, "#dc2626").is_err());
    }

    #[test]
    fn typing_prefixes_never_evict_the_primary_cache() {
        let sentinel_src = r"\int_0^\infty e^{-x^2}\,dx = \frac{\sqrt{\pi}}{2}";
        let before = crate::layout(sentinel_src, true).unwrap();
        let formula =
            r"\begin{aligned}\frac{1}{1-\frac13\mathrm{e}^{\mathrm{i}\theta}}&=\left(1-\frac13\cos\theta\right)^2\\&=\sqrt{x}\end{aligned}";
        for (i, c) in formula.char_indices() {
            let prefix = &formula[..i + c.len_utf8()];
            // An empty `aligned` body is valid KaTeX and legitimately zero-width, so only require a sane layout.
            let laid = layout_tolerant(prefix, true, "#dc2626").unwrap_or_else(|e| panic!("`{prefix}`: {e}")).layout;
            assert!(laid.width.is_finite() && laid.width >= 0.0, "`{prefix}`");
        }
        assert!(Arc::ptr_eq(&before, &crate::layout(sentinel_src, true).unwrap()));
    }

    #[test]
    fn repaired_formulas_without_visible_red_tokens_still_capture_parse_error_messages() {
        for broken in [r"\frac{a}{b", r"\frac{a}", r"\frac a}{b}", r"\left( x + 1", r"\begin{aligned} a &= 1"] {
            let res = layout_tolerant(broken, true, "#dc2626").unwrap_or_else(|e| panic!("`{broken}`: {e}"));
            assert_eq!(res.status, ToleranceStatus::Repaired, "`{broken}`");
            assert!(!res.diagnostics.is_empty(), "`{broken}` should emit diagnostics");
            assert!(res.diagnostics.iter().all(|d| !d.message.trim().is_empty()), "`{broken}`: {:?}", res.diagnostics);
        }

        for valid in [r"\frac12", r"\frac{a}{b}"] {
            let res = layout_tolerant(valid, true, "#dc2626").unwrap_or_else(|e| panic!("`{valid}`: {e}"));
            assert_eq!(res.status, ToleranceStatus::Exact, "`{valid}`");
            assert!(res.diagnostics.is_empty(), "`{valid}`: {:?}", res.diagnostics);
        }
    }
}
