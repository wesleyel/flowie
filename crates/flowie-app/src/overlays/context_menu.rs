//! Standalone right-click bullet context menu, decoupled from `NodePage`.

use flowie_core::{BlockKind, NodeId};
use gpui::{
    div, prelude::*, px, AnyElement, Context, Entity, EventEmitter, FocusHandle, MouseDownEvent, Pixels, Point, Render, ScrollHandle,
    Window,
};

use crate::commands::builtin::block_kinds;
use crate::commands::{icons, keymap};
use crate::components::menu::{max_menu_height, place, MenuCard, MenuCell, MenuHeading, MenuItem, MenuSeparator};
use crate::components::VisualIcon;
use crate::config::ConfigStore;
use crate::i18n::t;
use crate::services::session::{ago, date_time, DocumentSession};
use crate::ui::icons::{icon, SM};
use crate::ui::styled::v_flex;
use crate::ui::theme::ActiveTheme;

#[derive(Clone, Debug)]
pub enum ContextMenuEvent {
    ZoomIn(NodeId),
    ExpandSubtree { ids: Vec<NodeId>, level: usize },
    ToggleComplete(Vec<NodeId>),
    ToggleStar(NodeId),
    ToggleTemplate(NodeId),
    MarkSeen(Vec<NodeId>),
    SetKind { ids: Vec<NodeId>, kind: BlockKind },
    Copy(Vec<NodeId>),
    CopyPlain(Vec<NodeId>),
    CopyLink(Vec<NodeId>),
    Duplicate(Vec<NodeId>),
    MoveTo(Vec<NodeId>),
    MirrorTo(Vec<NodeId>),
    ExportMarkdown(Vec<NodeId>),
    ExportPackage(Vec<NodeId>),
    Delete(Vec<NodeId>),
    Close,
}

pub struct BulletContextMenu {
    session: Entity<DocumentSession>,
    config: Entity<ConfigStore>,
    pub at: Point<Pixels>,
    pub root: NodeId,
    pub ids: Vec<NodeId>,
    scroll: ScrollHandle,
    focus: FocusHandle,
}

impl EventEmitter<ContextMenuEvent> for BulletContextMenu {}

impl BulletContextMenu {
    pub fn new(
        session: Entity<DocumentSession>,
        config: Entity<ConfigStore>,
        at: Point<Pixels>,
        root: NodeId,
        ids: Vec<NodeId>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self { session, config, at, root, ids, scroll: ScrollHandle::new(), focus }
    }

    pub fn focus(&self, window: &mut Window, cx: &mut gpui::App) {
        window.focus(&self.focus, cx);
    }

    pub fn focus_handle(&self) -> gpui::FocusHandle {
        self.focus.clone()
    }
}

impl Render for BulletContextMenu {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let s = self.session.read(cx);
        let cfg = self.config.read(cx).config();
        let ids: Vec<NodeId> = self.ids.iter().copied().filter(|id| s.ws.tree.contains(*id)).collect();
        let Some(&first) = ids.first() else {
            return div().into_any_element();
        };

        let single = ids.len() == 1;
        let chip = |id: &str| keymap::keys_for(id, cfg).into_iter().next();
        let has_kids = ids.iter().any(|id| s.ws.tree.has_children(s.ws.tree.source(*id)));
        let all_done = ids.iter().all(|id| s.ws.tree.node(s.ws.tree.source(*id)).completed);
        let starred = s.ws.tree.is_starred(first);
        let is_template = s.is_template(first);
        let kind = s.ws.tree.node(first).kind;
        let same_kind = ids.iter().all(|id| s.ws.tree.node(*id).kind == kind);
        let has_unread = single && s.unread(first).is_some();

        let mk_row = |ix: usize, icon_val: VisualIcon, label: String, shortcut: Option<String>, danger: bool, ev: ContextMenuEvent| {
            MenuItem::new(("bullet-menu-item", ix), icon_val, label)
                .shortcut(shortcut)
                .danger(danger)
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(ev.clone())))
        };
        let cmd_icon = |id: &str| icons::command_id(id).unwrap_or(VisualIcon::Svg("command"));

        let mut c = MenuCard::new("bullet-menu")
            .track_focus(&self.focus)
            .scrollable("menu-bar", &self.scroll, max_menu_height(window))
            .on_mouse_down_out(cx.listener(|_, _: &MouseDownEvent, _, cx| cx.emit(ContextMenuEvent::Close)))
            .on_key_down(cx.listener(|_, ev: &gpui::KeyDownEvent, _, cx| {
                if ev.keystroke.key == "escape" && !ev.keystroke.modifiers.modified() {
                    cx.stop_propagation();
                    cx.emit(ContextMenuEvent::Close);
                }
            }));

        if !single {
            c = c.child(MenuHeading::new(t!("bullet_menu.selected", count = ids.len())));
        }

        if single {
            c = c.child(mk_row(
                0,
                cmd_icon("nav.zoom_in"),
                t!("shortcut.zoom-in").into(),
                chip("zoom-in"),
                false,
                ContextMenuEvent::ZoomIn(first),
            ));
        }
        if has_kids {
            c = c
                .child(mk_row(
                    1,
                    icons::SUBTREE_EXPAND,
                    t!("bullet_menu.expand_all").into(),
                    None,
                    false,
                    ContextMenuEvent::ExpandSubtree { ids: ids.clone(), level: usize::MAX },
                ))
                .child(mk_row(
                    2,
                    icons::SUBTREE_COLLAPSE,
                    t!("bullet_menu.collapse_all").into(),
                    None,
                    false,
                    ContextMenuEvent::ExpandSubtree { ids: ids.clone(), level: 1 },
                ));
        }
        c = c.child(MenuSeparator::new());

        let done_label = if all_done { t!("bullet_menu.uncomplete") } else { t!("shortcut.complete") };
        c = c.child(mk_row(
            3,
            cmd_icon("outline.complete"),
            done_label.into(),
            chip("complete"),
            false,
            ContextMenuEvent::ToggleComplete(ids.clone()),
        ));
        if single {
            let star_label = if starred { t!("bullet_menu.unstar") } else { t!("bullet_menu.star") };
            c = c.child(mk_row(4, icons::STAR, star_label.into(), chip("star"), false, ContextMenuEvent::ToggleStar(first)));
            let tpl_label = if is_template { t!("bullet_menu.remove_template") } else { t!("bullet_menu.save_template") };
            c = c.child(mk_row(14, icons::TEMPLATE, tpl_label.into(), None, false, ContextMenuEvent::ToggleTemplate(first)));
            if has_unread {
                c = c.child(mk_row(
                    13,
                    icons::MARK_SEEN,
                    t!("bullet_menu.mark_seen").into(),
                    None,
                    false,
                    ContextMenuEvent::MarkSeen(ids.clone()),
                ));
            }
        }

        let current = block_kinds().find(|k| same_kind && k.0 == kind).map(|k| k.2);
        let kind_title = match current {
            Some(name) => t!("bullet_menu.kind_current", kind = name),
            None => t!("bullet_menu.kind").into(),
        };
        let kinds = block_kinds().enumerate().map(|(i, (k, icon_name, _))| {
            let on = same_kind && k == kind;
            let ids_k = ids.clone();
            MenuCell::new(("bullet-menu-kind", i), on)
                .child(icon(icon_name, SM, if on { theme.colors.accent } else { theme.colors.muted }))
                .on_click(cx.listener(move |_, _, _, cx| {
                    cx.emit(ContextMenuEvent::SetKind { ids: ids_k.clone(), kind: k });
                }))
        });
        c = c
            .child(MenuSeparator::new())
            .child(MenuHeading::new(kind_title))
            .child(div().flex().justify_between().px_1().py_1().children(kinds))
            .child(MenuSeparator::new());

        c = c
            .child(mk_row(
                5,
                cmd_icon("edit.copy"),
                t!("bullet_menu.copy").into(),
                chip("copy"),
                false,
                ContextMenuEvent::Copy(ids.clone()),
            ))
            .child(mk_row(
                15,
                cmd_icon("edit.copy_plain"),
                t!("shortcut.copy-plain").into(),
                chip("copy-plain"),
                false,
                ContextMenuEvent::CopyPlain(ids.clone()),
            ))
            .child(mk_row(
                6,
                icons::EXTERNAL_LINK,
                t!("bullet_menu.copy_link").into(),
                None,
                false,
                ContextMenuEvent::CopyLink(ids.clone()),
            ))
            .child(mk_row(
                7,
                cmd_icon("outline.duplicate"),
                t!("bullet_menu.duplicate").into(),
                chip("duplicate"),
                false,
                ContextMenuEvent::Duplicate(ids.clone()),
            ))
            .child(MenuSeparator::new());

        c = c
            .child(mk_row(8, icons::MOVE_TO, t!("shortcut.move-to").into(), chip("move-to"), false, ContextMenuEvent::MoveTo(ids.clone())))
            .child(mk_row(
                9,
                icons::MIRROR,
                t!("bullet_menu.mirror_to").into(),
                chip("mirror"),
                false,
                ContextMenuEvent::MirrorTo(ids.clone()),
            ))
            .child(mk_row(
                10,
                cmd_icon("file.export_markdown"),
                t!("shortcut.export-md").into(),
                chip("export-md"),
                false,
                ContextMenuEvent::ExportMarkdown(ids.clone()),
            ))
            .child(mk_row(
                12,
                cmd_icon("file.export_package"),
                t!("shortcut.export-package").into(),
                chip("export-package"),
                false,
                ContextMenuEvent::ExportPackage(ids.clone()),
            ))
            .child(MenuSeparator::new());

        let below: usize = ids.iter().map(|id| s.ws.tree.descendants(s.ws.tree.source(*id)).len()).sum();
        let delete_label = match (single, below) {
            (true, 0) => t!("shortcut.delete-bullet").to_string(),
            (true, n) => t!("bullet_menu.delete_with_children", count = n),
            (false, _) => t!("bullet_menu.delete_count", count = ids.len()),
        };
        c = c.child(mk_row(
            11,
            cmd_icon("outline.delete"),
            delete_label,
            chip("delete-bullet"),
            true,
            ContextMenuEvent::Delete(ids.clone()),
        ));

        if single {
            let src = s.ws.tree.source(first);
            let node = s.ws.tree.node(src);
            let mut facts =
                vec![t!("bullet_menu.created", date = date_time(node.created)), t!("bullet_menu.modified", ago = ago(node.modified))];
            let mut counts = Vec::new();
            if below > 0 {
                counts.push(t!("bullet_menu.descendants", count = below));
            }
            let links = s.ws.tree.link_count(src);
            if links > 0 {
                counts.push(t!("bullet_menu.links", count = links));
            }
            let mirrors = s.ws.tree.mirrors_of(src).len();
            if mirrors > 0 {
                counts.push(t!("bullet_menu.mirrors", count = mirrors));
            }
            if !counts.is_empty() {
                facts.push(counts.join(" · "));
            }
            c = c.child(MenuSeparator::new()).child(
                v_flex()
                    .px_2()
                    .py_1()
                    .text_size(theme.font_size.xs)
                    .line_height(px(16.))
                    .text_color(theme.colors.muted)
                    .children(facts.into_iter().map(|f| div().child(f))),
            );
        }

        let content: AnyElement = place(self.at, c);
        content
    }
}
