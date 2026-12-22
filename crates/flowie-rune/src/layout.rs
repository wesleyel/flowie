//! Window preferences change the view without writing to the document journal.
use serde::{Deserialize, Serialize};

use crate::State;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum ContentWidth {
    Narrow,
    Full,
    #[default]
    #[serde(other)]
    Medium,
}

impl ContentWidth {
    pub(crate) fn column(self, available: f32) -> f32 {
        match self {
            Self::Narrow => available.min(680.),
            Self::Medium => available.min(960.),
            Self::Full => available,
        }
    }

    pub(crate) fn label(self, s: &State) -> &'static str {
        match self {
            Self::Narrow => s.tr("Narrow", "窄"),
            Self::Medium => s.tr("Medium", "适中"),
            Self::Full => s.tr("Full", "全宽"),
        }
    }

    fn next(self) -> Self {
        match self {
            Self::Narrow => Self::Medium,
            Self::Medium => Self::Full,
            Self::Full => Self::Narrow,
        }
    }
}

impl State {
    pub(crate) fn set_content_width(&mut self, width: ContentWidth) {
        if self.prefs.content_width != width {
            self.prefs.content_width = width;
            self.save_preferences();
        }
    }

    pub(crate) fn cycle_content_width(&mut self) {
        let next = self.prefs.content_width.next();
        self.set_content_width(next);
        self.hint(&format!("{} · {}", self.tr("Content width", "内容宽度"), next.label(self)));
    }
}
