//! Window placement and desktop tray handle owned by the application shell.

#[cfg(not(target_family = "wasm"))]
use std::rc::Rc;

use gpui::{App, Subscription, Window};

#[cfg(not(target_family = "wasm"))]
use crate::platform::desktop::tray::{Tray, TrayLabels};
#[cfg(not(target_family = "wasm"))]
pub use crate::platform::desktop::window_place::Place;

#[cfg(target_family = "wasm")]
#[derive(Clone, Debug, PartialEq)]
pub struct Place;

#[cfg(target_family = "wasm")]
impl Place {
    pub fn parse(_raw: &str) -> Option<Self> {
        None
    }

    pub fn encode(&self) -> String {
        String::new()
    }
}

#[derive(Default)]
pub struct WindowState {
    place: Option<Place>,
    saved_place: Option<Place>,
    subs: Vec<Subscription>,
    #[cfg(not(target_family = "wasm"))]
    tray: Option<Rc<Tray>>,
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
        #[cfg(not(target_family = "wasm"))]
        {
            let observed = Place::observe(self.place(), window, cx);
            self.place = observed.or(self.place.take());
        }
        #[cfg(target_family = "wasm")]
        {
            let _ = (window, cx);
        }
        self.subs = subs;
    }

    pub fn bounds_changed(&mut self, window: &Window, cx: &App) {
        #[cfg(not(target_family = "wasm"))]
        {
            let observed = Place::observe(self.place.as_ref(), window, cx);
            self.place = observed.or(self.place.take());
        }
        #[cfg(target_family = "wasm")]
        {
            let _ = (window, cx);
        }
    }

    #[cfg(not(target_family = "wasm"))]
    pub fn set_tray(&mut self, tray: Option<Rc<Tray>>) {
        self.tray = tray;
    }

    #[cfg(not(target_family = "wasm"))]
    pub fn remove_tray(&mut self) {
        self.tray = None;
    }

    pub fn tray_available(&self) -> bool {
        #[cfg(not(target_family = "wasm"))]
        {
            self.tray.as_ref().is_some_and(|t| t.is_available())
        }
        #[cfg(target_family = "wasm")]
        {
            false
        }
    }

    pub fn refresh_tray_labels(&self) {
        #[cfg(not(target_family = "wasm"))]
        if let Some(tray) = &self.tray {
            tray.set_labels(TrayLabels::current());
        }
    }
}
