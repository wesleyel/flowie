//! Standalone share-package export modal (`Entity<PackageExportModal>`) with real `TextField`s.

use flowie_core::package::{ExportMeta, ExportOptions, Package, Person, EXTENSION};
use flowie_core::NodeId;
use gpui::{div, prelude::*, px, Context, Entity, EventEmitter, FocusHandle, FontWeight, MouseButton, Render, Window};

use crate::config::ConfigStore;
use crate::i18n::t;
use crate::pages::whats_new::running_version;
use crate::platform;
use crate::services::session::DocumentSession;
use crate::share::size_label;
use crate::ui::button::{button, Variant};
use crate::ui::text_field::{TextField, TextFieldEvent};
use crate::ui::theme::active_theme;

#[derive(Clone, Debug)]
pub enum PackageExportEvent {
    Export { file_name: String, bytes: Vec<u8> },
    OpenGeneralSettings,
    Close,
}

pub fn safe_package_file_name(title: &str) -> String {
    let safe: String = title.chars().map(|c| if "/\\:*?\"<>|".contains(c) || c.is_control() { '-' } else { c }).take(60).collect();
    let safe = safe.trim().trim_matches('.');
    format!("{}.{EXTENSION}", if safe.is_empty() { "Flowie" } else { safe })
}

pub struct PackageExportModal {
    session: Entity<DocumentSession>,
    config: Entity<ConfigStore>,
    pub roots: Vec<NodeId>,
    pub title_field: Entity<TextField>,
    pub desc_field: Entity<TextField>,
    pub include_completed: bool,
    nodes: usize,
    bytes: usize,
    has_completed: bool,
    focus: FocusHandle,
    _subscriptions: Vec<gpui::Subscription>,
}

impl EventEmitter<PackageExportEvent> for PackageExportModal {}

impl PackageExportModal {
    pub fn open(
        roots: Vec<NodeId>,
        zoom: NodeId,
        session: Entity<DocumentSession>,
        config: Entity<ConfigStore>,
        window: &mut Window,
        cx: &mut gpui::App,
    ) -> Option<Entity<Self>> {
        let valid: Vec<NodeId> = {
            let s = session.read(cx);
            roots.into_iter().filter(|id| s.ws.tree.contains(*id)).map(|id| s.ws.tree.resolve(id)).collect()
        };
        if valid.is_empty() {
            return None;
        }
        Some(cx.new(|cx| Self::new(valid, zoom, session, config, window, cx).expect("validated export roots")))
    }

    pub fn new(
        roots: Vec<NodeId>,
        zoom: NodeId,
        session: Entity<DocumentSession>,
        config: Entity<ConfigStore>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Self> {
        let valid_roots: Vec<NodeId> = {
            let s = session.read(cx);
            roots.into_iter().filter(|id| s.ws.tree.contains(*id)).map(|id| s.ws.tree.resolve(id)).collect()
        };
        let &first = valid_roots.first()?;
        let default_title = {
            let s = session.read(cx);
            let _ = zoom;
            s.node_label(first)
        };

        let all_pkg = Self::build_package_for(&valid_roots, &default_title, "", true, session.read(cx), config.read(cx), cx);
        let open_pkg = Self::build_package_for(&valid_roots, &default_title, "", false, session.read(cx), config.read(cx), cx);
        let has_completed = all_pkg.outline.nodes.len() != open_pkg.outline.nodes.len();
        let nodes = all_pkg.outline.nodes.len();
        let bytes = all_pkg.to_bytes().len();

        let title_field =
            cx.new(|cx| TextField::new(cx).with_text(default_title.clone()).with_placeholder(t!("package.export.title_placeholder")));
        let desc_field = cx.new(|cx| TextField::new(cx).with_placeholder(t!("package.export.description_placeholder")));

        let desc_clone = desc_field.clone();
        let title_clone = title_field.clone();
        title_field.update(cx, |f, cx| {
            let desc = desc_clone.clone();
            f.set_on_tab(move |_, window, cx| {
                desc.update(cx, |df, cx| {
                    df.focus(window, cx);
                    df.select_all_text(cx);
                });
            });
            f.focus(window, cx);
            f.select_all_text(cx);
        });
        desc_field.update(cx, |f, _| {
            let title = title_clone.clone();
            f.set_on_tab(move |_, window, cx| {
                title.update(cx, |tf, cx| {
                    tf.focus(window, cx);
                    tf.select_all_text(cx);
                });
            });
        });

        let sub_t = cx.subscribe(&title_field, |this, _, event: &TextFieldEvent, cx| match event {
            TextFieldEvent::Changed(_) => {
                this.recompute(cx);
                cx.notify();
            }
            TextFieldEvent::Submitted(_) => this.finish(cx),
            TextFieldEvent::Escape => cx.emit(PackageExportEvent::Close),
            TextFieldEvent::Blurred => {}
        });
        let sub_d = cx.subscribe(&desc_field, |this, _, event: &TextFieldEvent, cx| match event {
            TextFieldEvent::Changed(_) => {
                this.recompute(cx);
                cx.notify();
            }
            TextFieldEvent::Submitted(_) => this.finish(cx),
            TextFieldEvent::Escape => cx.emit(PackageExportEvent::Close),
            TextFieldEvent::Blurred => {}
        });

        Some(Self {
            session,
            config,
            roots: valid_roots,
            title_field,
            desc_field,
            include_completed: true,
            nodes,
            bytes,
            has_completed,
            focus: cx.focus_handle(),
            _subscriptions: vec![sub_t, sub_d],
        })
    }

    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.title_field.update(cx, |f, cx| f.focus(window, cx));
    }

    fn build_package_for(
        roots: &[NodeId],
        title: &str,
        description: &str,
        include_completed: bool,
        session: &DocumentSession,
        config_store: &ConfigStore,
        cx: &gpui::App,
    ) -> Package {
        let cfg = config_store.config();
        let author_name = {
            let trimmed = cfg.author.name.trim();
            if trimmed.is_empty() {
                platform::host(cx).full_user_name()
            } else {
                trimmed.to_string()
            }
        };
        let meta = ExportMeta {
            title: title.trim().to_string(),
            description: description.trim().to_string(),
            author: Person { id: cfg.author.id.clone(), name: author_name, device: session.device_id.clone() },
            app: format!("Flowie {}", running_version()),
        };
        match &session.ws.image_dir {
            Some(dir) => Package::export(&session.ws.tree, roots, ExportOptions { include_completed }, meta, Some(dir)),
            None => Package::export_with(&session.ws.tree, roots, ExportOptions { include_completed }, meta, |name| {
                session.read_image_bytes(name)
            }),
        }
    }

    pub fn recompute(&mut self, cx: &gpui::App) {
        let title = self.title_field.read(cx).text().to_string();
        let desc = self.desc_field.read(cx).text().to_string();
        let pkg =
            Self::build_package_for(&self.roots, &title, &desc, self.include_completed, self.session.read(cx), self.config.read(cx), cx);
        self.nodes = pkg.outline.nodes.len();
        self.bytes = pkg.to_bytes().len();
    }

    pub fn set_include_completed(&mut self, on: bool, cx: &mut Context<Self>) {
        self.include_completed = on;
        self.recompute(cx);
        cx.notify();
    }

    pub fn package_file(&self, cx: &gpui::App) -> (String, Vec<u8>) {
        let raw_title = self.title_field.read(cx).text().to_string();
        let title =
            if raw_title.trim().is_empty() { self.session.read(cx).node_label(self.roots[0]) } else { raw_title.trim().to_string() };
        let desc = self.desc_field.read(cx).text().to_string();
        let bytes =
            Self::build_package_for(&self.roots, &title, &desc, self.include_completed, self.session.read(cx), self.config.read(cx), cx)
                .to_bytes();
        (title, bytes)
    }

    fn finish(&mut self, cx: &mut Context<Self>) {
        let (title, bytes) = self.package_file(cx);
        cx.emit(PackageExportEvent::Export { file_name: safe_package_file_name(&title), bytes });
    }
}

impl Render for PackageExportModal {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = active_theme(cx);
        let cfg = self.config.read(cx).config();
        let author_name = {
            let trimmed = cfg.author.name.trim();
            if trimmed.is_empty() {
                platform::host(cx).full_user_name()
            } else {
                trimmed.to_string()
            }
        };
        let include_completed = self.include_completed;
        let label = |txt: &'static str| div().text_size(px(12.)).font_weight(FontWeight::MEDIUM).text_color(theme.muted).child(txt);

        let completed = self.has_completed.then(|| {
            div()
                .id("package-include-completed")
                .flex()
                .items_center()
                .gap_2()
                .cursor_pointer()
                .child(crate::ui::controls::checkbox(theme, include_completed))
                .child(t!("package.export.include_completed"))
                .on_click(cx.listener(move |this, _, _, cx| this.set_include_completed(!include_completed, cx)))
        });

        let author = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_1()
            .text_size(px(12.))
            .text_color(theme.muted)
            .child(t!("package.export.author", name = author_name))
            .child(
                button(theme, "package-change-author", Variant::Link)
                    .child(t!("package.export.change_author"))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(PackageExportEvent::OpenGeneralSettings))),
            );

        let buttons = div()
            .flex()
            .justify_end()
            .gap_2()
            .child(
                button(theme, "package-cancel", Variant::Secondary)
                    .child(t!("package.export.cancel"))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(PackageExportEvent::Close))),
            )
            .child(
                button(theme, "package-export", Variant::Primary)
                    .child(t!("package.export.export"))
                    .on_click(cx.listener(|this, _, _, cx| this.finish(cx))),
            );

        crate::ui::surface::scrim(theme)
            .track_focus(&self.focus)
            .items_center()
            .on_mouse_down(MouseButton::Left, cx.listener(|_, _, _, cx| cx.emit(PackageExportEvent::Close)))
            .on_key_down(cx.listener(|this, ev: &gpui::KeyDownEvent, _, cx| {
                if ev.keystroke.modifiers.modified() {
                    return;
                }
                match ev.keystroke.key.as_str() {
                    "escape" => {
                        cx.stop_propagation();
                        cx.emit(PackageExportEvent::Close);
                    }
                    "enter" => {
                        cx.stop_propagation();
                        this.finish(cx);
                    }
                    _ => {}
                }
            }))
            .child(
                crate::ui::surface::sheet(theme, "package-export-card")
                    .w(px(440.))
                    .max_w(gpui::relative(0.9))
                    .p_5()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(crate::ui::text::page_title(
                        theme,
                        t!("package.export.heading"),
                        Some(t!("package.export.summary", count = self.nodes, size = size_label(self.bytes)).into()),
                    ))
                    .child(div().flex().flex_col().gap_1().child(label(t!("package.export.title"))).child(self.title_field.clone()))
                    .child(div().flex().flex_col().gap_1().child(label(t!("package.export.description"))).child(self.desc_field.clone()))
                    .children(completed)
                    .child(div().h(px(1.)).bg(theme.divider))
                    .child(author)
                    .child(buttons),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::safe_package_file_name;

    #[test]
    fn file_names_are_safe() {
        assert_eq!(safe_package_file_name("Reading: notes/2026"), "Reading- notes-2026.flowie");
        assert_eq!(safe_package_file_name("  ..  "), "Flowie.flowie");
        assert_eq!(safe_package_file_name(&"x".repeat(100)), format!("{}.flowie", "x".repeat(60)));
    }
}
