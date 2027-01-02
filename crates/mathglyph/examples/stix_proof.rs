//! Headless proof and size/performance harness for the real MathLayout scenes.
//! No Typst, browser, generated image, or separate formula renderer is used.
//! SVG paths come from the actual mathglyph display items and font outlines.
use mathglyph::{DisplayItem, MathLayout, PathCommand};
use std::{fmt::Write as _, sync::Arc, time::Instant};
const SAMPLES: &[(&str, bool)] = &[
    (r"x_i,l,1,I,O,0,\alpha,\beta,\rho,\nu", false),
    (r"v^2-v_0^2=2as,\quad E=\frac{1}{2}mv^2", false),
    (r"\frac{\partial^2u}{\partial t^2}=c^2\frac{\partial^2u}{\partial x^2}", true),
    (r"\sum_{n=1}^{\infty}\frac{1}{n^2}=\frac{\pi^2}{6}", true),
    (r"\left(\frac{1+\sqrt{a^2+b^2}}{x_i^{n+1}}\right)^2", true),
    (r"\mathbb{R},\ \mathcal{L},\ \mathbf{F}", false),
    (r"\int_0^1 x^2\,dx", true),
    (r"\left(\begin{matrix}a&b\\c&d\end{matrix}\right)", true),
];
const TALL: (&str, bool) = (r"\left(\begin{matrix}a\\b\\c\\d\\e\\f\\g\\h\\i\\j\end{matrix}\right)", true);

fn laid(source: &str, display: bool, stix: bool) -> (Arc<MathLayout>, bool) {
    #[cfg(feature = "experimental-stix")]
    if stix {
        let result = mathglyph::layout_stix(source, display).unwrap();
        let exact = result.fallback.is_none();
        return (result.layout, exact);
    }
    let _ = stix;
    (mathglyph::layout(source, display).unwrap(), false)
}
fn paths(out: &mut String, commands: &[PathCommand]) {
    for c in commands {
        match *c {
            PathCommand::MoveTo { x, y } => write!(out, "M{x:.5} {y:.5} ").unwrap(),
            PathCommand::LineTo { x, y } => write!(out, "L{x:.5} {y:.5} ").unwrap(),
            PathCommand::QuadTo { x1, y1, x, y } => write!(out, "Q{x1:.5} {y1:.5} {x:.5} {y:.5} ").unwrap(),
            PathCommand::CubicTo { x1, y1, x2, y2, x, y } => write!(out, "C{x1:.5} {y1:.5} {x2:.5} {y2:.5} {x:.5} {y:.5} ").unwrap(),
            PathCommand::Close => out.push_str("Z "),
        }
    }
}
fn rectangle(out: &mut String, x: f64, y: f64, w: f64, h: f64, fill: &str) {
    write!(out, r#"<rect x="{x:.5}" y="{y:.5}" width="{w:.5}" height="{h:.5}" fill="{fill}"/>"#).unwrap();
}
fn text(out: &mut String, x: f64, y: f64, size: f64, fill: &str, weight: u32, body: &str) {
    write!(out, r#"<text x="{x}" y="{y}" font-family="DejaVu Sans" font-size="{size}" font-weight="{weight}" fill="{fill}">{body}</text>"#)
        .unwrap();
}
fn scene(out: &mut String, layout: &MathLayout, ox: f64, oy: f64, fs: f64, dpr: f64, fg: &str) {
    for item in layout.items() {
        match item {
            DisplayItem::GlyphPath { x, y, scale, font, char_code, .. } => {
                if let Some(commands) = mathglyph::glyph_outline(font, *char_code) {
                    let (gx, gy, k) = (ox + fs * x, oy + fs * y, scale * fs);
                    write!(out, r#"<path transform="translate({gx:.5} {gy:.5}) scale({k:.5})" fill="{fg}" d=""#).unwrap();
                    paths(out, &commands);
                    out.push_str("\"/>");
                }
            }
            DisplayItem::Line { x, y, width, thickness, .. } => {
                if let Some(span) = mathglyph::rule_raster_span(oy + fs * y, fs * thickness, dpr) {
                    rectangle(out, ox + fs * x, span.top, fs * width, span.height, fg);
                }
            }
            DisplayItem::Rect { x, y, width, height, .. } => rectangle(out, ox + fs * x, oy + fs * y, fs * width, fs * height, fg),
            DisplayItem::Path { x, y, commands, fill, .. } => {
                let (gx, gy) = (ox + fs * x, oy + fs * y);
                write!(out, r#"<path transform="translate({gx:.5} {gy:.5}) scale({fs:.5})" "#).unwrap();
                if *fill {
                    write!(out, r#"fill="{fg}" "#).unwrap();
                } else {
                    write!(out, r#"fill="none" stroke="{fg}" stroke-width="{}" "#, 1. / fs).unwrap();
                }
                out.push_str("d=\"");
                paths(out, commands);
                out.push_str("\"/>");
            }
        }
    }
}
fn proof(path: &str, dpr: f64) {
    let width = 1160.;
    let cx0 = 104.;
    let cw = (width - cx0 - 25. - 3. * 3.) / 4.;
    let mut content = String::new();
    text(&mut content, 25., 31., 13., "#516879", 700, "FLOWIE  /  REAL MATHGLYPH PROTOTYPE");
    text(&mut content, 25., 60., 24., "#203040", 700, "KaTeX → STIX Two Math");
    text(
        &mut content,
        25.,
        83.,
        12.,
        "#536778",
        400,
        "Same RaTeX parser, real MathLayout scenes, font-specific MATH metrics and glyph IDs.",
    );
    text(
        &mut content,
        25.,
        101.,
        12.,
        "#536778",
        400,
        "Headless vector raster comparison (not a native GPUI/UIKit hinting or device screenshot).",
    );
    text(
        &mut content,
        25.,
        119.,
        12.,
        "#536778",
        400,
        &format!("DPR {dpr}  |  Compare the delivered raster at 100%  |  Thin rules use the existing #78 pixel snapping helper."),
    );
    let cols = [
        ("KaTeX / light", "#fffefb", "#17212a"),
        ("STIX / light", "#fffefb", "#17212a"),
        ("KaTeX / dark", "#222832", "#e9edf2"),
        ("STIX / dark", "#222832", "#e9edf2"),
    ];
    let mut y = 133.;
    for (j, (name, _, _)) in cols.iter().enumerate() {
        let xx = cx0 + j as f64 * (cw + 3.);
        rectangle(&mut content, xx, y, cw, 31., if j % 2 == 1 { "#dceee5" } else { "#e4ebf0" });
        text(&mut content, xx + 10., y + 20., 13., "#283d4b", 700, name);
    }
    y += 34.;
    for (section, fs) in [12., 14., 16., 18., 14.].into_iter().enumerate() {
        let samples = if section == 4 { std::slice::from_ref(&TALL) } else { SAMPLES };
        let rows: Vec<_> = samples
            .iter()
            .map(|(s, d)| {
                let (base, _) = laid(s, *d, false);
                let (new, exact) = laid(s, *d, true);
                let height = (f64::from(base.total_height()).max(f64::from(new.total_height())) * fs + 10.).max(fs * 2.0);
                (base, new, exact, height)
            })
            .collect();
        let section_h = rows.iter().map(|r| r.3).sum::<f64>() + 2.;
        rectangle(&mut content, 25., y, cx0 - 28., section_h, "#e8edf1");
        text(&mut content, 36., y + 20., 16., "#203040", 700, &format!("{fs}px"));
        text(&mut content, 36., y + 35., 10., "#5f7584", 400, if section == 4 { "assembly" } else { "em size" });
        for (j, (_, bg, fg)) in cols.iter().enumerate() {
            let xx = cx0 + j as f64 * (cw + 3.);
            rectangle(&mut content, xx, y, cw, section_h, bg);
            let mut cy = y + 1.;
            for (base, new, exact, rh) in &rows {
                let lay = if j % 2 == 0 { base } else { new };
                let h = f64::from(lay.total_height()) * fs;
                let w = f64::from(lay.width) * fs;
                assert!(w < cw - 5., "Scene doesn't fit proof column");
                let ox = xx + (cw - w) / 2.;
                let oy = cy + (rh - h) / 2.;
                scene(&mut content, lay, ox, oy, fs, dpr, fg);
                if j % 2 == 1 && !exact {
                    text(&mut content, xx + 6., cy + 10., 8., "#d45a3d", 400, "KaTeX fallback");
                }
                rectangle(&mut content, xx + 8., cy + rh - 0.4, cw - 16., 0.4, if j >= 2 { "#39434e" } else { "#e5e8e7" });
                cy += rh;
            }
        }
        y += section_h + 4.;
    }
    text(
        &mut content,
        25.,
        y + 15.,
        11.,
        "#536778",
        400,
        "STIX is opt-in. Unsupported formulas and partially typed input fall back whole-formula to existing KaTeX.",
    );
    text(
        &mut content,
        25.,
        y + 32.,
        11.,
        "#536778",
        400,
        "Fonts: original Flowie KaTeX faces + official STIX Two Math 2.13 b171 (OFL 1.1), no proprietary fonts.",
    );
    let h = (y + 46.).ceil();
    let mut svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{h}" viewBox="0 0 {width} {h}">"#);
    rectangle(&mut svg, 0., 0., width, h, "#f3f5f7");
    svg.push_str(&content);
    svg.push_str("</svg>");
    std::fs::write(path, svg).unwrap();
    println!("proof {path}: logical {width} x {h}, DPR {dpr}");
}

// This mode keeps row geometry identical before and after a layout change,
// so a comparison sheet can juxtapose actual old/new raster columns.
fn integrals(path: &str, dpr: f64, phase: &str) {
    let samples = [
        ("Integral / inline", r"\int_0^1 x^2\,dx", false, 2.0),
        ("Integral / display", r"\int_0^1 x^2\,dx", true, 3.3),
        ("Double / inline", r"\iint_a^b f", false, 2.0),
        ("Double / display", r"\iint_a^b f", true, 3.3),
        ("Triple / display", r"\iiint_a^b f", true, 3.3),
        ("Contour / inline", r"\oint_a^b f", false, 2.0),
        ("Contour / display", r"\oint_a^b f", true, 3.3),
        ("Surface contour", r"\oiint_a^b f", true, 3.3),
        ("Explicit limits / inline", r"\int\limits_0^1 f", false, 3.4),
        ("Explicit limits / display", r"\int\limits_0^1 f", true, 4.9),
        ("Explicit nolimits", r"\int\nolimits_0^1 f", true, 3.3),
        ("Wide side bounds", r"\int_{x=-\infty}^{x=+\infty} f", true, 3.3),
    ];
    let width = 900.;
    let left = 210.;
    let col = 330.;
    let second = left + col + 4.;
    let mut y = 113.;
    let mut o = String::new();
    text(&mut o, 20., 28., 23., "#203040", 700, "Flowie / integral limits: real MathLayout");
    text(&mut o, 20., 49., 12., "#536778", 400, &format!("DPR {dpr}; exact em sizes; headless outlines (not native hinting)."));
    text(&mut o, 20., 67., 12., "#536778", 400, "The same RaTeX input is laid out with KaTeX and OpenType STIX. No font substitution.");
    text(
        &mut o,
        20.,
        85.,
        12.,
        "#536778",
        400,
        "Each section shows actual 12, 14, 16, 18 px typography. Side/stacked scripts are distinguished.",
    );
    rectangle(&mut o, left, y - 25., col, 25., "#e4eaf0");
    text(&mut o, left + 10., y - 8., 14., "#263747", 700, "KaTeX / current release");
    rectangle(&mut o, second, y - 25., col, 25., "#dbece5");
    text(&mut o, second + 10., y - 8., 14., "#263747", 700, &format!("STIX / {phase}"));
    for fs in [12., 14., 16., 18.] {
        rectangle(&mut o, 20., y, 844., 26., "#e5ebf0");
        text(&mut o, 29., y + 17., 16., "#203040", 700, &format!("{fs}px"));
        y += 29.;
        for (label, source, display, factor) in samples {
            let (base, _) = laid(source, display, false);
            let (alt, use_stix) = laid(source, display, true);
            let height = fs * factor + 8.;
            assert!(
                f64::from(base.total_height()) * fs <= height - 2. && f64::from(alt.total_height()) * fs <= height - 2.,
                "integral row too small: {source}"
            );
            rectangle(&mut o, 20., y, left - 23., height, "#e8edf1");
            text(&mut o, 29., y + height / 2. + 4., 11., "#33475b", 400, label);
            for (x, layout) in [(left, &base), (second, &alt)] {
                rectangle(&mut o, x, y, col, height, "#fffefb");
                let w = f64::from(layout.width) * fs;
                let h = f64::from(layout.total_height()) * fs;
                assert!(w < col - 20.);
                scene(&mut o, layout, x + (col - w) / 2., y + (height - h) / 2., fs, dpr, "#17212a");
            }
            if !use_stix {
                text(&mut o, second + 5., y + 11., 9., "#bd4428", 700, "KaTeX fallback");
            }
            y += height + 2.;
        }
    }
    let height = (y + 8.).ceil();
    let mut svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}">"#);
    rectangle(&mut svg, 0., 0., width, height, "#f3f5f7");
    svg.push_str(&o);
    svg.push_str("</svg>");
    std::fs::write(path, svg).unwrap();
    println!("integral comparison {phase}: {width}x{height} logical pixels, DPR {dpr}");
}

fn bench() {
    #[cfg(feature = "experimental-stix")]
    let modes = [false, true];
    #[cfg(not(feature = "experimental-stix"))]
    let modes = [false];
    for use_stix in modes {
        let mode = if use_stix { "stix" } else { "katex" };
        let mut cold = Vec::new();
        let mut warm = Vec::new();
        let mut fallbacks = 0;
        let inputs: Vec<_> = (0..400)
            .map(|i| {
                let (src, d) = SAMPLES[i % SAMPLES.len()];
                (format!("{src}+{i}"), d)
            })
            .collect();
        // Prime the single font parse and the existing symbol tables; timings are cache misses, not process start.
        let _ = laid("x+1", false, use_stix);
        for (src, d) in &inputs {
            let time = Instant::now();
            let (result, exact) = laid(src, *d, use_stix);
            std::hint::black_box(result);
            cold.push(time.elapsed().as_nanos());
            if use_stix && !exact {
                fallbacks += 1;
            }
        }
        for _ in 0..8 {
            for (src, d) in &inputs {
                let time = Instant::now();
                let (result, _) = laid(src, *d, use_stix);
                std::hint::black_box(result);
                warm.push(time.elapsed().as_nanos());
            }
        }
        cold.sort_unstable();
        warm.sort_unstable();
        let percentile = |v: &[u128], pct: usize| v[(v.len() - 1) * pct / 100] as f64 / 1000.;
        println!(
            "{mode}: n={} cold p50={:.2}us p95={:.2}us; warm n={} p50={:.3}us p95={:.3}us; fallback={fallbacks}",
            cold.len(),
            percentile(&cold, 50),
            percentile(&cold, 95),
            warm.len(),
            percentile(&warm, 50),
            percentile(&warm, 95)
        );
    }
}
fn main() {
    let a: Vec<_> = std::env::args().collect();
    if a.get(1).is_some_and(|s| s == "bench") {
        bench();
    } else if a.get(1).is_some_and(|s| s == "integrals") {
        let output = a.get(2).expect("output.svg");
        let dpr: f64 = a.get(3).expect("DPR").parse().unwrap();
        let phase = a.get(4).map(String::as_str).unwrap_or("refined");
        integrals(output, dpr, phase);
    } else {
        let output = a.get(1).expect("usage: stix_proof <output.svg> <dpr> | bench");
        let dpr: f64 = a.get(2).expect("DPR").parse().unwrap();
        assert!(dpr.is_finite() && dpr > 0.);
        if !cfg!(feature = "experimental-stix") {
            eprintln!("Control build: both panels contain KaTeX; enable experimental-stix for a comparative proof.");
        }
        proof(output, dpr);
    }
}
