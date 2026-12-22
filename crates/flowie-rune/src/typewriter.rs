//! Follow the visual line once per editing gesture. Wheel scrolling, window
//! resizes and soft-keyboard animations never arm a new request on their own.
use std::cell::Cell;

use rune::{Cx, Tx};

use crate::State;

#[cfg(test)]
mod tests;

const TARGET: f32 = 0.45;

#[derive(Default)]
pub(crate) struct Follow {
    pending: bool,
    center: Cell<Option<f32>>,
}

pub(crate) fn footer(height: f32) -> f32 {
    (height * (1. - TARGET)).max(240.)
}

fn destination(center: f32, top: f32, height: f32, offset: f32, max: f32) -> Option<f32> {
    if height <= 0. || max <= 0. {
        return None;
    }
    let y = (offset + center - (top + height * TARGET)).clamp(0., max);
    ((y - offset).abs() >= 1.5).then_some(y)
}

impl State {
    pub(crate) fn toggle_typewriter(&mut self, tx: &mut Tx) {
        self.prefs.typewriter_mode = !self.prefs.typewriter_mode;
        self.save_preferences();
        self.follow_caret(tx);
    }

    fn follow_field(&self) -> Option<&str> {
        if !self.prefs.typewriter_mode || self.trash || self.blocked || self.overlay.visible() || self.find.is_some() || self.math.is_some()
        {
            return None;
        }
        let key = self.field_key.as_deref()?;
        let field = self.fields.get(key)?;
        (!field.is_composing() && !field.has_extra_carets()).then_some(key)
    }

    pub(crate) fn follow_caret(&mut self, tx: &mut Tx) {
        if self.follow.pending || self.follow_field().is_none() {
            return;
        }
        self.follow.pending = true;
        self.follow.center.set(None);
        // An empty highlight query returns just the viewport and final scroll
        // bounds, after virtual row measurement and native caret reveal.
        tx.read_highlights_after_layout("page-scroll", std::iter::empty::<&str>(), |s: &mut State, view, tx| {
            s.follow.pending = false;
            let Some([_, top, _, height]) = view.viewport_rect else { return };
            let Some(center) = s.follow.center.take() else { return };
            if s.follow_field().is_some()
                && let Some(y) = destination(center, top, height, view.scroll_offset[1], view.scroll_max[1])
            {
                tx.scroll_to_instant("page-scroll", 0., y);
            }
        });
    }

    pub(crate) fn measure_caret(&self, cx: &Cx<State>) {
        if self.follow.pending {
            // Rune refreshes a caret observer when the focused input reflows.
            // This includes visual soft wraps and inline formula pills.
            let caret = self.follow_field().and_then(|key| cx.caret(key));
            self.follow.center.set(caret.map(|[_, y, _, h]| y + h * 0.5));
        }
    }
}
