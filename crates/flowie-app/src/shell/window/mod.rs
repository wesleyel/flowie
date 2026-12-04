//! Window placement and desktop tray handle owned by the application shell.

use gpui::{App, Subscription, Window};

#[cfg(all(not(target_family = "wasm"), not(target_os = "ios")))]
#[path = "native.rs"]
mod host;
#[cfg(any(target_family = "wasm", target_os = "ios"))]
#[path = "web.rs"]
mod host;

pub use host::Place;

#[derive(Default)]
pub struct WindowState {
    place: Option<Place>,
    saved_place: Option<Place>,
    subs: Vec<Subscription>,
    /// System tray (desktop only; inert in the browser).
    pub tray: host::TrayHandle,
}

impl WindowState {
    pub fn new(saved_place: Option<Place>) -> Self {
        Self { saved_place, ..Default::default() }
    }

    pub fn place(&self) -> Option<&Place> {
        self.place.as_ref().or(self.saved_place.as_ref())
    }

    pub fn observed_place(&self) -> Option<&Place> {
        self.place.as_ref()
    }

    pub fn attach(&mut self, window: &Window, cx: &App, subs: Vec<Subscription>) {
        let observed = host::observe_place(self.place(), window, cx);
        self.place = observed.or(self.place.take());
        self.subs = subs;
    }

    pub fn bounds_changed(&mut self, window: &Window, cx: &App) {
        let observed = host::observe_place(self.place.as_ref(), window, cx);
        self.place = observed.or(self.place.take());
    }

    pub fn tray_available(&self) -> bool {
        self.tray.is_available()
    }

    pub fn refresh_tray_labels(&self) {
        self.tray.refresh_labels();
    }
}
