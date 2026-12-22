//! Short-lived, keyboard-accessible surfaces shared by desktop, mobile and the browser.
//! Rune handles focus traps and composition, while commands go through the same State
//! methods as their counterparts on the page.
use std::cell::OnceCell;

use rune::{Align, Color, Cursor, Cx, El, KeyEvent, ScrollSpec, Side, TextEdit, TextStyle, Tx, col, el, row, text, tok};

use crate::{
    State,
    styles::{Palette, icon},
};

mod actions;
mod appearance;
mod insertion;
mod menus;
mod package;
mod palette;
mod placement;
mod shortcuts;
pub(crate) mod tag;
mod templates;

pub(crate) use actions::Action;
use insertion::Insertion;
use placement::Placement;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Panel {
    Search,
    Commands,
    Place(Placement),
    Insert(Insertion),
    Templates,
    EditTemplate(u64, flowie_core::template::TemplateEntry),
    Tag,
    Appearance,
    Capture,
    Exchange,
    Package,
    More,
    Help,
    Row(String),
}

impl Panel {
    fn is_palette(&self) -> bool {
        matches!(self, Self::Search | Self::Commands | Self::Place(_) | Self::Insert(_) | Self::Templates)
    }
}

#[derive(Default)]
pub(crate) struct Overlay {
    panel: Option<Panel>,
    pub(crate) package: Option<Box<crate::exchange::package::Review>>,
    pub(crate) trigger: Option<String>,
    query: TextEdit,
    tag: Option<Box<tag::Draft>>,
    template_abbr: TextEdit,
    recording: Option<shortcuts::Recording>,
    cursor: usize,
    // Page editing is inactive while the palette has focus. Reuse the matching
    // documents across cursor movement, hovering and resizing.
    results: OnceCell<Vec<palette::ResultItem>>,
    row_targets: OnceCell<actions::RowTargets>,
    formatting: bool,
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    mcp_feedback: appearance::agent::Feedback,
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    mcp_draft: Option<TextEdit>,
}

impl Overlay {
    pub(crate) fn search_for(&mut self, expr: &str) {
        self.query = TextEdit::new(expr);
        self.query.set_selection(0, expr.len());
        self.results.take();
        self.cursor = 0;
    }

    pub(crate) fn appearance_open(&self) -> bool {
        self.panel == Some(Panel::Appearance)
    }

    pub(crate) fn capture_open(&self) -> bool {
        self.panel == Some(Panel::Capture)
    }

    pub(crate) fn allows_capture(&self) -> bool {
        matches!(self.panel, None | Some(Panel::Commands | Panel::More)) && !self.query.is_composing() && self.recording.is_none()
    }

    pub(crate) fn visible(&self) -> bool {
        self.panel.is_some()
    }

    fn placement(&self) -> Option<&Placement> {
        match &self.panel {
            Some(Panel::Place(value)) => Some(value),
            _ => None,
        }
    }

    fn insertion(&self) -> Option<&Insertion> {
        match &self.panel {
            Some(Panel::Insert(value)) => Some(value),
            _ => None,
        }
    }

    pub(crate) fn open(&mut self, panel: Panel, tx: &mut Tx) {
        // Switching surfaces keeps the original trigger. A button inside the
        // outgoing panel is no longer mounted when the final panel closes.
        let trigger = if self.visible() {
            self.trigger.take()
        } else {
            match &panel {
                Panel::Row(id) => Some(format!("row-more-{id}")),
                Panel::More => Some("page-more".to_owned()),
                _ => tx.focused().filter(|_| !tx.text_focused()).map(str::to_owned),
            }
        };
        let mut next = Self { trigger, ..Self::default() };
        if panel.is_palette() {
            tx.focus(palette::FIELD, false);
        } else if let Panel::EditTemplate(_, entry) = &panel {
            next.query = TextEdit::new(&entry.name);
            next.template_abbr = TextEdit::new(&entry.abbr);
            tx.focus(templates::NAME, false);
        }
        next.panel = Some(panel);
        *self = next;
    }

    pub(crate) fn close(&mut self) {
        *self = Self::default();
    }
}

fn font(size: f32, weight: f32) -> TextStyle {
    TextStyle { size, weight, line_height: (size * 1.45).round(), ..tok::type_::BODY }
}

fn label(value: impl Into<String>, size: f32, weight: f32, color: Color) -> El {
    text(value.into()).font(font(size, weight)).color(color)
}

fn rule(p: Palette) -> El {
    el().h(1.).w_full().fill(p.line)
}

fn clickable(base: El, p: Palette) -> El {
    base.cursor(Cursor::Pointer)
        .focusable(true)
        .press_on_return()
        .tab_always(true)
        .focus_ring(2., -2., p.accent)
        .hover_fill(p.hover)
        .press_fill(p.selected)
}

fn icon_button(key: &'static str, title: &'static str, glyph: &str, p: Palette, touch: bool) -> El {
    let extent = if touch { 44. } else { 32. };
    clickable(el().key(key).role("button").label(title).help(title).size(extent, extent).center().radius(crate::styles::CONTROL_RADIUS), p)
        .child(icon(glyph, 17., p.muted))
}

fn close_button(s: &State, p: Palette, touch: bool) -> El {
    icon_button("overlay-close", s.tr("Close", "关闭"), "x", p, touch).on_press(|s: &mut State, tx: &mut Tx| s.close_panel(tx))
}

fn heading(s: &State, p: Palette, title: &'static str, narrow: bool) -> El {
    heading_with_action(s, p, title, narrow, None)
}

fn heading_with_action(s: &State, p: Palette, title: &'static str, narrow: bool, action: Option<El>) -> El {
    row()
        .w_full()
        .h(if narrow { 56. } else { 52. })
        .center_y()
        .pl(22.)
        .pr(12.)
        .gap(8.)
        .child(label(title, 18., 620., p.text).role("heading").level(2).truncate().grow(1.))
        .children(action)
        .child(close_button(s, p, narrow))
}

fn scrollable(id: &'static str) -> El {
    col().key(id).w_full().shrink().min_h(0.).scroll(ScrollSpec::default())
}

fn switch_panel(s: &mut State, next: Panel, tx: &mut Tx) {
    s.open(next, tx);
}

fn handle_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if s.overlay.query.is_composing() || s.overlay.template_abbr.is_composing() {
        return false;
    }
    if s.overlay.recording.is_some() {
        return shortcuts::key(s, ev, tx);
    }
    if tx.key_repeat() && s.overlay.panel == Some(Panel::Help) {
        return false;
    }
    if s.overlay.formatting && ev.mods.is_empty() && ev.key == rune::Key::Left {
        escape(s, tx);
        return true;
    }
    let next = match Action::from_event(s, ev, tx) {
        Some(Action::QuickCapture) if crate::capture::available(s) => {
            if !tx.key_repeat() {
                crate::capture::open(s, tx);
            }
            return true;
        }
        Some(Action::Commands) => Panel::Commands,
        Some(Action::Search) => Panel::Search,
        Some(Action::Appearance) => Panel::Appearance,
        Some(Action::Help) => Panel::Help,
        _ => return false,
    };
    if s.overlay.panel.as_ref() == Some(&next) {
        s.close_panel(tx);
    } else {
        switch_panel(s, next, tx);
    }
    true
}

fn escape(s: &mut State, tx: &mut Tx) {
    #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
    if appearance::agent::instructions::cancel(s, tx) {
        return;
    }
    if shortcuts::cancel(s, tx) {
        return;
    }
    if matches!(s.overlay.panel, Some(Panel::EditTemplate(..))) {
        switch_panel(s, Panel::Templates, tx);
    } else if s.overlay.formatting {
        s.overlay.formatting = false;
        tx.focus("row-format", true);
    } else {
        s.close_panel(tx);
    }
}

fn surface(key: &'static str, title: &'static str, p: Palette, menu: bool) -> El {
    p.floating(col(), !menu)
        .key(key)
        .role(if menu { "menu" } else { "dialog" })
        .label(title)
        .modal_tx(true, |s: &mut State, tx: &mut Tx| s.close_panel(tx))
        .on_escape(escape)
        .on_key_preview(handle_key)
}

/// Width and height already exclude the safe area and the on-screen keyboard.
pub(crate) fn view(s: &State, _cx: &mut Cx<State>, p: Palette, width: f32, height: f32, narrow: bool) -> El {
    let Some(panel) = &s.overlay.panel else { return el() };
    let edge = if narrow || height < 430. { 8. } else { 22. };
    let available = (width - 2. * edge).max(0.);
    let max_h = (height - 2. * edge).max(0.);
    let mut backdrop = col().key("overlay-backdrop").pin(Some(0.), Some(0.), Some(0.), Some(0.)).items_center().padding(edge);
    let menu = matches!(panel, Panel::More | Panel::Row(_));
    if menu && !narrow {
        let anchor = match panel {
            Panel::Row(id) => format!("row-more-{id}"),
            _ => "page-more".into(),
        };
        return backdrop.child(
            menus::menu(s, p, panel, narrow)
                .w(available.min(292.))
                .max_h(max_h)
                .anchored_fit(&anchor, Side::Bottom, Align::End, 6.)
                .anchored_in("overlay-backdrop")
                .anchored_margin(10.)
                .focus_return(s.field_key.clone().unwrap_or(anchor)),
        );
    }

    backdrop = backdrop.fill(p.scrim());
    let dialog = match panel {
        Panel::Search | Panel::Commands | Panel::Place(_) | Panel::Insert(_) | Panel::Templates => {
            // Keep the input still as the number of search results changes.
            let y = if narrow { 0. } else { ((max_h - 436.) * 0.28).clamp(0., 110.) };
            let w = available.min(612.);
            palette::sheet(s, p, w, (max_h - y).max(0.), narrow).w(w).mt(y)
        }
        Panel::Appearance | Panel::Help => {
            backdrop = backdrop.justify_center();
            let w = available.min(488.);
            appearance::sheet(s, p, panel, w, narrow).w(w).max_h(max_h)
        }
        Panel::EditTemplate(_, entry) => {
            backdrop = backdrop.justify_center();
            templates::sheet(s, p, entry, narrow).w(available.min(440.)).max_h(max_h)
        }
        Panel::Tag => {
            let sheet = tag::view(s, p, narrow).w(available.min(348.)).max_h(max_h);
            if !narrow {
                return backdrop.fill(Color::BLACK.alpha(0.)).child(sheet);
            }
            backdrop = backdrop.justify_end();
            sheet
        }
        Panel::Capture => {
            backdrop = backdrop.justify_center();
            crate::capture::view(s, p, available.min(552.), max_h)
        }
        Panel::Exchange => {
            backdrop = backdrop.justify_center();
            menus::exchange(s, p, narrow).w(available.min(462.)).max_h(max_h)
        }
        Panel::Package => {
            backdrop = backdrop.justify_center();
            let w = available.min(550.);
            package::sheet(s, p, w, max_h, narrow).w(w).max_h(max_h)
        }
        Panel::More | Panel::Row(_) => {
            backdrop = backdrop.justify_end();
            menus::menu(s, p, panel, narrow).w(available.min(448.)).max_h(max_h)
        }
    };
    backdrop.child(dialog)
}
