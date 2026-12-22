//! Shortcut dispatch and labels use the same Rune chords. "Primary" resolves
//! to Command on Apple keyboards and Control elsewhere, including browsers.
use super::{Chord, ChordKey, ChordMod, Key, KeyEvent, KeyPlatform, State, TextFormat, Tx};
use crate::overlays::Action::{self, *};
use ChordKey::{Backspace, Char, Down, Enter, Function, Left, Right, Tab, Up};
use ChordMod::{Alt, Ctrl, Primary, Shift};

pub(crate) mod custom;

const fn primary(key: ChordKey) -> Chord {
    Chord::new(key).with(Primary)
}
const fn command(c: char) -> Chord {
    primary(Char(c))
}
const fn alt(key: ChordKey) -> Chord {
    Chord::new(key).with(Alt)
}

// The first binding is the one shown in menus. Keep existing Rune aliases.
const COMMON: &[(Action, Chord)] = &[
    (Search, command('k')),
    (Commands, command('k').with(Shift)),
    (FindHere, command('f')),
    (FindNext, command('g')),
    (FindPrevious, command('g').with(Shift)),
    (Appearance, command(',')),
    (Help, command('/')),
    (ToggleSidebar, command('\\')),
    (ToggleDark, command('l').with(Shift)),
    (NewPage, command('n').with(Shift)),
    (Create, command('n')),
    (QuickCapture, command(' ').with(Shift)),
    (Home, command('h').with(Shift)),
    (Today, command('j')),
    (Today, command('t').with(Shift)),
    (Flush, command('s')),
    (OpenRow, command(']')),
    (ZoomOut, command('[')),
    (SelectAll, command('a')),
    (Undo, command('z')),
    (Redo, command('z').with(Shift)),
    (Copy, command('c')),
    (CopyPlain, command('c').with(Shift)),
    (Cut, command('x')),
    (PasteRows, command('v')),
    (Inline(TextFormat::Math), command('e').with(Shift)),
    (Inline(TextFormat::Bold), command('b')),
    (Inline(TextFormat::Italic), command('i')),
    (Inline(TextFormat::Code), command('e')),
    (Inline(TextFormat::Highlight), command('y').with(Shift)),
    (Inline(TextFormat::Strikethrough), command('x').with(Shift)),
    (Complete, primary(Enter)),
    (Note, alt(Enter)),
    (Duplicate, command('d')),
    (MoveTo, command('m').with(Shift)),
    (MoveUp, primary(Up).with(Shift)),
    (MoveDown, primary(Down).with(Shift)),
    (MoveUp, alt(Up)),
    (MoveDown, alt(Down)),
    (Collapse, primary(Up)),
    (Expand, primary(Down)),
    (Indent, Chord::new(Tab)),
    (Outdent, Chord::new(Tab).with(Shift)),
    (Delete, primary(Backspace).with(Shift)),
    (TextSize(1), command('=')),
    (TextSize(1), command('+')),
    (TextSize(1), command('=').with(Shift)),
    (TextSize(-1), command('-')),
    (TextSize(0), command('0')),
];
const APPLE: &[(Action, Chord)] = &[
    (Back, primary(Left).with(Alt)),
    (Forward, primary(Right).with(Alt)),
    (ScrollTop, primary(Up).with(Alt)),
    (ScrollBottom, primary(Down).with(Alt)),
    (Back, alt(Left)),
    (Forward, alt(Right)),
    (Inline(TextFormat::Link), command('k').with(Alt)),
    (TypewriterMode, command('t').with(Alt)),
    (ReadingMode, command('r').with(Alt)),
    (Levels(1), Chord::new(Char('1')).with(Ctrl)),
    (Levels(2), Chord::new(Char('2')).with(Ctrl)),
    (Levels(3), Chord::new(Char('3')).with(Ctrl)),
    (Levels(u32::MAX), Chord::new(Char('0')).with(Ctrl)),
];
const OTHER: &[(Action, Chord)] = &[
    (Back, alt(Left)),
    (Forward, alt(Right)),
    (ScrollTop, primary(ChordKey::Home)),
    (ScrollBottom, primary(ChordKey::End)),
    (Inline(TextFormat::Link), alt(Char('k'))),
    (TypewriterMode, alt(Char('t')).with(Shift)),
    (ReadingMode, alt(Char('r')).with(Shift)),
    (FindNext, Chord::new(Function(3))),
    (FindPrevious, Chord::new(Function(3)).with(Shift)),
    (Redo, command('y')),
    (Levels(1), alt(Char('1'))),
    (Levels(2), alt(Char('2'))),
    (Levels(3), alt(Char('3'))),
    (Levels(u32::MAX), alt(Char('0'))),
];

fn bindings(platform: KeyPlatform) -> impl Iterator<Item = (Action, Chord)> {
    COMMON.iter().chain(if platform == KeyPlatform::Mac { APPLE } else { OTHER }).copied()
}

impl Action {
    pub(crate) fn shortcut_labels(self, s: &State) -> impl Iterator<Item = String> + '_ {
        let platform = KeyPlatform::current();
        s.prefs.shortcuts.active(platform).filter(move |(action, _)| *action == self).map(move |(_, chord)| chord.label_on(platform))
    }

    pub(crate) fn shortcut(self, s: &State) -> String {
        self.shortcut_labels(s).next().unwrap_or_default()
    }

    pub(crate) fn from_event(s: &State, e: &KeyEvent, tx: &Tx) -> Option<Self> {
        // Option+Left/Right navigate history only outside Mac text fields.
        // Inside a field the native editor owns movement by word.
        if tx.text_focused()
            && tx.key_platform() == KeyPlatform::Mac
            && e.mods == rune::Mods::ALT
            && matches!(e.key, Key::Left | Key::Right)
        {
            return None;
        }
        if tx.key_modifier_state().alt_graph()
            || (!e.mods.cmd && !e.mods.alt && !e.mods.ctrl && !e.mods.logo && !matches!(e.key, Key::Tab | Key::Function(_)))
        {
            return None;
        }
        s.prefs.shortcuts.active(tx.key_platform()).find_map(|(action, chord)| chord.matches_tx(e, tx).then_some(action))
    }
}

impl State {
    pub(super) fn shortcut_key(&mut self, e: &KeyEvent, tx: &mut Tx, editing: bool) -> bool {
        let Some(action) = Action::from_event(self, e, tx) else { return false };
        let selecting = !self.selected.is_empty() && !tx.text_focused();
        match action {
            // Native input owns text selection and the clipboard. The second
            // Select All expands a full body selection to the visible outline.
            SelectAll if editing => {
                if self.note_mode
                    || self.editing == self.root
                    || !self.field_key.as_ref().and_then(|k| self.fields.get(k)).is_some_and(|f| f.range() == (0, f.text.len()))
                {
                    return false;
                }
            }
            Copy | Cut | PasteRows if !selecting => return false,
            CopyPlain | Inline(_) if !selecting && !editing => return false,
            Note if editing => {
                let Some(id) = self.editing.clone() else { return false };
                return self.on_field_key(&id, self.note_mode, e, tx);
            }
            OpenRow if editing => {
                self.zoom_into(tx);
                return true;
            }
            Indent | Outdent if editing && self.slash.is_some() => {
                let Some(id) = self.editing.clone() else { return false };
                return self.on_field_key(&id, self.note_mode, e, tx);
            }
            OpenRow | Collapse | Expand if self.reading_match.is_some() => {}
            OpenRow | Note | Duplicate | Complete | MoveUp | MoveDown | MoveTo | Indent | Outdent | Collapse | Expand | Delete
                if !editing && !selecting =>
            {
                return false;
            }
            _ => {}
        }
        if action == FindHere && self.trash {
            self.find_here(tx);
            return true;
        }
        if action == Create && self.trash && !self.reading_mode {
            self.create(tx);
            return true;
        }
        if !action.available(self) {
            // The document journal exclusively owns undo. A native field's
            // private history can otherwise replay a discarded change.
            return editing && matches!(action, Undo | Redo | Delete);
        }
        action.run(self, tx);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_bindings_are_unambiguous_and_use_native_modifier_order() {
        for platform in [KeyPlatform::Mac, KeyPlatform::Windows, KeyPlatform::Linux] {
            let keys: Vec<_> = bindings(platform).collect();
            for (i, &(action, chord)) in keys.iter().enumerate() {
                for &(other, also) in &keys[..i] {
                    assert!(!chord.same_keys(&also, platform) || action == other, "{platform:?} {action:?} {other:?}");
                }
            }
            let label = |action| keys.iter().find(|(a, _)| *a == action).unwrap().1.label_on(platform);
            let mac = platform == KeyPlatform::Mac;
            assert_eq!(label(Commands), if mac { "⇧⌘K" } else { "Ctrl+Shift+K" });
            assert_eq!(label(Levels(1)), if mac { "⌃1" } else { "Alt+1" });
            assert_eq!(label(TextSize(0)), if mac { "⌘0" } else { "Ctrl+0" });
        }
    }
}
