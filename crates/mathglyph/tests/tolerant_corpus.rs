use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use mathglyph::{layout, layout_tolerant, Color, DisplayItem, MathLayout, ToleranceStatus};

const CORPORA_TSV: &str = include_str!("fixtures/public_corpora.tsv");

struct CorpusEntry {
    dataset: &'static str,
    tex: String,
}

fn unescape_tsv_tex(escaped: &str) -> String {
    let mut out = String::with_capacity(escaped.len());
    let mut chars = escaped.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('\\') => out.push('\\'),
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn load_corpora() -> Vec<CorpusEntry> {
    let mut out = Vec::new();
    for line in CORPORA_TSV.lines() {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((ds, esc)) = line.split_once('\t') else { continue };
        let dataset: &'static str = match ds {
            "katex_ss" => "katex_ss",
            "katex_spec_valid" => "katex_spec_valid",
            "katex_spec_invalid" => "katex_spec_invalid",
            "ratex_golden" => "ratex_golden",
            _ => "other",
        };
        out.push(CorpusEntry { dataset, tex: unescape_tsv_tex(esc) });
    }
    assert!(out.len() >= 1500, "expected >= 1500 formulas in public corpora, got {}", out.len());
    out
}

fn assert_result_invariants(input: &str, res: &Result<mathglyph::TolerantLayout, String>) {
    if let Ok(tol) = res {
        assert!(tol.layout.width.is_finite(), "non-finite width for `{input}`");
        assert!(tol.layout.height.is_finite(), "non-finite height for `{input}`");
        assert!(tol.layout.depth.is_finite(), "non-finite depth for `{input}`");
        assert!(tol.layout.width >= 0.0, "negative width {} for `{input}`", tol.layout.width);
        match tol.status {
            ToleranceStatus::Exact => {
                assert!(!tol.has_repairs(), "Exact status must report has_repairs() == false for `{input}`");
                assert!(tol.diagnostics.is_empty(), "Exact status must have empty diagnostics for `{input}`");
            }
            ToleranceStatus::Repaired => {
                assert!(tol.has_repairs(), "Repaired status must report has_repairs() == true for `{input}`");
                assert!(!tol.diagnostics.is_empty(), "Repaired status must emit >= 1 diagnostic for `{input}`");
            }
        }
        for d in tol.diagnostics.iter() {
            assert!(
                d.span.start <= d.span.end
                    && d.span.end <= input.len()
                    && input.is_char_boundary(d.span.start)
                    && input.is_char_boundary(d.span.end),
                "invalid UTF-8 diagnostic span {:?} ({:?}) on input `{input}` (len {})",
                d.span,
                d.code,
                input.len()
            );
        }
    }
}

#[test]
fn public_corpora_exact_parity_and_adversarial_recovery() {
    let entries = load_corpora();
    let mut strict_valid = 0usize;
    let mut strict_invalid = 0usize;
    let mut recovered_invalid = 0usize;
    let mut unrecovered_samples: Vec<(String, String)> = Vec::new();

    for entry in &entries {
        // Call `layout_tolerant` BEFORE `layout` so Tier-1 primary cache hits do not mask
        // any difference between `tokens_have_unclosed_scopes` / `parse_sym_tokens` and `ratex_parser::parse`!
        let tol_res = layout_tolerant(&entry.tex, true, "#dc2626");
        assert_result_invariants(&entry.tex, &tol_res);
        let strict_res = layout(&entry.tex, true);

        match strict_res {
            Ok(strict_layout) => {
                strict_valid += 1;
                let tol = tol_res.unwrap_or_else(|e| {
                    panic!("[{}] strict `layout` succeeded on `{}`, but `layout_tolerant` failed: {e}", entry.dataset, entry.tex)
                });
                // KaTeX rejects every `katex_spec_invalid` entry, but RaTeX is more lenient for a few
                // (e.g. `\char` at EOF parses as U+0000). Tolerant mode may flag those as repaired.
                if entry.dataset == "katex_spec_invalid" {
                    continue;
                }
                assert_eq!(
                    tol.status,
                    ToleranceStatus::Exact,
                    "[{}] valid formula `{}` was falsely repaired with diagnostics {:?}",
                    entry.dataset,
                    entry.tex,
                    tol.diagnostics
                );
                assert_eq!(tol.layout.items().len(), strict_layout.items().len(), "item count mismatch on `{}`", entry.tex);
                assert!((tol.layout.width - strict_layout.width).abs() <= 1e-5, "width mismatch on `{}`", entry.tex);
                assert!((tol.layout.total_height() - strict_layout.total_height()).abs() <= 1e-5, "height mismatch on `{}`", entry.tex);
            }
            Err(_) => {
                strict_invalid += 1;
                match tol_res {
                    Ok(tol) => {
                        assert_eq!(tol.status, ToleranceStatus::Repaired);
                        recovered_invalid += 1;
                    }
                    Err(e) => {
                        if unrecovered_samples.len() < 15 {
                            unrecovered_samples.push((format!("[{}] {}", entry.dataset, entry.tex), e));
                        }
                    }
                }
            }
        }
    }

    let inv_ratio = if strict_invalid > 0 { recovered_invalid as f64 / strict_invalid as f64 } else { 1.0 };
    println!(
        "PARITY_SUMMARY total={} strict_valid={} (100% Exact parity) strict_invalid={} recovered_invalid={} ({:.1}%)",
        entries.len(),
        strict_valid,
        strict_invalid,
        recovered_invalid,
        inv_ratio * 100.0
    );
    if !unrecovered_samples.is_empty() {
        println!("Sample unrecovered adversarial formulas:");
        for (f, err) in &unrecovered_samples {
            println!("  - `{f}` -> {err}");
        }
    }
    assert!(strict_valid >= 1300, "expected >= 1300 valid formulas across corpora, got {strict_valid}");
    assert!(
        inv_ratio >= 0.75,
        "expected >= 75% recovery even on adversarial `not.toParse` error specs, got {recovered_invalid}/{strict_invalid} ({:.1}%)",
        inv_ratio * 100.0
    );
}

#[test]
fn public_corpora_all_typing_prefixes_stress() {
    let entries = load_corpora();

    #[derive(Default)]
    struct Stats {
        prefixes: usize,
        ok: usize,
        exact: usize,
        repaired: usize,
    }

    let mut by_ds: HashMap<&'static str, Stats> = HashMap::new();
    let mut failed_samples: Vec<(String, String)> = Vec::new();
    let t0 = Instant::now();

    // Only stress typing prefixes of formulas that themselves are valid in RaTeX (plus katex_ss),
    // and ALSO track katex_spec_invalid separately so we get clean per-dataset breakdowns!
    for entry in &entries {
        let full_is_valid = entry.dataset != "katex_spec_invalid" && layout(&entry.tex, true).is_ok();
        let bucket = if entry.dataset == "katex_spec_invalid" || !full_is_valid { "adversarial_or_unsupported" } else { entry.dataset };

        for (byte_i, ch) in entry.tex.char_indices() {
            let prefix = &entry.tex[..byte_i + ch.len_utf8()];
            if prefix.trim().is_empty() {
                continue;
            }
            let res = layout_tolerant(prefix, true, "#dc2626");
            assert_result_invariants(prefix, &res);

            let st = by_ds.entry(bucket).or_default();
            st.prefixes += 1;
            match res {
                Ok(tol) => {
                    st.ok += 1;
                    match tol.status {
                        ToleranceStatus::Exact => st.exact += 1,
                        ToleranceStatus::Repaired => st.repaired += 1,
                    }
                }
                Err(err) => {
                    if bucket != "adversarial_or_unsupported" && failed_samples.len() < 25 {
                        failed_samples.push((format!("[{bucket}] {prefix}"), err));
                    }
                }
            }
        }
    }

    let elapsed = t0.elapsed();
    let mut valid_total = 0usize;
    let mut valid_ok = 0usize;
    let mut all_total = 0usize;
    let mut all_ok = 0usize;

    for (ds, st) in &by_ds {
        let rate = st.ok as f64 / st.prefixes.max(1) as f64 * 100.0;
        println!(
            "PREFIX_DATASET {:28} prefixes={:6} ok={:6} ({:6.2}%) exact={:6} repaired={:6}",
            ds, st.prefixes, st.ok, rate, st.exact, st.repaired
        );
        all_total += st.prefixes;
        all_ok += st.ok;
        if *ds != "adversarial_or_unsupported" {
            valid_total += st.prefixes;
            valid_ok += st.ok;
        }
    }

    let valid_rate = valid_ok as f64 / valid_total.max(1) as f64;
    println!(
        "PREFIX_TOTAL all={}/{} ({:.2}%) valid_corpora={}/{} ({:.2}%) elapsed={:.2?} ({:.0} prefixes/sec)",
        all_ok,
        all_total,
        all_ok as f64 / all_total.max(1) as f64 * 100.0,
        valid_ok,
        valid_total,
        valid_rate * 100.0,
        elapsed,
        all_total as f64 / elapsed.as_secs_f64()
    );
    if !failed_samples.is_empty() {
        println!("Sample unrendered prefixes in valid corpora:");
        for (p, e) in &failed_samples {
            println!("  - `{}` -> {}", p.replace('\n', "\\n"), e);
        }
    }

    assert!(
        valid_rate >= 0.98,
        "expected >= 98.0% prefix render success across valid KaTeX & RaTeX corpora, got {valid_ok}/{valid_total} ({:.2}%)",
        valid_rate * 100.0
    );
}

#[test]
fn public_corpora_mid_formula_mutation_fuzz_stress() {
    let entries = load_corpora();
    let mut rng: u64 = 0x2026_1208_F04D_CAFE;
    let mut next_u64 = || -> u64 {
        rng ^= rng << 13;
        rng ^= rng >> 7;
        rng ^= rng << 17;
        rng
    };

    const INJECTIONS: &[&str] = &[r"\", r"\fr", "{", "}", "&", r"\\", "^", "_", r"\left(", r"\right)", "$", "#"];

    let mut total_mutations = 0usize;
    let mut rendered_mutations = 0usize;

    for entry in &entries {
        let char_offsets: Vec<usize> = entry.tex.char_indices().map(|(i, _)| i).chain(std::iter::once(entry.tex.len())).collect();
        if char_offsets.len() < 3 {
            continue;
        }

        // 3 interior slice-deletion mutations + 3 interior typo-injection mutations per formula (~9,000 mutations)
        for _ in 0..3 {
            let i1 = (next_u64() as usize) % char_offsets.len();
            let i2 = (next_u64() as usize) % char_offsets.len();
            let (a, b) = (char_offsets[i1.min(i2)], char_offsets[i1.max(i2)]);
            let mut deleted = String::with_capacity(entry.tex.len());
            deleted.push_str(&entry.tex[..a]);
            deleted.push_str(&entry.tex[b..]);
            if !deleted.trim().is_empty() {
                total_mutations += 1;
                let res = layout_tolerant(&deleted, true, "#dc2626");
                assert_result_invariants(&deleted, &res);
                if res.is_ok() {
                    rendered_mutations += 1;
                }
            }

            let cut = char_offsets[(next_u64() as usize) % char_offsets.len()];
            let inj = INJECTIONS[(next_u64() as usize) % INJECTIONS.len()];
            let mut injected = String::with_capacity(entry.tex.len() + inj.len());
            injected.push_str(&entry.tex[..cut]);
            injected.push_str(inj);
            injected.push_str(&entry.tex[cut..]);
            total_mutations += 1;
            let res = layout_tolerant(&injected, false, "#ef4444");
            assert_result_invariants(&injected, &res);
            if res.is_ok() {
                rendered_mutations += 1;
            }
        }
    }

    let rate = rendered_mutations as f64 / total_mutations.max(1) as f64;
    println!("FUZZ_SUMMARY mutations={} rendered={} ({:.2}%)", total_mutations, rendered_mutations, rate * 100.0);
    assert!(total_mutations >= 7000);
    assert!(
        rate >= 0.92,
        "expected >= 92% render recovery under random mid-formula deletions and injections, got {rendered_mutations}/{total_mutations} ({:.2}%)",
        rate * 100.0
    );
}

#[test]
fn multithreaded_throughput_and_cache_isolation_stress() {
    let entries = Arc::new(load_corpora());

    // Seed 16 committed sentinel formulas in Tier-1 primary cache and verify 8 concurrent threads
    // hammering thousands of transient `layout_tolerant` prefixes never evict any of them.
    let sentinels: Vec<(String, Arc<mathglyph::MathLayout>)> = (0..16)
        .map(|k| {
            let src = format!(r"\sum_{{i=1}}^{{{}}} \frac{{x^{k}}}{{{k}!}}", k + 10);
            let laid = layout(&src, true).unwrap();
            (src, laid)
        })
        .collect();

    let t0 = Instant::now();
    let total_ops: usize = std::thread::scope(|s| {
        let mut handles = Vec::new();
        for tid in 0..8usize {
            let entries = Arc::clone(&entries);
            handles.push(s.spawn(move || {
                let mut ops = 0usize;
                for (idx, entry) in entries.iter().enumerate() {
                    if idx % 8 != tid {
                        continue;
                    }
                    for (bi, ch) in entry.tex.char_indices().step_by(2) {
                        let prefix = &entry.tex[..bi + ch.len_utf8()];
                        if prefix.trim().is_empty() {
                            continue;
                        }
                        let res = layout_tolerant(prefix, tid % 2 == 0, "#dc2626");
                        assert_result_invariants(prefix, &res);
                        ops += 1;
                    }
                }
                ops
            }));
        }
        handles.into_iter().map(|h| h.join().expect("worker panicked")).sum()
    });
    let elapsed = t0.elapsed();

    for (src, before) in &sentinels {
        let after = layout(src, true).unwrap();
        assert!(Arc::ptr_eq(before, &after), "Tier-1 committed sentinel `{src}` was evicted during 8-thread tolerant stress!");
    }

    println!(
        "MT_STRESS_SUMMARY threads=8 total_ops={} elapsed={:.2?} throughput={:.0} ops/sec",
        total_ops,
        elapsed,
        total_ops as f64 / elapsed.as_secs_f64()
    );
}

const ERROR_COLOR: &str = "#dc2626";

fn is_error_red(c: &Color) -> bool {
    (c.r - 220.0 / 255.0).abs() < 0.01 && (c.g - 38.0 / 255.0).abs() < 0.01 && (c.b - 38.0 / 255.0).abs() < 0.01
}

/// `true` when nothing in the layout is drawn in a normal color, i.e. recovery gave up and the
/// whole formula came back as red text.
fn is_all_error_red(laid: &MathLayout) -> bool {
    !laid.items().is_empty()
        && laid.items().iter().all(|it| match it {
            DisplayItem::GlyphPath { color, .. }
            | DisplayItem::Line { color, .. }
            | DisplayItem::Rect { color, .. }
            | DisplayItem::Path { color, .. } => is_error_red(color),
        })
}

/// Rendering something is not enough: a single missing `}` in one table cell must leave the rest of
/// the formula typeset normally instead of turning everything red.
#[test]
fn deleting_a_closing_brace_keeps_the_rest_typeset() {
    let entries = load_corpora();
    let (mut mutations, mut degraded) = (0usize, Vec::new());
    for entry in &entries {
        if entry.dataset == "katex_spec_invalid" || !entry.tex.contains("\\begin{") || layout(&entry.tex, true).is_err() {
            continue;
        }
        for (at, _) in entry.tex.match_indices('}') {
            let mutated = format!("{}{}", &entry.tex[..at], &entry.tex[at + 1..]);
            mutations += 1;
            if let Ok(tol) = layout_tolerant(&mutated, true, ERROR_COLOR) {
                if is_all_error_red(&tol.layout) {
                    degraded.push(mutated);
                }
            }
        }
    }
    println!("BRACE_DELETION mutations={mutations} all_red={}", degraded.len());
    assert!(mutations > 300, "only {mutations} mutations");
    assert!(degraded.is_empty(), "{} of {mutations} turned fully red, first: {:#?}", degraded.len(), &degraded[..degraded.len().min(10)]);
}

/// Every input keeps recovery semantics when the user switches to the
/// experimental font. The unsupported subset falls back as a whole formula.
#[cfg(feature = "experimental-stix")]
#[test]
fn font_choice_corpus_is_geometry_safe_and_retains_legacy_recovery() {
    use mathglyph::{layout_stix_tolerant, MathFontChoice, STIX_GLYPH_FACE};
    let cases = load_corpora();
    let mut resolved = 0;
    let mut fallback = 0;
    let mut reasons: HashMap<String, usize> = HashMap::new();
    let mut hard_failures = 0;
    let mut mismatches = Vec::new();
    for entry in &cases {
        let selected = layout_stix_tolerant(&entry.tex, true, "#dc2626");
        let classic = layout_tolerant(&entry.tex, true, "#dc2626");
        match (selected, classic) {
            (Ok(selected), Ok(classic)) => {
                let result = selected.result;
                assert_result_invariants(&entry.tex, &Ok(result.clone()));
                if (result.status != classic.status || result.diagnostics.as_ref() != classic.diagnostics.as_ref()) && mismatches.len() < 12
                {
                    mismatches.push((
                        entry.tex.clone(),
                        result.status,
                        classic.status,
                        result.diagnostics.as_ref().to_vec(),
                        classic.diagnostics.as_ref().to_vec(),
                    ));
                }
                if let Some(reason) = selected.fallback {
                    fallback += 1;
                    *reasons.entry(reason).or_default() += 1;
                    assert_eq!(result.layout.font_choice(), MathFontChoice::Classic);
                    assert_eq!(result.layout.items().len(), classic.layout.items().len(), "fallback scene mismatch: {}", entry.tex);
                    assert!((result.layout.width - classic.layout.width).abs() <= 1e-5);
                    assert!((result.layout.total_height() - classic.layout.total_height()).abs() <= 1e-5);
                } else {
                    resolved += 1;
                    assert_eq!(result.layout.font_choice(), MathFontChoice::Stix);
                    assert!(
                        result.layout.items().iter().all(|item| match item {
                            DisplayItem::GlyphPath { font, char_code, .. } =>
                                font == STIX_GLYPH_FACE && mathglyph::glyph_outline(font, *char_code).is_some(),
                            _ => true,
                        }),
                        "missing or mixed STIX glyph in {}",
                        entry.tex
                    );
                }
            }
            (Err(_), Err(_)) => hard_failures += 1,
            (one, two) => panic!("selection changed recoverability for {}: {:?} vs {:?}", entry.tex, one.is_ok(), two.is_ok()),
        }
    }
    let mut reasons: Vec<_> = reasons.into_iter().collect();
    reasons.sort_unstable_by_key(|(_, count)| std::cmp::Reverse(*count));
    println!(
        "STIX_CORPUS total={} stix={} whole_classic={} hard_failures={} top_fallback={:?}",
        cases.len(),
        resolved,
        fallback,
        hard_failures,
        &reasons[..reasons.len().min(20)]
    );
    assert!(mismatches.is_empty(), "tolerance parity mismatches: {mismatches:?}");
}

/// Small, intentionally readable selection independent of the adversarial
/// compatibility corpus. Both inline and display modes must preserve the
/// meaning and recovery diagnostics of every *valid* formula. Print the
/// actual backend chosen; the documented fallback set is a regression gate
/// rather than a claim of exhaustive TeX coverage.
#[cfg(feature = "experimental-stix")]
#[test]
fn everyday_valid_math_font_coverage() {
    use mathglyph::{layout_stix_tolerant, MathFontChoice};
    let groups: &[(&str, &[&str])] = &[
        (
            "physics",
            &[
                r"v=\frac{s}{t}",
                r"\rho=\frac{m}{V}",
                r"G=mg",
                r"p=\frac{F}{S}",
                r"p=\rho gh",
                r"F_1L_1=F_2L_2",
                r"W=Fs\cos\theta",
                r"P=\frac{W}{t}",
                r"\eta=\frac{W_1}{W_0}",
                r"Q=cm\Delta t",
                r"I=\frac{U}{R}",
                r"R=R_1+R_2+\cdots",
                r"\frac{1}{R}=\frac{1}{R_1}+\frac{1}{R_2}+\cdots",
                r"W=UIt",
                r"P=UI",
                r"v=gt",
                r"x=v_0t",
                r"y=\frac12gt^2",
                r"v=v_0+at",
                r"v^2-v_0^2=2as",
                r"\omega=\frac{2\pi}{T}",
                r"a=\frac{v^2}{r}=\omega^2r",
                r"\vec{F}=m\vec{a}",
                r"E=mc^2",
                r"g=9.81\,\mathrm{m/s^2}",
                r"\Delta T=25\,\text{K}",
                r"\nabla\cdot\mathbf{E}=\frac{\rho}{\varepsilon_0}",
            ],
        ),
        (
            "calculus",
            &[
                r"\int_0^1 x^2\,dx=\frac13",
                r"\iint_D f(x,y)\,dx\,dy",
                r"\oint_C\mathbf{F}\cdot d\mathbf{r}=0",
                r"\int\limits_a^b f(x)\,dx",
                r"\int\nolimits_{-\infty}^{\infty}e^{-x^2}\,dx=\sqrt{\pi}",
                r"\frac{d}{dx}\sin x=\cos x",
                r"\frac{\partial^2u}{\partial x^2}+\frac{\partial^2u}{\partial y^2}=0",
                r"\lim_{x\to0}\frac{\sin x}{x}=1",
                r"\sum_{n=1}^{\infty}\frac{1}{n^2}=\frac{\pi^2}{6}",
                r"\prod_{k=1}^n k=n!",
                r"\sqrt[3]{x^2+1}",
                r"\left|\frac{x+1}{x-1}\right|",
            ],
        ),
        (
            "algebra",
            &[
                r"x=\frac{-b\pm\sqrt{b^2-4ac}}{2a}",
                r"\binom{n}{k}=\frac{n!}{k!(n-k)!}",
                r"(a+b)^2=a^2+2ab+b^2",
                r"\mathbb{R}^n",
                r"\mathbf{A}\mathbf{x}=\mathbf{b}",
                r"A=\begin{pmatrix}1&2\\3&4\end{pmatrix}",
                r"\det A=\begin{vmatrix}a&b\\c&d\end{vmatrix}=ad-bc",
                r"\mathbf{x}=\begin{bmatrix}x_1\\x_2\\x_3\end{bmatrix}",
                r"\langle u,v\rangle=\sum_{i=1}^{n}u_i v_i",
                r"\operatorname{rank}(A)\leq n",
                r"\mathcal{L}\{f(t)\}(s)",
            ],
        ),
        (
            "Greek accents statistics",
            &[
                r"\alpha+\beta=\gamma",
                r"\Gamma(z+1)=z\Gamma(z)",
                r"\varphi=\frac{1+\sqrt5}{2}",
                r"\hat{\theta}=\bar{x}",
                r"\dot{x}=\omega",
                r"\widehat{AB}",
                r"\tilde{x}\approx x",
                r"\overline{z}=a-bi",
                r"\bar{x}=\frac1n\sum_{i=1}^n x_i",
                r"\sigma^2=\frac1n\sum_{i=1}^n(x_i-\mu)^2",
                r"P(A\mid B)=\frac{P(A\cap B)}{P(B)}",
                r"\Pr(X\leq x)",
            ],
        ),
    ];
    let mut fallback = Vec::new();
    let mut count = 0;
    for (group, cases) in groups {
        let mut supported = 0;
        for &source in *cases {
            for display in [false, true] {
                count += 1;
                let classic = layout_tolerant(source, display, ERROR_COLOR).expect(source);
                assert_eq!(classic.status, ToleranceStatus::Exact, "invalid curated sample {source}");
                let chosen = layout_stix_tolerant(source, display, ERROR_COLOR).expect(source);
                assert_eq!(chosen.result.status, classic.status);
                assert!(chosen.result.diagnostics.is_empty());
                assert_result_invariants(source, &Ok(chosen.result.clone()));
                if let Some(reason) = chosen.fallback {
                    assert_eq!(chosen.result.layout.font_choice(), MathFontChoice::Classic);
                    assert!(Arc::ptr_eq(&chosen.result.layout, &classic.layout));
                    fallback.push((source, display, reason));
                } else {
                    assert_eq!(chosen.result.layout.font_choice(), MathFontChoice::Stix);
                    supported += 1;
                }
            }
        }
        println!("EVERYDAY {group}: {supported}/{} inline+display", cases.len() * 2);
    }
    println!("EVERYDAY total={count} stix={} whole_classic={} fallback={fallback:?}", count - fallback.len(), fallback.len());
    assert!(fallback.is_empty(), "everyday font coverage regressed: {fallback:?}");

    // Actual settings preview uses a two-expression row, not a mock image.
    let preview = r"\rho=\frac{m}{V},\quad v^2-v_0^2=2as";
    let selected = layout_stix_tolerant(preview, true, ERROR_COLOR).unwrap();
    assert!(selected.fallback.is_none());
    assert_eq!(selected.result.layout.font_choice(), MathFontChoice::Stix);
}
