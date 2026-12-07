use std::sync::Arc;

use gpui::{
    px, size, App, Bounds, Element, ElementId, GlobalElementId, Hsla, InspectorElementId, LayoutId, Pixels, SharedString, Style, TextRun,
    Window,
};

use crate::MathLayout;

/// A GPUI element that renders one LaTeX formula.
///
/// On parse or layout errors, it renders the raw source string in red so the user can see what
/// to fix. Requires the `gpui` feature.
pub struct MathElement {
    source: SharedString,
    display: bool,
    font_size: Option<Pixels>,
    color: Option<Hsla>,
    layout: Option<Result<Arc<MathLayout>, String>>,
}

/// Create a [`MathElement`] for `source` (without `$` delimiters).
///
/// Pass `display = true` for display-style math (`$$...$$`) or `false` for inline math (`$...$`).
/// Requires the `gpui` feature.
pub fn math(source: impl Into<SharedString>, display: bool) -> MathElement {
    MathElement { source: source.into(), display, font_size: None, color: None, layout: None }
}

impl MathElement {
    /// Override the font size used for layout and painting. Defaults to the current GPUI text style.
    pub fn font_size(mut self, size: Pixels) -> Self {
        self.font_size = Some(size);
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
    Err(gpui::ShapedLine),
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
        let laid = self.layout.take().unwrap_or_else(|| crate::layout(&self.source, self.display));
        let state = match laid {
            Ok(layout) => {
                style.size = size(px(layout.width * f32::from(fs)), px(layout.total_height() * f32::from(fs))).map(Into::into);
                MathState::Ok(layout, fs)
            }
            Err(_) => {
                let run = TextRun {
                    len: self.source.len(),
                    font: text_style.font(),
                    color: gpui::red(),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let line = window.text_system().shape_line(self.source.clone(), fs, &[run], None);
                style.size = size(line.width, window.line_height()).map(Into::into);
                MathState::Err(line)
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
            MathState::Err(line) => {
                let _ = line.paint(bounds.origin, window.line_height(), gpui::TextAlign::Left, None, window, cx);
            }
        }
    }
}
