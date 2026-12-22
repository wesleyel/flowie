//! Editable Rune fields accept InlineImage, while static text accepts a vector
//! child. Rasterize the same paint operations at high density. Only numeric
//! geometry and colours reach Rune's SVG renderer, never user-provided markup.
use super::vector::Label;
use rune::{Color, InlineImage, Pixels, Shape, SvgRasterOptions, shape::Op, svg_rgba_with_options, text::TextSystem};
use std::fmt::Write;

fn coordinates(svg: &mut String, points: &[[f32; 2]], closed: bool) -> Option<()> {
    if points.len() > 16_384 {
        return None;
    }
    svg.push('M');
    for [x, y] in points {
        write!(svg, "{x:.3} {y:.3} ").ok()?;
    }
    if closed {
        svg.push('Z');
    }
    Some(())
}

fn paint(svg: &mut String, property: &str, color: Color) -> Option<()> {
    let [r, g, b, _] = color.alpha(1.).premul_srgb(1.);
    let channel = |v: f32| (v.clamp(0., 1.) * 255.).round() as u8;
    write!(svg, " {property}=\"#{:02x}{:02x}{:02x}\" opacity=\"{:.3}\"/>", channel(r), channel(g), channel(b), color.a).ok()
}

fn vectors(shape: &Shape, width: f32, height: f32, scale: f32) -> Option<(u32, u32, Vec<u8>)> {
    if shape.is_empty() {
        let w = (width * scale) as u32;
        let h = (height * scale) as u32;
        return Some((w, h, vec![0; (w * h * 4) as usize]));
    }
    let mut svg = format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}">"#);
    for op in &shape.ops {
        match op {
            Op::FillCompound { contours, color, .. } => {
                svg.push_str("<path d=\"");
                for points in contours {
                    coordinates(&mut svg, points, true)?;
                }
                svg.push('"');
                paint(&mut svg, "fill", *color)?;
            }
            Op::Stroke { points, closed, color, width, .. } => {
                write!(svg, "<path stroke-width=\"{width}\" stroke-linecap=\"round\" stroke-linejoin=\"round\" fill=\"none\" d=\"").ok()?;
                coordinates(&mut svg, points, *closed)?;
                svg.push('"');
                paint(&mut svg, "stroke", *color)?;
            }
            Op::Rect { rect: [x, y, w, h], color, .. } => {
                write!(svg, "<rect x=\"{x}\" y=\"{y}\" width=\"{w}\" height=\"{h}\"").ok()?;
                paint(&mut svg, "fill", *color)?;
            }
            _ => return None,
        }
        if svg.len() > 512 * 1024 {
            return None;
        }
    }
    svg.push_str("</svg>");
    let options = SvgRasterOptions::new((width.max(height) * scale).ceil() as u32);
    svg_rgba_with_options(svg.as_bytes(), &options).ok()
}

// CJK text has no KaTeX outlines. Use the host's Rune fallback fonts, with
// the same glyph origins and sizes as the static inline child. Never put
// arbitrary LaTeX or labels through an XML text node.
fn labels(target: &mut [u8], w: u32, h: u32, scale: f32, labels: &[Label]) -> Option<()> {
    let mut fonts = TextSystem::for_child_surface();
    fonts.begin_frame();
    let mut quads = Vec::new();
    let mut mask = Vec::new();
    for label in labels {
        quads.clear();
        fonts.glyphs(&label.text, label.style, scale, label.top_left.map(|v| v * scale), &mut quads);
        if quads.is_empty() {
            return None;
        }
        let ink = label.ink.alpha(1.).premul_srgb(1.);
        for quad in &quads {
            let (cols, rows) = fonts.copy_glyph_mask(quad, &mut mask)?;
            let left = quad.rect[0].round() as i32;
            let top = quad.rect[1].round() as i32;
            for y in 0..rows {
                let row = top + y as i32;
                if !(0..h as i32).contains(&row) {
                    continue;
                }
                for x in 0..cols {
                    let col = left + x as i32;
                    if !(0..w as i32).contains(&col) {
                        continue;
                    }
                    let alpha = *mask.get((y * cols + x) as usize)? as f32 / 255. * label.ink.a;
                    if alpha <= 0. {
                        continue;
                    }
                    let i = ((row as u32 * w + col as u32) * 4) as usize;
                    let pixel = target.get_mut(i..i + 4)?;
                    let under = (1. - alpha) * pixel[3] as f32 / 255.;
                    for c in 0..3 {
                        pixel[c] = ((ink[c] * 255. * alpha + pixel[c] as f32 * under) / (alpha + under)).round() as u8;
                    }
                    pixel[3] = ((alpha + under) * 255.).round() as u8;
                }
            }
        }
    }
    Some(())
}

pub(super) fn inline(shape: &Shape, text: &[Label], width: f32, height: f32, baseline: f32) -> Option<(InlineImage, usize)> {
    let scale = if width * height <= 16_384. { 3. } else { 2. };
    if width.max(height) > 1024. || width * height * scale * scale > 262_144. {
        return None;
    }
    let (w, h, mut data) = vectors(shape, width, height, scale)?;
    if !text.is_empty() {
        labels(&mut data, w, h, scale, text)?;
    }
    if !data.as_chunks::<4>().0.iter().any(|px| px[3] != 0) {
        return None;
    }
    let size = data.len();
    let image = InlineImage::new(Pixels::from_rgba(w, h, data), width, baseline, height - baseline);
    Some((image, size))
}
