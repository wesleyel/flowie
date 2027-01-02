//! Direct raster proof of actual mathglyph scenes. No SVG, font export,
//! contour serialization or temporary font files. On Windows the local
//! Cambria sample runs only if the installed face passed the capability
//! probe. --open-font-control checks the renderer using bundled open fonts.
//! This is a CPU/headless comparison, NOT native GPUI text hinting.
#[cfg(not(target_family = "wasm"))]
mod raster_proof {
    use mathglyph::{DisplayItem, MathFontChoice, MathLayout, PathCommand};
    use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, Rect, Stroke, Transform};

    const CASES: &[(&str, bool)] = &[
        (r"\rho=\frac{m}{V},\quad v^2-v_0^2=2as", false),
        (r"\int_0^1 x^2\,dx", true),
        (r"\frac{\partial^2u}{\partial x^2}+\frac{\partial^2u}{\partial y^2}=0", true),
        (r"\sqrt{a^2+b^2}+\sqrt[3]{x+1}", false),
        (r"\left(\begin{matrix}a&b\\c&d\end{matrix}\right)", true),
        (r"\hat{\theta}=\bar{x},\quad \alpha+\beta=\gamma", false),
    ];

    fn paint(color: Color) -> Paint<'static> {
        let mut p = Paint::default();
        p.set_color(color);
        p.anti_alias = true;
        p
    }

    fn rect(pix: &mut Pixmap, x: f64, y: f64, w: f64, h: f64, color: Color, dpr: f64) {
        if let Some(r) = Rect::from_xywh((x * dpr) as f32, (y * dpr) as f32, (w * dpr) as f32, (h * dpr) as f32) {
            pix.fill_rect(r, &paint(color), Transform::identity(), None);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn path(pix: &mut Pixmap, commands: &[PathCommand], ox: f64, oy: f64, scale: f64, dpr: f64, color: Color, fill: bool) {
        let fx = |x: f64| ((ox + x * scale) * dpr) as f32;
        let fy = |y: f64| ((oy + y * scale) * dpr) as f32;
        let mut path = PathBuilder::new();
        for command in commands {
            match *command {
                PathCommand::MoveTo { x, y } => path.move_to(fx(x), fy(y)),
                PathCommand::LineTo { x, y } => path.line_to(fx(x), fy(y)),
                PathCommand::QuadTo { x1, y1, x, y } => path.quad_to(fx(x1), fy(y1), fx(x), fy(y)),
                PathCommand::CubicTo { x1, y1, x2, y2, x, y } => path.cubic_to(fx(x1), fy(y1), fx(x2), fy(y2), fx(x), fy(y)),
                PathCommand::Close => path.close(),
            }
        }
        if let Some(path) = path.finish() {
            if fill {
                pix.fill_path(&path, &paint(color), FillRule::Winding, Transform::identity(), None);
            } else {
                let stroke = Stroke { width: dpr as f32, ..Default::default() };
                pix.stroke_path(&path, &paint(color), &stroke, Transform::identity(), None);
            }
        }
    }

    fn scene(pix: &mut Pixmap, layout: &MathLayout, ox: f64, oy: f64, em: f64, dpr: f64, color: Color) {
        for item in layout.items() {
            match item {
                DisplayItem::GlyphPath { x, y, scale, font, char_code, .. } => {
                    if let Some(outline) = mathglyph::glyph_outline(font, *char_code) {
                        // Contours are consumed only by the in-process rasterizer.
                        path(pix, &outline, ox + x * em, oy + y * em, em * scale, dpr, color, true);
                    } else {
                        assert_ne!(layout.font_choice(), MathFontChoice::CambriaMath, "selected local outline unavailable");
                    }
                }
                DisplayItem::Line { x, y, width, thickness, .. } => {
                    if let Some(span) = mathglyph::rule_raster_span(oy + y * em, thickness * em, dpr) {
                        rect(pix, ox + x * em, span.top, width * em, span.height, color, dpr);
                    }
                }
                DisplayItem::Rect { x, y, width, height, .. } => rect(pix, ox + x * em, oy + y * em, width * em, height * em, color, dpr),
                DisplayItem::Path { x, y, commands, fill, .. } => path(pix, commands, ox + x * em, oy + y * em, em, dpr, color, *fill),
            }
        }
    }

    fn label(pix: &mut Pixmap, text: &str, x: f64, y: f64, dpr: f64, color: Color) {
        let layout = mathglyph::layout(&format!(r"\text{{{text}}}"), false).unwrap();
        scene(pix, &layout, x, y, 13., dpr, color);
    }

    fn render(prefix: &str, selected: &[MathFontChoice], dpr: f64) {
        let mut column: f64 = 290.;
        let pad = 10.;
        let mut rows = Vec::new();
        for size in [14., 18.] {
            for &(source, display) in CASES {
                let layouts: Vec<_> = selected.iter().map(|&f| mathglyph::layout_with_font(source, display, f).unwrap()).collect();
                let height = layouts.iter().map(|l| f64::from(l.total_height()) * size).fold(0., f64::max).max(size);
                column = column.max(layouts.iter().map(|l| f64::from(l.width) * size + 22.).fold(0., f64::max));
                rows.push((size, height + 26., layouts));
            }
        }
        let width = pad * 2. + column * selected.len() as f64;
        let height = 66. + rows.iter().map(|row| row.1).sum::<f64>();
        let mut pix = Pixmap::new((width * dpr).ceil() as u32, (height * dpr).ceil() as u32).unwrap();
        let foreground = Color::from_rgba8(23, 35, 45, 255);
        let muted = Color::from_rgba8(86, 103, 113, 255);
        let fallback = Color::from_rgba8(143, 61, 35, 255);
        pix.fill(Color::from_rgba8(238, 241, 244, 255));
        label(&mut pix, "Flowie shared scenes - raster only (not native UI)", pad, 8., dpr, muted);
        for (i, f) in selected.iter().enumerate() {
            let x = pad + i as f64 * column;
            let name = match f {
                MathFontChoice::Classic => "KaTeX Classic",
                MathFontChoice::Stix => "STIX Two Math",
                MathFontChoice::CambriaMath => "Cambria Math (installed)",
            };
            rect(&mut pix, x, 31., column - 2., height - 37., Color::WHITE, dpr);
            label(&mut pix, name, x + 8., 37., dpr, foreground);
        }
        let mut y = 63.;
        for (size, row_height, layouts) in rows {
            for (i, layout) in layouts.iter().enumerate() {
                let x = pad + i as f64 * column;
                let h = f64::from(layout.total_height()) * size;
                let w = f64::from(layout.width) * size;
                let resolved = layout.font_choice() == selected[i];
                assert!(w < column - 12. && h <= row_height);
                scene(&mut pix, layout, x + ((column - w) / 2.).max(6.), y + 4., size, dpr, foreground);
                let caption = if resolved { format!("{size}px") } else { format!("{size}px - Classic fallback") };
                label(&mut pix, &caption, x + 8., y + row_height - 15., dpr, if resolved { muted } else { fallback });
            }
            y += row_height;
        }
        let file = format!("{prefix}-dpr{dpr:.0}.png");
        pix.save_png(file).unwrap();
    }

    pub fn main() {
        let args: Vec<_> = std::env::args().collect();
        let prefix = args.get(1).expect("usage: math_font_raster <output-prefix> [--open-font-control]");
        let control = args.get(2).is_some_and(|a| a == "--open-font-control");
        let mut selected = vec![MathFontChoice::Classic, MathFontChoice::Stix];
        if !control {
            if !MathFontChoice::CambriaMath.available() {
                println!("CAMBRIA_LOCAL unavailable; no raster comparison produced");
                return;
            }
            selected.push(MathFontChoice::CambriaMath);
        }
        for dpr in [1., 2.] {
            render(prefix, &selected, dpr);
        }
        if !control {
            println!("CAMBRIA_LOCAL comparison PNG pixels only (DPR 1 and 2)");
        }
    }
}

#[cfg(not(target_family = "wasm"))]
fn main() {
    raster_proof::main()
}
#[cfg(target_family = "wasm")]
fn main() {}
