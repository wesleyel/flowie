//! Desktop window host: persisted placement and the system tray handle.
//! `web.rs` exposes the same items as no-ops.

use std::rc::Rc;

use gpui::{App, Window};

use flowie_ui::platform::desktop::tray::{Tray, TrayLabels};
pub use flowie_ui::platform::desktop::window_place::Place;

pub fn observe_place(current: Option<&Place>, window: &Window, cx: &App) -> Option<Place> {
    Place::observe(current, window, cx)
}

#[derive(Default)]
pub struct TrayHandle(Option<Rc<Tray>>);

impl TrayHandle {
    pub fn set(&mut self, tray: Option<Rc<Tray>>) {
        self.0 = tray;
    }

    pub fn clear(&mut self) {
        self.0 = None;
    }

    pub fn is_available(&self) -> bool {
        self.0.as_ref().is_some_and(|t| t.is_available())
    }

    pub fn refresh_labels(&self) {
        if let Some(tray) = &self.0 {
            tray.set_labels(TrayLabels::current());
        }
    }
}
