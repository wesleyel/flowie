use std::sync::Arc;

use gpui::{
    px, size, App, Bounds, Element, ElementId, GlobalElementId, Hsla, InspectorElementId, LayoutId, Pixels, SharedString, Style, TextRun,
    Window,
};

use crate::{MathFontChoice, MathLayout};

/// A GPUI element that renders one LaTeX formula.
///
/// On parse or layout errors, it renders the raw source string in red so the user can see what
/// to fix. Requires the `gpui` feature.
pub struct MathElement {
    source: SharedString,
    display: bool,
    font_size: Option<Pixels>,
    font_choice: MathFontChoice,
    color: Option<Hsla>,
    layout: Option<Result<Arc<MathLayout>, String>>,
}

/// Create a [`MathElement`] for `source` (without `$` delimiters).
///
/// Pass `display = true` for display-style math (`$$...$$`) or `false` for inline math (`$...$`).
/// Requires the `gpui` feature.
pub fn math(source: impl Into<SharedString>, display: bool) -> MathElement {
    MathElement { source: source.into(), display, font_size: None, font_choice: MathFontChoice::Classic, color: None, layout: None }
}

impl MathElement {
    /// Override the font size used for layout and painting. Defaults to the current GPUI text style.
    pub fn font_size(mut self, size: Pixels) -> Self {
        self.font_size = Some(size);
        self
    }

    /// Choose the mathematical typeface for layouts that are not supplied
    /// with with_layout(). Precomputed scenes retain their actual resolved font.
    pub fn font_choice(mut self, choice: MathFontChoice) -> Self {
        self.font_choice = choice;
        self
    }

    /// Override the foreground color. Defaults to the current GPUI text style color.
    pub fn color(mut self, color: Hsla) -> Self {
        self.color = Some(color);
        self
    }

    /// Reuse a pre-queried layout result so the element does not lock the cache again.
    pub fn with_layout(mut self, layout: Result<Arc<MathLayout>, String>) -> Self {
        self.layout = Some(layout);
        self
    }
}

pub enum MathState {
    Ok(Arc<MathLayout>, Pixels),
    Err { lines: Vec<Option<gpui::ShapedLine>>, line_height: Pixels },
}

fn split_source_lines(source: &str) -> Vec<&str> {
    let mut out = Vec::new();
    for chunk in source.split('\n') {
        let chunk = chunk.strip_suffix('\r').unwrap_or(chunk);
        out.extend(chunk.split('\r'));
    }
    out
}

impl Element for MathElement {
    type RequestLayoutState = MathState;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, MathState) {
        let text_style = window.text_style();
        let fs = self.font_size.unwrap_or_else(|| text_style.font_size.to_pixels(window.rem_size()));
        let mut style = Style::default();
        let laid = self.layout.take().unwrap_or_else(|| crate::layout_with_font(&self.source, self.display, self.font_choice));
        let state = match laid {
            Ok(layout) => {
                style.size = size(px(layout.width * f32::from(fs)), px(layout.total_height() * f32::from(fs))).map(Into::into);
                MathState::Ok(layout, fs)
            }
            Err(_) => {
                let line_height = if self.font_size.is_some() {
                    text_style.line_height.to_pixels(fs.into(), window.rem_size()).round()
                } else {
                    window.line_height()
                };
                let font = text_style.font();
                let mut shaped_lines = Vec::new();
                let mut max_width = px(0.);
                if !self.source.contains(['\n', '\r']) {
                    if self.source.is_empty() {
                        shaped_lines.push(None);
                    } else {
                        let run = TextRun {
                            len: self.source.len(),
                            font,
                            color: gpui::red(),
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let line = window.text_system().shape_line(self.source.clone(), fs, &[run], None);
                        max_width = line.width;
                        shaped_lines.push(Some(line));
                    }
                } else {
                    let raw_lines = split_source_lines(&self.source);
                    shaped_lines.reserve(raw_lines.len());
                    for line_str in raw_lines {
                        if line_str.is_empty() {
                            shaped_lines.push(None);
                        } else {
                            let run = TextRun {
                                len: line_str.len(),
                                font: font.clone(),
                                color: gpui::red(),
                                background_color: None,
                                underline: None,
                                strikethrough: None,
                            };
                            let shaped = window.text_system().shape_line(SharedString::from(line_str.to_owned()), fs, &[run], None);
                            max_width = max_width.max(shaped.width);
                            shaped_lines.push(Some(shaped));
                        }
                    }
                }
                let total_height = line_height * (shaped_lines.len().max(1) as f32);
                style.size = size(max_width, total_height).map(Into::into);
                MathState::Err { lines: shaped_lines, line_height }
            }
        };
        (window.request_layout(style, [], cx), state)
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        _bounds: Bounds<Pixels>,
        _state: &mut MathState,
        _window: &mut Window,
        _cx: &mut App,
    ) {
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut MathState,
        _prepaint: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) {
        let color = self.color.unwrap_or_else(|| window.text_style().color);
        match state {
            MathState::Ok(layout, fs) => crate::paint(layout, bounds.origin, *fs, color, window),
            MathState::Err { lines, line_height } => {
                let mut origin = bounds.origin;
                for line in lines {
                    if let Some(shaped) = line {
                        let _ = shaped.paint(origin, *line_height, gpui::TextAlign::Left, None, window, cx);
                    }
                    origin.y += *line_height;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_source_lines_handles_lf_crlf_cr_and_empty_lines() {
        assert_eq!(split_source_lines(""), vec![""]);
        assert_eq!(
            split_source_lines("\\begin{aligned}\r\na &= \\frac{1\n\nb &= 2\rc &= 3\n"),
            vec!["\\begin{aligned}", "a &= \\frac{1", "", "b &= 2", "c &= 3", ""]
        );
    }
}
