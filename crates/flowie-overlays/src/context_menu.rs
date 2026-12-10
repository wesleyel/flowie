//! Standalone right-click bullet context menu, decoupled from `NodePage`.

use flowie_core::{BlockKind, NodeId};
use gpui::{
    div, prelude::*, px, AnyElement, Context, Entity, EventEmitter, FocusHandle, MouseDownEvent, Pixels, Point, Render, ScrollHandle,
    Window,
};

use flowie_commands::builtin::block_kinds;
use flowie_commands::{icons, keymap, ActionId};
use flowie_services::session::{ago, date_time, DocumentSession};
use flowie_ui::components::menu::{max_menu_height, place, MenuCard, MenuCell, MenuHeading, MenuItem, MenuSeparator};
use flowie_ui::components::VisualIcon;
use flowie_ui::config::ConfigStore;
use flowie_ui::i18n::t;
use flowie_ui::ui::icons::{icon, SM};
use flowie_ui::ui::styled::v_flex;
use flowie_ui::ui::theme::ActiveTheme;

#[derive(Clone, Debug)]
pub enum ContextMenuEvent {
    ZoomIn(NodeId),
    ExpandSubtree { ids: Vec<NodeId>, level: usize },
    ToggleComplete(Vec<NodeId>),
    ToggleStar(NodeId),
    ToggleTemplate(NodeId),
    EditTemplate(NodeId),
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
        let chip = |act: ActionId| keymap::primary_key_for_action(act, cfg);
        let has_kids = ids.iter().any(|id| s.ws.tree.has_children(s.ws.tree.source(*id)));
        let all_done = ids.iter().all(|id| s.ws.tree.node(s.ws.tree.source(*id)).completed);
        let starred = s.ws.tree.is_starred(first);
        let is_template = s.is_template(first);
        let kind = s.ws.tree.kind(first);
        let same_kind = ids.iter().all(|id| s.ws.tree.kind(*id) == kind);
        let has_unread = single && s.unread(first).is_some();

        let mk_row = |ix: usize, icon_val: VisualIcon, label: String, shortcut: Option<String>, danger: bool, ev: ContextMenuEvent| {
            MenuItem::new(("bullet-menu-item", ix), icon_val, label)
                .shortcut(shortcut)
                .danger(danger)
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(ev.clone())))
        };
        let mk_act = |ix: usize, act: ActionId, label: String, danger: bool, ev: ContextMenuEvent| {
            mk_row(ix, act.icon(), label, chip(act), danger, ev)
        };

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
            c = c.child(mk_act(0, ActionId::ZoomIn, ActionId::ZoomIn.label().into(), false, ContextMenuEvent::ZoomIn(first)));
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

        let done_label = if all_done { t!("bullet_menu.uncomplete") } else { ActionId::Complete.label() };
        c = c.child(mk_act(3, ActionId::Complete, done_label.into(), false, ContextMenuEvent::ToggleComplete(ids.clone())));
        if single {
            let star_label = if starred { t!("bullet_menu.unstar") } else { t!("bullet_menu.star") };
            c = c.child(mk_act(4, ActionId::Star, star_label.into(), false, ContextMenuEvent::ToggleStar(first)));
            let tpl_label = if is_template { t!("bullet_menu.remove_template") } else { t!("bullet_menu.save_template") };
            c = c.child(mk_act(5, ActionId::ToggleTemplate, tpl_label.into(), false, ContextMenuEvent::ToggleTemplate(first)));
            if is_template {
                c = c.child(mk_row(
                    16,
                    icons::settings_tab_svg(flowie_ui::command_schema::SettingsTabId::Editor).into(),
                    t!("bullet_menu.edit_template").into(),
                    None,
                    false,
                    ContextMenuEvent::EditTemplate(first),
                ));
            }
            if has_unread {
                c = c.child(mk_row(
                    6,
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
            .child(div().flex().justify_between().gap(px(2.)).px_1().py_1().children(kinds))
            .child(MenuSeparator::new());

        c = c
            .child(mk_act(7, ActionId::Copy, t!("bullet_menu.copy").into(), false, ContextMenuEvent::Copy(ids.clone())))
            .child(mk_act(8, ActionId::CopyPlain, ActionId::CopyPlain.label().into(), false, ContextMenuEvent::CopyPlain(ids.clone())))
            .child(mk_row(
                9,
                icons::EXTERNAL_LINK,
                t!("bullet_menu.copy_link").into(),
                None,
                false,
                ContextMenuEvent::CopyLink(ids.clone()),
            ))
            .child(mk_act(10, ActionId::Duplicate, t!("bullet_menu.duplicate").into(), false, ContextMenuEvent::Duplicate(ids.clone())))
            .child(MenuSeparator::new());

        c = c
            .child(mk_act(11, ActionId::MoveTo, ActionId::MoveTo.label().into(), false, ContextMenuEvent::MoveTo(ids.clone())))
            .child(mk_act(12, ActionId::Mirror, t!("bullet_menu.mirror_to").into(), false, ContextMenuEvent::MirrorTo(ids.clone())))
            .child(mk_act(
                13,
                ActionId::ExportMarkdown,
                ActionId::ExportMarkdown.label().into(),
                false,
                ContextMenuEvent::ExportMarkdown(ids.clone()),
            ))
            .child(mk_act(
                14,
                ActionId::ExportPackage,
                ActionId::ExportPackage.label().into(),
                false,
                ContextMenuEvent::ExportPackage(ids.clone()),
            ))
            .child(MenuSeparator::new());

        let below: usize = ids.iter().map(|id| s.ws.tree.descendants(s.ws.tree.source(*id)).len()).sum();
        let delete_label = match (single, below) {
            (true, 0) => ActionId::DeleteBullet.label().to_string(),
            (true, n) => t!("bullet_menu.delete_with_children", count = n),
            (false, _) => t!("bullet_menu.delete_count", count = ids.len()),
        };
        c = c.child(mk_act(15, ActionId::DeleteBullet, delete_label, true, ContextMenuEvent::Delete(ids.clone())));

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
