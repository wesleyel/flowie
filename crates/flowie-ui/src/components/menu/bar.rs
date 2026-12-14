//! In-window menu presentation. The owner supplies only the open dropdown,
//! localized titles and window controls. Item tokens are opaque to the view.

use gpui::{
    anchored, deferred, div, prelude::*, px, AnyElement, App, Div, MouseButton, MouseDownEvent, ScrollHandle, SharedString, Stateful,
    Window,
};

use super::{MenuCard, MenuHeading, MenuItem, MenuSeparator};
use crate::ui::icons::VisualIcon;
use crate::ui::styled::h_flex;
use crate::ui::theme::Theme;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebLink {
    Website,
    Repository,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuIntent {
    Toggle(usize),
    Hover(usize),
    Close,
    Pick(usize),
    WebLink(WebLink),
}

pub struct MenuTitle {
    pub name: &'static str,
    /// Only the open menu has a dropdown, which may itself be empty.
    pub dropdown: Option<Vec<BarRow>>,
}

pub enum BarRow {
    Separator,
    Heading(&'static str),
    Item { token: usize, label: String, icon: VisualIcon, danger: bool, checked: bool, disabled: bool, shortcut: Option<String> },
}

pub struct WebLabels {
    pub website: &'static str,
    pub repository: &'static str,
    pub stars: Option<String>,
}

impl WebLabels {
    fn caption(&self, compact: bool) -> String {
        match self.stars.as_deref().filter(|_| !compact) {
            Some(count) => format!("{} ★ {count}", self.repository),
            None => self.repository.to_owned(),
        }
    }
}

pub struct MenuBar<'a> {
    pub titles: Vec<MenuTitle>,
    pub links: Option<WebLabels>,
    pub scroll: &'a ScrollHandle,
    pub content_top: f32,
    pub left_buttons: Option<AnyElement>,
    pub right_buttons: Option<AnyElement>,
}

const MENU_BAR_H: f32 = 28.0;

/// Keep the list of commands and both Web destinations visible in one 28px
/// strip. Only narrow Web windows need a measurement pass. Hovering a title
/// must not reflow its neighbours while the pointer crosses an open menu.
#[derive(Debug)]
struct MenuStrip {
    font: f32,
    edge: f32,
    inset: f32,
    gap: f32,
}

impl MenuStrip {
    fn fit(width: f32, size: f32, count: usize, ink_at: impl Fn(f32) -> f32) -> Self {
        let n = count.max(1) as f32;
        let edge = 5.;
        let gap = 1.;
        // One gap per title including the spacer and the two trailing links.
        // Keep an extra pixel per caption for raster rounding.
        let room = (width - 2. * edge - (gap + 1.) * n).max(0.);
        let desired = size.min(16.);
        let advance = ink_at(desired);
        let mut font = desired;
        let mut ink = advance;
        if advance + 6. * n > room {
            font = ((desired * (room - 6. * n) / advance.max(1.)) * 2.).floor() * 0.5;
            font = font.clamp(10., desired);
            ink = ink_at(font);
        }
        let inset = ((room - ink) / (2. * n)).floor().clamp(0., 8.);
        Self { font, edge, inset, gap }
    }

    fn for_web(width: f32, menus: &[MenuTitle], links: [&'static str; 2], theme: Theme, window: &Window) -> Self {
        let font = gpui::font(theme.fonts.ui);
        Self::fit(width, f32::from(theme.font_size.sub), menus.len() + links.len(), |size| {
            menus
                .iter()
                .map(|menu| menu.name)
                .chain(links)
                .map(|label| {
                    let run = gpui::TextRun {
                        len: label.len(),
                        font: font.clone(),
                        color: theme.colors.text,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    f32::from(window.text_system().shape_line(label.into(), px(size), &[run], None).width).ceil()
                })
                .sum()
        })
    }
}

impl MenuBar<'_> {
    pub fn paint(
        self,
        theme: Theme,
        window: &Window,
        title_bar_handlers: impl FnOnce(Stateful<Div>) -> Stateful<Div>,
        on_intent: impl Fn(MenuIntent, &mut Window, &mut App) + Clone + 'static,
    ) -> AnyElement {
        let Self { titles, links, scroll, content_top, left_buttons, right_buttons } = self;
        let width = window.viewport_size().width;
        let compact = width < px(540. * theme.ui_scale);
        let strip = if let Some(labels) = links.as_ref().filter(|_| compact) {
            MenuStrip::for_web(f32::from(width), &titles, [labels.website, labels.repository], theme, window)
        } else {
            MenuStrip { font: f32::from(theme.font_size.sub).min(16.), edge: 10., inset: 8. * theme.ui_scale, gap: 2. }
        };
        let inset = px(strip.inset);
        let bar_bottom = MENU_BAR_H + content_top;
        let max_h = (window.viewport_size().height - px(bar_bottom + 10.)).max(px(0.));

        let mut buttons = Vec::with_capacity(titles.len());
        for (ix, menu) in titles.into_iter().enumerate() {
            let is_open = menu.dropdown.is_some();
            let dropdown = menu.dropdown.map(|items| {
                let rows = items.into_iter().map(|row| match row {
                    BarRow::Separator => MenuSeparator::new().into_any_element(),
                    BarRow::Heading(label) => MenuHeading::new(label).into_any_element(),
                    BarRow::Item { token, label, icon, checked, disabled, shortcut, danger } => {
                        let pick = on_intent.clone();
                        MenuItem::command(("app-menu-item", ix * 1000 + token), label, checked)
                            .action_icon(icon)
                            .danger(danger)
                            .disabled(disabled)
                            .shortcut(shortcut)
                            .on_click(move |_, window, cx| pick(MenuIntent::Pick(token), window, cx))
                            .into_any_element()
                    }
                });
                let on_out = on_intent.clone();
                let card = MenuCard::new(SharedString::from(format!("app-menu-card-{ix}")))
                    .w(px(292. * theme.ui_scale).min((window.viewport_size().width - px(16.)).max(px(0.))))
                    .scrollable("app-menu-scroll-bar", scroll, max_h)
                    .on_mouse_down_out(move |ev: &MouseDownEvent, window, cx| {
                        if f32::from(ev.position.y) < bar_bottom {
                            return;
                        }
                        on_out(MenuIntent::Close, window, cx);
                    })
                    .children(rows);
                div()
                    .absolute()
                    .top(px(MENU_BAR_H - 1.))
                    .left_0()
                    .child(deferred(anchored().snap_to_window_with_margin(px(8.)).child(card)).with_priority(3))
                    .into_any_element()
            });

            let on_toggle = on_intent.clone();
            let on_hover = on_intent.clone();
            buttons.push(
                div()
                    .relative()
                    .child(
                        div()
                            .id(("app-menu-btn", ix))
                            .relative()
                            .h(px(MENU_BAR_H - 1.))
                            .px(inset)
                            .whitespace_nowrap()
                            .flex()
                            .items_center()
                            .cursor_pointer()
                            .child(menu.name)
                            .when(is_open, |d| {
                                d.child(div().absolute().bottom_0().left(inset).right(inset).h(px(2.)).bg(theme.colors.accent))
                            })
                            // Track pointer exits even while open: closing and leaving can share a frame.
                            .hover(|s| if is_open { s } else { s.text_color(theme.colors.accent) })
                            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                                cx.stop_propagation();
                                on_toggle(MenuIntent::Toggle(ix), window, cx);
                            })
                            .on_hover(move |hovered: &bool, window, cx| {
                                if *hovered {
                                    on_hover(MenuIntent::Hover(ix), window, cx);
                                }
                            }),
                    )
                    .when_some(dropdown, |d, menu| d.child(menu))
                    .into_any_element(),
            );
        }

        let bar = h_flex()
            .id("app-menu-bar")
            .flex_none()
            .h(px(MENU_BAR_H))
            .px(px(strip.edge))
            .gap(px(strip.gap))
            .bg(theme.colors.bg)
            .border_b_1()
            .border_color(theme.colors.divider)
            .text_size(px(strip.font))
            .text_color(theme.colors.text);

        let web_links = links.map(|labels| {
            let mk_link = |id: &'static str, label: String, link: WebLink| {
                let open = on_intent.clone();
                h_flex()
                    .id(id)
                    .h(px(MENU_BAR_H - 1.))
                    .px(inset)
                    .whitespace_nowrap()
                    .cursor_pointer()
                    .text_color(theme.colors.muted)
                    .hover(|s| s.text_color(theme.colors.text).underline())
                    .child(label)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, window, cx| open(MenuIntent::WebLink(link), window, cx))
            };
            h_flex().gap(px(strip.gap)).child(mk_link("header-website", labels.website.to_string(), WebLink::Website)).child(mk_link(
                "header-github",
                labels.caption(compact),
                WebLink::Repository,
            ))
        });

        let draws_buttons = left_buttons.is_some() || right_buttons.is_some() || web_links.is_some();
        let bar = title_bar_handlers(bar);
        bar.when_some(left_buttons, |b, btns| b.child(div().pr(px(8.)).child(btns)))
            .children(buttons)
            .when(draws_buttons, |bar| bar.child(div().flex_1()))
            .when_some(web_links, |b, links| b.child(links))
            .when_some(right_buttons, |b, btns| b.child(btns))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compact_strip_keeps_all_titles_and_both_destinations_on_one_line() {
        for width in [320., 390., 540.] {
            for size in [12.5, 17.5] {
                // Seven runs, including conservative rounding for each.
                for advances in [17.5, 20.5, 23.] {
                    let measure = |font: f32| (font * advances).ceil() + 7.;
                    let rail = MenuStrip::fit(width, size, 7, measure);
                    let total = measure(rail.font) + 2. * rail.edge + 7. * (rail.gap + 2. * rail.inset);
                    assert!(total <= width, "{width} {rail:?}");
                    assert!(rail.font >= 10. && rail.font <= size);
                    assert!(rail.inset >= 2., "{rail:?}");
                }
            }
        }
    }

    #[test]
    fn compact_caption_reserves_both_destinations_but_not_the_optional_count() {
        let mut labels = WebLabels { website: "Website", repository: "Code", stars: Some("1.2k".into()) };
        assert_eq!(labels.caption(true), "Code");
        assert_eq!(labels.caption(false), "Code ★ 1.2k");
        labels.stars = None;
        assert_eq!(labels.caption(false), "Code");
    }
}
