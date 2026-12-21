//! Pop one transient mode per committed gesture. Modal surfaces use Rune's own
//! escape handling. At home we remove our handler to preserve system Back.
use crate::State;
use rune::{El, TextEdit, Tx};

fn available(s: &State) -> bool {
    #[cfg(not(target_arch = "wasm32"))]
    if s.sync.visible() {
        return false;
    }
    !s.blocked
        && !s.overlay.visible()
        && s.sidebar.calendar.is_none()
        && s.lifting.is_none()
        && !s.fields.values().any(TextEdit::is_composing)
        && s.find.as_ref().is_none_or(|f| !f.input.is_composing())
        && (s.drawer
            || s.find.is_some()
            || s.slash.is_some()
            || !s.selected.is_empty()
            || s.editing.is_some()
            || !s.back.is_empty()
            || !s.filter.is_empty()
            || s.root.is_some()
            || s.trash)
}

fn commit(s: &mut State, tx: &mut Tx) -> bool {
    if !available(s) {
        return false;
    }
    if s.drawer {
        s.drawer = false;
    } else if s.find.is_some() {
        s.cancel_find(tx);
    } else if s.slash.is_some() {
        s.slash = None;
    } else if !s.selected.is_empty() {
        if s.touch_more {
            s.touch_more = false;
        } else {
            s.selected.clear();
            s.selection_anchor = None;
        }
    } else if s.editing.is_some() {
        // iOS has no Android-style fallback Escape after a leading-edge pan.
        // Dismiss the current editor before leaving the page on either platform.
        s.settle();
        tx.blur();
    } else if tx.text_focused() {
        return false;
    } else if !s.back.is_empty() {
        s.move_history(true, tx);
    } else if !s.filter.is_empty() {
        s.apply_filter(String::new(), tx);
        s.back.clear();
    } else {
        // A restored notebook starts on the last page with an empty history.
        s.go(None, tx);
        s.back.clear();
    }
    true
}

#[cfg(any(target_os = "android", test))]
pub(crate) fn android(root: El, s: &State) -> El {
    if !available(s) {
        return root;
    }
    root.on_back_gesture(|s: &mut State, event, tx| match event {
        rune::BackGestureEvent::Committed => commit(s, tx),
        _ => true,
    })
}

#[cfg(any(target_os = "ios", test))]
pub(crate) fn ios(root: El, s: &State) -> El {
    if !available(s) {
        return root;
    }
    root.on_edge_drag(rune::SwipeEdge::Left, 22., |s: &mut State, drag, tx| {
        if drag.phase == rune::Phase::Up && !drag.cancelled() && drag.dx >= 56. && drag.dx > drag.dy.abs() {
            commit(s, tx);
        }
    })
}
