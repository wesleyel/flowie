//! Browser window host: the canvas owns its size, and there is no tray.
//! `native.rs` exposes the same items.

use gpui::{App, Window};

#[derive(Clone, Debug, PartialEq)]
pub struct Place;

impl Place {
    pub fn parse(_raw: &str) -> Option<Self> {
        None
    }

    pub fn encode(&self) -> String {
        String::new()
    }
}

pub fn observe_place(_current: Option<&Place>, _window: &Window, _cx: &App) -> Option<Place> {
    None
}

#[derive(Default)]
pub struct TrayHandle;

impl TrayHandle {
    pub fn is_available(&self) -> bool {
        false
    }

    pub fn refresh_labels(&self) {}
}
