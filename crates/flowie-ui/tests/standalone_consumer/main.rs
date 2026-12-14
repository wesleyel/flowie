//! Standalone external-consumer integration tests for `flowie-ui`.
//!
//! Proves that an external caller depending ONLY on `flowie-ui` and GPUI
//! (`TestAppContext`, `ScrollHandle`, etc.) can:
//! - initialize only UI theme infrastructure (`ThemeRegistry` / `set_active_theme`),
//!   with ZERO `AppShell`, `DocumentSession`, `Workspace`, `Tree`, SQLite store,
//!   sync engine, or `ConfigStore` initialization;
//! - feed pure in-memory view models into real components already wired into
//!   Flowie (`SidebarRail` + `ScrollArea`, `PaletteSheet` + `CommandLine` +
//!   `SearchResultRow` + `TextField` + `ScrollArea`, and `outline_row` +
//!   `outline_disclosure` + `outline_marker` + `outline_plain_editor`);
//! - receive typed UI intents (`GroupIntent`, `PageIntent`, `PaletteIntent`,
//!   `TextFieldEvent`) and row/editor callbacks from real pointer and text-input
//!   interactions.

use gpui::{
    px, size, Context, Entity, EntityInputHandler, MouseButton, Pixels, Point, Render, Size, TestAppContext, VisualTestContext, Window,
};

use flowie_ui::components::TextField;
use flowie_ui::ui::theme::{set_active_theme, Theme, ThemeOptions, ThemeRegistry};

mod modals;
mod outline;
mod overlays;
mod palette;
mod settings;
mod sidebar;
mod themes;

pub(crate) fn init_default_theme(cx: &mut TestAppContext) -> Theme {
    init_theme(cx, ThemeOptions::default())
}

pub(crate) fn init_theme(cx: &mut TestAppContext, options: ThemeOptions) -> Theme {
    let theme = ThemeRegistry::builtin().resolve(&options);
    cx.update(|app| set_active_theme(theme, app));
    theme
}

pub(crate) fn set_window_theme(cx: &mut VisualTestContext, options: ThemeOptions) -> Theme {
    let theme = ThemeRegistry::builtin().resolve(&options);
    cx.update(|_, app| set_active_theme(theme, app));
    theme
}

pub(crate) fn win(width: f32, height: f32) -> Size<Pixels> {
    size(px(width), px(height))
}

pub(crate) fn draw(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

pub(crate) fn resize_and_draw(cx: &mut VisualTestContext, win_size: Size<Pixels>) {
    cx.simulate_resize(win_size);
    draw(cx);
}

pub(crate) fn mount_view<V: Render + 'static>(
    cx: &mut TestAppContext,
    win_size: Size<Pixels>,
    build: impl FnOnce(&mut Window, &mut Context<V>) -> V,
) -> (Entity<V>, &mut VisualTestContext) {
    let (view, vcx) = cx.add_window_view(build);
    resize_and_draw(vcx, win_size);
    (view, vcx)
}

pub(crate) fn click(cx: &mut VisualTestContext, pt: Point<Pixels>) {
    cx.simulate_mouse_down(pt, MouseButton::Left, Default::default());
    cx.simulate_mouse_up(pt, MouseButton::Left, Default::default());
    cx.run_until_parked();
}

pub(crate) fn click_and_draw(cx: &mut VisualTestContext, pt: Point<Pixels>) {
    click(cx, pt);
    draw(cx);
}

pub(crate) fn click_all(cx: &mut VisualTestContext, pts: &[Point<Pixels>]) {
    for &pt in pts {
        cx.simulate_mouse_down(pt, MouseButton::Left, Default::default());
        cx.simulate_mouse_up(pt, MouseButton::Left, Default::default());
    }
    cx.run_until_parked();
}

pub(crate) fn focus_and_type(cx: &mut VisualTestContext, field: &Entity<TextField>, text: &str) {
    cx.update(|window, cx| {
        field.update(cx, |f, cx| {
            f.focus(window, cx);
            f.replace_text_in_range(None, text, window, cx);
        });
    });
    cx.run_until_parked();
    draw(cx);
}

pub(crate) fn replace_field_text(cx: &mut VisualTestContext, field: &Entity<TextField>, text: &str) {
    cx.update(|window, cx| {
        field.update(cx, |f, cx| {
            let len_utf16 = f.text().encode_utf16().count();
            f.replace_text_in_range(Some(0..len_utf16), text, window, cx);
        });
    });
    cx.run_until_parked();
    draw(cx);
}
