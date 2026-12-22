//! Rune draws the desktop captions in our existing toolbars. Only the toolbar
//! directly underneath a control needs the space, never the entire document.
use crate::{Palette, State};
use rune::{Cx, El, Label, col};

pub(crate) const HEADER_HEIGHT: f32 = 52.;

pub(crate) fn labels(zh: bool) {
    rune::set_labels(move |label| match label {
        Label::Minimize if zh => Some("最小化".into()),
        Label::Maximize if zh => Some("最大化".into()),
        Label::Restore if zh => Some("还原".into()),
        Label::Close if zh => Some("关闭".into()),
        _ => None,
    });
}

/// In macOS full screen the menu can temporarily cover the top of the
/// content. Use the same origin for the page and its caret-relative popups.
pub(crate) fn safe_area(cx: &Cx<State>) -> [f32; 4] {
    let [top, right, bottom, left] = cx.safe_area();
    [top.max(cx.full_screen_top_inset()), right, bottom, left]
}

#[derive(Clone, Copy, Default)]
pub(crate) struct Frame {
    leading: f32,
    trailing: f32,
    height: f32,
}

impl Frame {
    pub(crate) fn read(cx: &mut Cx<State>, p: Palette) -> Self {
        let insets = cx.chrome_insets();
        let [top, right, _, left] = safe_area(cx);
        if insets.height <= top {
            return Self::default();
        }
        cx.caption_color(p.text);
        Self { leading: (insets.leading - left).max(0.), trailing: (insets.trailing - right).max(0.), height: insets.height - top }
    }

    /// Distances from this pane to the two sides of the window. With the
    /// sidebar visible the traffic lights only inset its own header.
    pub(crate) fn pane(self, before: f32, after: f32) -> Self {
        Self { leading: (self.leading - before).max(0.), trailing: (self.trailing - after).max(0.), ..self }
    }

    pub(crate) fn available(self, width: f32) -> f32 {
        (width - self.leading - self.trailing).max(0.)
    }

    pub(crate) fn desktop(self) -> bool {
        self.height > 0.
    }

    pub(crate) fn header(self, key: &'static str, content: El) -> El {
        if !self.desktop() {
            return content;
        }
        // Buttons and inputs inside a drag region keep their own hit tests.
        // Rune handles double-click, window menus, snapping and edge resizing.
        col().key(key).w_full().pl(self.leading).pr(self.trailing).window_drag().child(content)
    }

    /// Keep dialogs and menus clear of caption buttons on short windows.
    pub(crate) fn modal_top(self) -> f32 {
        if self.leading > 0. || self.trailing > 0. { self.height } else { 0. }
    }
}

#[cfg(test)]
mod tests;
