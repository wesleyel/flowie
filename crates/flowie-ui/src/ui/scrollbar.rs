//! Flowie's themed wrappers around [`scrollmap::gpui`] macOS overlay scrollbars.
//!
//! Put `scrollbar(..)` as the last child of a `relative()` box that has the
//! scrolling area's size (not inside the scrolling element itself), or wrap
//! the scroller in [`ScrollArea`].

use gpui::{prelude::*, AnyElement, App, ElementId, IntoElement, StyleRefinement, Window};
pub use scrollmap::gpui::{ScrollbarStyle, Source};
pub use scrollmap::ScrollModel;

use crate::ui::theme::{ActiveTheme, Theme};

fn scrollbar_style(theme: Theme) -> ScrollbarStyle {
    let style = ScrollbarStyle::for_dark(theme.dark);
    #[cfg(feature = "screenshots")]
    let style = style.with_on_animate(crate::ui::probe::animating);
    style
}

pub fn scrollbar(id: impl Into<ElementId>, source: impl Into<Source>, theme: Theme) -> impl IntoElement {
    scrollmap::gpui::scrollbar(id, source, scrollbar_style(theme))
}

/// A `relative` box holding `scroller` and its overlay scrollbar (`RenderOnce`).
#[derive(IntoElement)]
pub struct ScrollArea {
    id: ElementId,
    source: Source,
    scroller: AnyElement,
    style: StyleRefinement,
}

impl ScrollArea {
    pub fn new(id: impl Into<ElementId>, source: impl Into<Source>, scroller: impl IntoElement) -> Self {
        Self { id: id.into(), source: source.into(), scroller: scroller.into_any_element(), style: StyleRefinement::default() }
    }
}

impl Styled for ScrollArea {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for ScrollArea {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let mut base = scrollmap::gpui::ScrollArea::new(self.id, self.source, self.scroller, scrollbar_style(cx.theme()));
        base.style().refine(&self.style);
        base
    }
}
