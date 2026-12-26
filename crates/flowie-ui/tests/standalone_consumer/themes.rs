use gpui::{div, prelude::*, px, AnyElement, Context, Render, ScrollHandle, TestAppContext, Window};

use flowie_ui::components::outline::{outline_dot, OutlineDotStyle};
use flowie_ui::components::settings::ShortcutList;
use flowie_ui::ui::styled::v_flex;
use flowie_ui::ui::theme::{ActiveTheme, ThemeOptions};

use crate::palette::StandalonePaletteConsumer;
use crate::sidebar::StandaloneSidebarConsumer;
use crate::{draw, init_theme, mount_view, win};

#[gpui::test]
fn ui_components_render_across_light_and_dark_themes_without_platform_or_db(cx: &mut TestAppContext) {
    for (dark, ui_size, win_size) in [(false, 13, win(1280., 800.)), (true, 18, win(360., 640.))] {
        let theme = init_theme(cx, ThemeOptions { dark, ui_size, ..Default::default() });

        let (sidebar, vcx) = mount_view(cx, win_size, |_, _| StandaloneSidebarConsumer::new(theme, 200. * theme.ui_scale));
        sidebar.read_with(vcx, |s, _| assert!(s.scroll.bounds().size.height > px(0.)));

        let (palette, vcx) = mount_view(vcx, win_size, |_, cx| StandalonePaletteConsumer::new(cx));
        palette.read_with(vcx, |p, _| assert!(p.scroll.bounds().size.height > px(0.)));
    }
}

struct StandaloneMonthGridAndChromeConsumer {
    compact_header: bool,
    scroll: ScrollHandle,
}

impl Render for StandaloneMonthGridAndChromeConsumer {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        use flowie_ui::components::calendar::{
            days_in_month, first_weekday_monday0, iso_date, month_title, month_week_rows, month_weekday_header, shift_month,
            weekday_labels, MonthGridMetrics, CALENDAR_GAP,
        };
        use flowie_ui::components::outline::header::{outline_page_header, outline_references_slot};
        use flowie_ui::components::outline::outline_text_row;

        let theme = cx.theme();
        let (year, month) = shift_month((2026, 12), 0);
        let days = days_in_month(year, month).unwrap();
        let lead = first_weekday_monday0(year, month).unwrap() as usize;
        let metrics = MonthGridMetrics { column: px(32.), row: px(28.), gap: px(CALENDAR_GAP), medium_weekdays: true };
        let day_cells: Vec<AnyElement> = (1..=days)
            .map(|d| {
                div().id(iso_date(year, month, d)).flex_none().w(metrics.column).h(metrics.row).child(d.to_string()).into_any_element()
            })
            .collect();
        let grid = v_flex()
            .gap(px(2.))
            .child(div().child(month_title(year, month)))
            .child(month_weekday_header(weekday_labels(), metrics, &theme))
            .children(month_week_rows(lead, day_cells, metrics));

        let refs_slot = outline_references_slot(56., &theme, Some(div().child("3").into_any_element()));
        let page_header =
            outline_page_header(&theme, 44., self.compact_header, None, Some("Auxiliary Root".into()), Some("No match".into()));
        let quote_dot = outline_dot(theme, &theme.content, OutlineDotStyle { hover_only: true, ..Default::default() });
        let caption_row = outline_text_row(
            &theme,
            true,
            theme.content.note.line_height,
            div().child("Image caption").into_any_element(),
            Some(div().w(px(20.)).child("1").into_any_element()),
        );
        let shortcuts = ShortcutList::new(&theme, false);
        let empty_shortcuts = shortcuts.empty_state("No shortcut matches");

        v_flex()
            .id("standalone-l3-chrome-host")
            .size_full()
            .track_scroll(&self.scroll)
            .child(grid)
            .child(refs_slot)
            .child(page_header)
            .child(div().group("row").child(quote_dot).child(caption_row))
            .child(empty_shortcuts)
    }
}

#[gpui::test]
fn shared_month_grid_and_l3_chrome_helpers_render_standalone_across_themes(cx: &mut TestAppContext) {
    use flowie_ui::platform::WindowFrameStyle;

    for dark in [false, true] {
        let theme = init_theme(cx, ThemeOptions { dark, ..Default::default() });
        let frame_style = WindowFrameStyle::from_theme(&theme);
        assert_eq!(frame_style.dark, theme.dark);
        assert_eq!(frame_style.bg, theme.colors.bg);
        assert_eq!(frame_style.border, theme.colors.border);
        assert_eq!(frame_style.divider, theme.colors.divider);
        assert_eq!(frame_style.text, theme.colors.text);

        let (view, vcx) = mount_view(cx, win(480., 640.), |_, _| StandaloneMonthGridAndChromeConsumer {
            compact_header: false,
            scroll: ScrollHandle::new(),
        });

        let (grid_b, refs_b, header_b, row_b, empty_b) = view.read_with(vcx, |v, _| {
            (
                v.scroll.bounds_for_item(0).expect("month grid bounds"),
                v.scroll.bounds_for_item(1).expect("references slot bounds"),
                v.scroll.bounds_for_item(2).expect("page header bounds"),
                v.scroll.bounds_for_item(3).expect("quote/caption row bounds"),
                v.scroll.bounds_for_item(4).expect("shortcut empty state bounds"),
            )
        });
        assert!(grid_b.size.height > px(140.));
        assert_eq!(refs_b.size.width, px(56.));
        assert!(header_b.size.height > px(24.));
        assert!(row_b.size.height > px(0.));
        assert!(empty_b.size.height > px(0.));

        view.update(vcx, |v, cx| {
            v.compact_header = true;
            cx.notify();
        });
        draw(vcx);
        let compact_header_b = view.read_with(vcx, |v, _| v.scroll.bounds_for_item(2).expect("compact header spacer"));
        assert_eq!(compact_header_b.size.height, px(6.));
    }
}
