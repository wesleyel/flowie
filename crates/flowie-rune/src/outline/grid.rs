//! The same grid positions the controls, guides, editor and drag destinations.
use crate::chrome::Metrics;

pub(super) const BASE: f32 = 15.;

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Grid {
    pub(crate) step: f32,
    pub(super) last: u16,
    pub(super) fold: f32,
    pub(super) marker: f32,
    pub(super) gap: f32,
    pub(super) action: f32,
    available: f32,
}

impl Metrics {
    pub(crate) fn outline_grid(self, size: f32) -> Grid {
        let (fold, marker, gap, action) =
            if self.touch { (30., 36., 3., 44.) } else { (18., (18. * size / BASE).round().max(18.), 6., 30.) };
        let actions = if self.narrow {
            0.
        } else if self.width > 680. {
            2.
        } else {
            1.
        };
        let available = self.reading - action * actions - fold - 2. - marker - gap;
        // Keep a readable measure for the last visible level. Clamp to whole
        // slots so the last dot and its guide never disagree by half an indent.
        let budget = (available - 6. * size).max(0.);
        let step = (budget / 6.).round().clamp(18., 24.);
        let last = (budget / step).floor().min(24.) as u16;
        Grid { step, last, fold, marker, gap, action, available }
    }
}

impl Grid {
    pub(super) fn offset(self, depth: u16) -> f32 {
        f32::from(depth.min(self.last)) * self.step
    }

    pub(super) fn axis(self) -> f32 {
        self.fold + 2. + self.marker * 0.5
    }

    pub(super) fn text_start(self) -> f32 {
        self.fold + 2. + self.marker + self.gap
    }

    pub(crate) fn body_width(self, depth: u16) -> f32 {
        (self.available - self.offset(depth)).max(48.)
    }

    // Deep trees reuse their last visual slot. Keep the sibling and child
    // drop bands next to the preceding row and compress the older ancestors.
    fn drop_bands(self, above: u16) -> (f32, u16) {
        let start = self.axis() - self.step * 0.5;
        if above <= self.last {
            return (start, 0);
        }
        let parent = self.last.min(1);
        (start + f32::from(self.last - parent) * self.step, above - parent)
    }

    pub(crate) fn drop_depth(self, above: u16, x: f32) -> u16 {
        let (start, ancestors) = self.drop_bands(above);
        if x < start {
            return (x * f32::from(ancestors) / start) as u16;
        }
        ancestors.saturating_add(((x - start) / self.step) as u16)
    }

    pub(crate) fn drop_axis(self, above: u16, depth: u16) -> f32 {
        let (start, ancestors) = self.drop_bands(above);
        if depth < ancestors {
            return (f32::from(depth) + 0.5) * start / f32::from(ancestors);
        }
        start + (f32::from(depth - ancestors) + 0.5) * self.step
    }
}
