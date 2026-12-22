//! Convert RaTeX's em-space display list to Rune paths. All coordinates include
//! the same padding and use positive y downward, including glyph baselines.
use std::{cell::RefCell, collections::VecDeque, sync::Arc};

use mathglyph::{DisplayItem, MathLayout, PathCommand};
use rune::{Color, El, InlineImage, LineCap, Path, Shape, TextStyle, canvas, text};

const PAD: f32 = 2.;
pub(super) const MAX_SOURCE: usize = 4096;
const MAX_DRAW_BYTES: usize = 2 << 20;
const CACHE_BYTES: usize = 6 << 20;

#[derive(Clone)]
pub(super) struct Drawing {
    pub element: El,
    pub width: f32,
    pub height: f32,
    pub baseline: f32,
    pub image: Option<InlineImage>,
}

struct Cached {
    layout: Arc<MathLayout>,
    em: f32,
    color: Color,
    struck: bool,
    drawing: Drawing,
    rasterized: bool,
    size: usize,
}

// The node stored here contains only paint data, never event handlers or a
// reference to the editor. El clones share the expensive immutable Shape.
#[derive(Default)]
pub(crate) struct Cache(RefCell<VecDeque<Cached>>);

pub(super) fn draw(cache: &Cache, source: &str, display: bool, size: f32, available: f32, color: Color, struck: bool) -> Option<Drawing> {
    prepare(cache, source, display, size, available, color, struck, false)
}

pub(super) fn input(
    cache: &Cache,
    source: &str,
    display: bool,
    size: f32,
    available: f32,
    color: Color,
    struck: bool,
) -> Option<InlineImage> {
    prepare(cache, source, display, size, available, color, struck, true)?.image
}

fn prepare(
    cache: &Cache,
    source: &str,
    display: bool,
    size: f32,
    available: f32,
    color: Color,
    struck: bool,
    raster: bool,
) -> Option<Drawing> {
    if source.trim().is_empty() || source.len() > MAX_SOURCE || !size.is_finite() || !available.is_finite() || available < 16. {
        return None;
    }
    // mathglyph already bounds parse depth and validates layout output. We also
    // cap the amount of drawing work allowed for any single preview.
    let layout = mathglyph::layout(source, display).ok()?;
    if layout.items().is_empty()
        || layout.items().len() > 768
        || !(0.001..=320.).contains(&layout.width)
        || !(0.001..=32.).contains(&layout.total_height())
        || !layout.height.is_finite()
    {
        return None;
    }
    let nominal = size.clamp(12., 42.) * if display { 1.18 } else { 1.04 };
    // Give long expressions a horizontal scroller before they become illegible.
    let fit = (available - PAD * 2.) / layout.width;
    let em = nominal.min(fit.max(13.)).min(540. / layout.total_height());
    {
        let mut entries = cache.0.borrow_mut();
        if let Some(i) = entries
            .iter()
            .position(|entry| Arc::ptr_eq(&entry.layout, &layout) && entry.em == em && entry.color == color && entry.struck == struck)
        {
            let hit = entries.remove(i)?;
            if !raster || hit.rasterized {
                let drawing = hit.drawing.clone();
                entries.push_back(hit);
                return Some(drawing);
            }
        }
    }

    let width = (layout.width * em + PAD * 2.).ceil();
    let height = (layout.total_height() * em + PAD * 2.).ceil();
    let baseline = (layout.height * em + PAD).clamp(0., height);
    let (mut shape, labels) = render(&layout, em, color)?;
    if struck {
        let y = (baseline - em * 0.27).clamp(0., height - 1.);
        shape = shape.rect([PAD, y, width - PAD * 2., 1.], color);
    }
    let mut bytes = shape.retained_bytes() + labels.len() * 512;
    if (shape.is_empty() && labels.is_empty()) || bytes > MAX_DRAW_BYTES {
        return None;
    }
    // Only the active native input needs an image. The preview remains sharp
    // vector geometry. Both share the same cache, metrics, colour and paths.
    let image = if raster {
        super::raster::inline(&shape, &labels, width, height, baseline).map(|(image, size)| {
            bytes += size;
            image
        })
    } else {
        None
    };
    let mut element = canvas(shape).size(width, height);
    for label in labels {
        element = element.child(label.element());
    }
    let drawing = Drawing { element, width, height, baseline, image };
    {
        let mut cache = cache.0.borrow_mut();
        let mut total = cache.iter().map(|entry| entry.size).sum::<usize>() + bytes;
        while total > CACHE_BYTES || cache.len() >= 96 {
            let Some(removed) = cache.pop_front() else { break };
            total -= removed.size;
        }
        cache.push_back(Cached { layout, em, color, struck, drawing: drawing.clone(), rasterized: raster, size: bytes });
    }
    Some(drawing)
}

fn tint(authored: &mathglyph::Color, base: Color) -> Color {
    let c = if authored.r == 0. && authored.g == 0. && authored.b == 0. {
        base
    } else {
        let channel = |n: f32| (255. * n.clamp(0., 1.)).round() as u8;
        Color::srgb_u8(channel(authored.r), channel(authored.g), channel(authored.b))
    };
    c.alpha(base.a * authored.a.clamp(0., 1.))
}

fn contour(commands: &[PathCommand], x: f64, y: f64, scale: f64, em: f32, budget: &mut usize) -> Option<Path> {
    *budget = budget.checked_sub(commands.len())?;
    let at = |dx: f64, dy: f64| {
        let pt = [PAD + (x + dx * scale) as f32 * em, PAD + (y + dy * scale) as f32 * em];
        pt.iter().all(|v| v.abs() <= 16_384.).then_some(pt)
    };
    let mut path = Path::new();
    for command in commands {
        path = match *command {
            PathCommand::MoveTo { x, y } => path.move_to(at(x, y)?),
            PathCommand::LineTo { x, y } => path.line_to(at(x, y)?),
            PathCommand::QuadTo { x1, y1, x, y } => path.quad_to(at(x1, y1)?, at(x, y)?),
            PathCommand::CubicTo { x1, y1, x2, y2, x, y } => path.cubic_to(at(x1, y1)?, at(x2, y2)?, at(x, y)?),
            PathCommand::Close => path.close(),
        };
    }
    Some(path)
}

pub(super) struct Label {
    pub text: String,
    pub style: TextStyle,
    pub top_left: [f32; 2],
    pub ink: Color,
}

impl Label {
    fn element(self) -> El {
        let side = self.style.line_height;
        text(self.text).font(self.style).absolute(self.top_left[0], self.top_left[1]).size(side, side).color(self.ink).selectable(false)
    }
}

fn render(layout: &MathLayout, em: f32, ink: Color) -> Option<(Shape, Vec<Label>)> {
    let mut budget = 32_768;
    let mut shape = Shape::with_capacity(layout.items().len());
    let mut labels = Vec::new();
    let pos = |v: f64| PAD + v as f32 * em;
    for item in layout.items() {
        match item {
            DisplayItem::GlyphPath { x, y, scale, font, char_code, color } => {
                let ch = char::from_u32(*char_code)?;
                if ch.is_whitespace() {
                    continue;
                }
                // RaTeX allocates one em for a system-font ideograph. Use Rune's
                // regular CJK fallback for labels without embedding a second face.
                if font == "CJK-Regular" {
                    let side = *scale as f32 * em;
                    if labels.len() >= 96 || !(1.0..=160.).contains(&side) {
                        return None;
                    }
                    let top = if *char_code >= 0x1f000 { 0.74 } else { 0.92 };
                    labels.push(Label {
                        text: ch.to_string(),
                        style: TextStyle::new(side * 0.94, 430.).lh(side),
                        top_left: [pos(*x), pos(*y) - side * top],
                        ink: tint(color, ink),
                    });
                    continue;
                }
                // Missing glyphs must leave the formula editable as source. A
                // missing symbol can change the meaning of a rendered equation.
                let outline = mathglyph::katex_glyph_outline(font, *char_code)?;
                let path = contour(&outline, *x, *y, *scale, em, &mut budget)?;
                shape = shape.fill_path(&path, tint(color, ink));
            }
            DisplayItem::Line { x, y, width, thickness, color, dashed } => {
                let h = (*thickness as f32 * em).max(1.);
                let y = pos(*y) - h / 2.;
                let w = *width as f32 * em;
                if !w.is_finite() || w > 16_384. {
                    return None;
                }
                let c = tint(color, ink);
                if *dashed {
                    let stride = 6. * h;
                    let count = (w / stride).ceil() as usize;
                    budget = budget.checked_sub(count)?;
                    for i in 0..count {
                        let dx = i as f32 * stride;
                        shape = shape.rect([pos(*x) + dx, y, (3. * h).min(w - dx), h], c);
                    }
                } else {
                    shape = shape.rect([pos(*x), y, w, h], c);
                }
            }
            DisplayItem::Rect { x, y, width, height, color } => {
                shape = shape.rect([pos(*x), pos(*y), *width as f32 * em, *height as f32 * em], tint(color, ink));
            }
            DisplayItem::Path { x, y, commands, fill, color } => {
                let path = contour(commands, *x, *y, 1., em, &mut budget)?;
                let c = tint(color, ink);
                shape = if *fill { shape.fill_path(&path, c) } else { shape.stroke_path(&path, 1., LineCap::Round, c) };
            }
        }
    }
    Some((shape, labels))
}
