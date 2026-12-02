//! About settings tab: version, storage locations, reveal in file manager, feedback link.

use gpui::{div, prelude::*, px, AnyElement, Context, FontWeight};

use crate::command_schema::BindingTarget;
use crate::components::Button;
use crate::i18n::t;
use crate::pages::settings::SettingsPage;
use crate::pages::PageEvent;
use crate::platform;
use crate::ui::styled::{h_flex, v_flex};
use crate::ui::theme::ActiveTheme;

const ABOUT_BOX_W: f32 = 500.0;
const ABOUT_PAD: f32 = 12.0;
const ABOUT_KEY_W: f32 = 90.0;
const ABOUT_GAP: f32 = 12.0;

impl SettingsPage {
    pub(super) fn render_about(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme();
        let scroll = self.scroll.clone();
        let host = platform::host(cx);
        let caps = host.capabilities().clone();

        let version = env!("CARGO_PKG_VERSION");
        let commit = option_env!("FLOWIE_COMMIT").unwrap_or("dev");
        let session = self.session.read(cx);
        let db = session.db_path.clone();
        let device_id = session.device_id.clone();
        let nodes = session.ws.tree.len();
        let config_path = self.file_service.read(cx).config_path().to_path_buf();

        let db_label = host.db_label(db.as_deref(), t!("settings.about.in_memory"));
        let settings_label = host.settings_label(&config_path);

        let version_label = self.label("version", t!("settings.about.version", version = version, commit = commit), cx);
        let values = [
            (t!("settings.about.bullets"), self.label("bullets", format!("{nodes}"), cx)),
            (t!("settings.about.data"), self.label("data", db_label, cx)),
            (t!("settings.about.device"), self.label("device", device_id, cx)),
            (t!("settings.about.settings"), self.label("settings", settings_label, cx)),
        ];
        let line = |k: &'static str, v| {
            div()
                .flex()
                .items_start()
                .gap(px(ABOUT_GAP))
                .py(px(3.))
                .child(div().w(px(ABOUT_KEY_W)).flex_none().text_color(theme.colors.muted).child(k))
                .child(div().flex_1().min_w_0().child(v))
        };

        v_flex()
            .id("about")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .items_center()
            .pt(px(28.))
            .pb_6()
            .px_6()
            .child(
                v_flex()
                    .flex_none()
                    .size(px(64.))
                    .rounded(px(15.))
                    .bg(theme.colors.accent)
                    .justify_center()
                    .gap(px(5.))
                    .px(px(12.))
                    .children([(0., 30.), (10., 22.), (10., 22.)].into_iter().map(|(indent, w)| {
                        h_flex()
                            .gap(px(4.))
                            .pl(px(indent))
                            .child(div().size(px(5.)).rounded_full().bg(theme.colors.on_accent))
                            .child(div().w(px(w)).h(px(4.)).rounded_full().bg(theme.colors.on_accent.opacity(0.9)))
                    })),
            )
            .child(div().flex_none().pt_3().text_size(px(22.)).font_weight(FontWeight::BOLD).child("Flowie"))
            .child(div().flex_none().text_color(theme.colors.muted).child(version_label))
            .child(div().flex_none().pt_2().pb_4().text_color(theme.colors.muted).child(t!("settings.about.tagline")))
            .child(
                div()
                    .w_full()
                    .max_w(px(ABOUT_BOX_W))
                    .flex_none()
                    .p(px(ABOUT_PAD))
                    .rounded(theme.radius.lg)
                    .bg(theme.colors.input_bg)
                    .children(values.into_iter().map(|(k, v)| line(k, v))),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .gap_2()
                    .mt_3()
                    .when_some(db.filter(|_| caps.supports_reveal_in_file_manager), |d, path| {
                        d.child(Button::secondary("reveal", t!("settings.about.reveal", manager = caps.file_manager_name)).on_click(
                            cx.listener(move |_, _, _, cx| {
                                platform::host(cx).reveal_in_file_manager(&path, cx);
                            }),
                        ))
                    })
                    .child(Button::secondary("feedback", t!("settings.about.feedback")).on_click(cx.listener(|_, _, _, cx| {
                        cx.emit(PageEvent::Dispatch(BindingTarget::simple("app.feedback")));
                    }))),
            )
            .into_any_element()
    }
}
