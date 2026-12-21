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
mod menus;
mod palette;
mod placement;

use placement::Placement;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Panel {
    Search,
    Commands,
    Place(Placement),
    Appearance,
    Exchange,
    More,
    Help,
    Row(String),
}

impl Panel {
    fn is_palette(&self) -> bool {
        matches!(self, Self::Search | Self::Commands | Self::Place(_))
    }
}

#[derive(Default)]
pub(crate) struct Overlay {
    panel: Option<Panel>,
    query: TextEdit,
    cursor: usize,
    // Page editing is inactive while the palette has focus. Reuse the matching
    // documents across cursor movement, hovering and resizing.
    results: OnceCell<Vec<palette::ResultItem>>,
    formatting: bool,
}

impl Overlay {
    pub(crate) fn appearance_open(&self) -> bool {
        self.panel == Some(Panel::Appearance)
    }

    pub(crate) fn visible(&self) -> bool {
        self.panel.is_some()
    }

    fn placement(&self) -> Option<Placement> {
        match &self.panel {
            Some(Panel::Place(value)) => Some(*value),
            _ => None,
        }
    }

    pub(crate) fn open(&mut self, panel: Panel, tx: &mut Tx) {
        if panel.is_palette() {
            tx.focus(palette::FIELD, false);
        }
        *self = Self { panel: Some(panel), ..Self::default() };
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
    clickable(el().key(key).role("button").label(title).help(title).size(extent, extent).center().radius(10.), p)
        .child(icon(glyph, 17., p.muted))
}

fn close_button(s: &State, p: Palette, touch: bool) -> El {
    icon_button("overlay-close", s.tr("Close", "关闭"), "x", p, touch).on_press(|s: &mut State, tx: &mut Tx| s.close_panel(tx))
}

fn heading(s: &State, p: Palette, title: &'static str, narrow: bool) -> El {
    row()
        .w_full()
        .h(if narrow { 60. } else { 64. })
        .center_y()
        .pl(22.)
        .pr(12.)
        .gap(8.)
        .child(label(title, 19., 620., p.text).role("heading").level(2).truncate().grow(1.))
        .child(close_button(s, p, narrow))
}

fn scrollable(id: &'static str) -> El {
    col().key(id).w_full().shrink().min_h(0.).scroll(ScrollSpec::default())
}

fn switch_panel(s: &mut State, next: Panel, tx: &mut Tx) {
    s.overlay.close();
    s.open(next, tx);
}

fn handle_key(s: &mut State, ev: &KeyEvent, tx: &mut Tx) -> bool {
    if ev.mods.alt {
        return false;
    }
    if s.overlay.formatting && ev.key == rune::Key::Left {
        escape(s, tx);
        return true;
    }
    let next = if ev.is_command('k') {
        if ev.mods.shift { Panel::Commands } else { Panel::Search }
    } else if ev.is_command(',') {
        Panel::Appearance
    } else if ev.is_command('/') {
        Panel::Help
    } else {
        return false;
    };
    if s.overlay.panel.as_ref() == Some(&next) {
        s.close_panel(tx);
    } else {
        switch_panel(s, next, tx);
    }
    true
}

fn escape(s: &mut State, tx: &mut Tx) {
    if s.overlay.formatting {
        s.overlay.formatting = false;
        tx.focus("row-format", true);
    } else {
        s.close_panel(tx);
    }
}

fn surface(key: &'static str, title: &'static str, p: Palette, menu: bool) -> El {
    col()
        .key(key)
        .role(if menu { "menu" } else { "dialog" })
        .label(title)
        .radius(if menu { 15. } else { 21. })
        .fill(p.paper)
        .border(1., p.line)
        .shadow(8., 34., Color::BLACK.alpha(if p.dark { 0.34 } else { 0.12 }))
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
                .anchored_margin(10.)
                .focus_return(anchor),
        );
    }

    backdrop = backdrop.fill(Color::BLACK.alpha(if p.dark { 0.38 } else { 0.15 }));
    let dialog = match panel {
        Panel::Search | Panel::Commands | Panel::Place(_) => {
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
        Panel::Exchange => {
            backdrop = backdrop.justify_center();
            menus::exchange(s, p, narrow).w(available.min(462.)).max_h(max_h)
        }
        Panel::More | Panel::Row(_) => {
            backdrop = backdrop.justify_end();
            menus::menu(s, p, panel, narrow).w(available.min(448.)).max_h(max_h)
        }
    };
    backdrop.child(dialog)
}
