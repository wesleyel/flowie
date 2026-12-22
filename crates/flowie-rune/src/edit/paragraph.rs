//! Paragraph Return is a local preference, shared by the page and Quick Capture.
use flowie_doc::keys::ParagraphEnter;
use serde::{Deserialize, Deserializer};

use super::State;

#[cfg(test)]
mod tests;

/// Keep all other preferences when a newer writer stores an unknown mode.
/// A missing field is handled by the default on Prefs.
pub(crate) fn preference<'de, D: Deserializer<'de>>(input: D) -> Result<ParagraphEnter, D::Error> {
    let value = serde_json::Value::deserialize(input)?;
    Ok(serde_json::from_value(value).unwrap_or_default())
}

impl State {
    pub(crate) fn set_paragraph_enter(&mut self, mode: ParagraphEnter) {
        if self.prefs.paragraph_enter != mode {
            self.prefs.paragraph_enter = mode;
            self.save_preferences();
        }
    }
}
