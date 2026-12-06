//! The window's size and place, kept between launches: the display it was on, its frame there,
//! and whether it was windowed, maximized, or full screen. Saved as one meta value, `window`.

use gpui::{point, px, size, App, Bounds, DisplayId, Pixels, Size, Window, WindowBounds};

#[derive(Clone, PartialEq)]
pub struct Place {
    /// The display's UUID: display ids can change between launches, UUIDs don't.
    display: String,
    /// The opening state and its windowed restore rectangle (using the content size).
    bounds: WindowBounds,
}

impl Place {
    pub fn parse(value: &str) -> Option<Place> {
        let mut it = value.split_whitespace();
        let display = it.next()?.to_string();
        let state = it.next()?;
        let n: Vec<f32> = it.map(|x| x.parse().ok()).collect::<Option<_>>()?;
        let [x, y, w, h] = n[..] else { return None };
        let rect = Bounds::new(point(px(x), px(y)), size(px(w), px(h)));
        let bounds = match state {
            "windowed" => WindowBounds::Windowed(rect),
            "maximized" => WindowBounds::Maximized(rect),
            // Older releases used this token for both fullscreen and maximized windows.
            "fullscreen" => WindowBounds::Fullscreen(rect),
            _ => return None,
        };
        Some(Place { display, bounds })
    }

    pub fn encode(&self) -> String {
        let (state, r) = match self.bounds {
            WindowBounds::Windowed(r) => ("windowed", r),
            WindowBounds::Maximized(r) => ("maximized", r),
            WindowBounds::Fullscreen(r) => ("fullscreen", r),
        };
        format!(
            "{} {} {} {} {} {}",
            self.display,
            state,
            f32::from(r.origin.x),
            f32::from(r.origin.y),
            f32::from(r.size.width),
            f32::from(r.size.height)
        )
    }

    /// Keep the last windowed content rectangle for restoring after fullscreen or maximization.
    pub fn observe(prev: Option<&Place>, window: &Window, cx: &App) -> Option<Place> {
        let display = window.display(cx)?.uuid().ok()?.to_string();
        let viewport_size = window.viewport_size();
        let bounds = match window.window_bounds() {
            // macOS reports a zoomed window's current frame as Windowed.
            WindowBounds::Windowed(b) if window.is_maximized() => WindowBounds::Maximized(Bounds::new(b.origin, viewport_size)),
            bounds => bounds,
        };
        Some(Self::observe_bounds(prev, display, bounds, viewport_size))
    }

    fn observe_bounds(prev: Option<&Place>, display: String, bounds: WindowBounds, viewport_size: Size<Pixels>) -> Place {
        let restore = prev.map(|p| p.bounds.get_bounds());
        let bounds = match bounds {
            WindowBounds::Windowed(b) => WindowBounds::Windowed(Bounds::new(b.origin, viewport_size)),
            WindowBounds::Maximized(b) => WindowBounds::Maximized(restore.unwrap_or(b)),
            WindowBounds::Fullscreen(b) => WindowBounds::Fullscreen(restore.unwrap_or(b)),
        };
        Place { display, bounds }
    }

    /// Where to open the window: this place, if its display is still attached, moved and shrunk
    /// as needed to lie wholly on that display. `None` (open at the default place) when the
    /// display is gone.
    pub fn open_at(&self, min: Size<Pixels>, cx: &App) -> Option<(DisplayId, WindowBounds)> {
        let display = cx.displays().into_iter().find(|d| d.uuid().is_ok_and(|u| u.to_string() == self.display))?;
        let area = display.bounds();
        let mut bounds = self.bounds;
        let r = match &mut bounds {
            WindowBounds::Windowed(r) | WindowBounds::Maximized(r) | WindowBounds::Fullscreen(r) => r,
        };
        let w = r.size.width.max(min.width).min(area.size.width);
        let h = r.size.height.max(min.height).min(area.size.height);
        let x = r.origin.x.max(area.origin.x).min(area.origin.x + area.size.width - w);
        let y = r.origin.y.max(area.origin.y).min(area.origin.y + area.size.height - h);
        *r = Bounds::new(point(x, y), size(w, h));
        Some((display.id(), bounds))
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::*;

    #[gpui::test]
    fn window_states_round_trip_with_the_windowed_content_rect(cx: &mut TestAppContext) {
        let display = cx.update(|cx| cx.displays().into_iter().next().expect("test display"));
        let uuid = display.uuid().expect("display uuid").to_string();
        let area = display.bounds();

        let frame = Bounds::new(point(px(100.), px(80.)), size(px(900.), px(650.)));
        let rect = Bounds::new(frame.origin, size(px(900.), px(620.)));
        let windowed = Place::observe_bounds(None, uuid.clone(), WindowBounds::Windowed(frame), rect.size);
        let maximized = Place::observe_bounds(Some(&windowed), uuid.clone(), WindowBounds::Maximized(area), area.size);
        let fullscreen = Place::observe_bounds(Some(&maximized), uuid.clone(), WindowBounds::Fullscreen(area), area.size);

        for (place, token, expected) in [
            (windowed, "windowed", WindowBounds::Windowed(rect)),
            (maximized, "maximized", WindowBounds::Maximized(rect)),
            (fullscreen, "fullscreen", WindowBounds::Fullscreen(rect)),
        ] {
            let value = format!("{uuid} {token} 100 80 900 620");
            assert_eq!(place.encode(), value);
            let parsed = Place::parse(&value).unwrap();
            let (id, restored) = cx.update(|cx| parsed.open_at(size(px(400.), px(300.)), cx)).unwrap();
            assert_eq!(id, display.id());
            assert_eq!(restored, expected);
        }
    }

    #[gpui::test]
    fn maximized_restore_rect_is_clamped_to_the_saved_display(cx: &mut TestAppContext) {
        let display = cx.update(|cx| cx.displays().into_iter().next().unwrap());
        let uuid = display.uuid().unwrap();
        let place = Place::parse(&format!("{uuid} maximized -500 8000 9000 10")).unwrap();
        let min = size(px(400.), px(300.));
        let (_, restored) = cx.update(|cx| place.open_at(min, cx)).unwrap();
        let area = display.bounds();
        let expected = Bounds::new(point(area.left(), area.bottom() - min.height), size(area.size.width, min.height));
        assert_eq!(restored, WindowBounds::Maximized(expected));
    }

    #[test]
    fn first_observation_can_use_the_platform_restore_rect() {
        let rect = Bounds::new(point(px(50.), px(40.)), size(px(800.), px(600.)));
        for bounds in [WindowBounds::Maximized(rect), WindowBounds::Fullscreen(rect)] {
            let place = Place::observe_bounds(None, "display".into(), bounds, size(px(1920.), px(1080.)));
            assert_eq!(place.bounds, bounds);
        }
    }
}
