use gpui::{div, prelude::*, px, rgb, size, App, Bounds, Context, Window, WindowBounds, WindowOptions};
use mathglyph::{layout_stix_tolerant, load_fonts, math};

struct Demo;
const FORMULAS: &[(&str, bool)] = &[
    (r"v^2-v_0^2=2as,\quad E=\frac12 mv^2", false),
    (r"\frac{\partial^2u}{\partial t^2}=c^2\frac{\partial^2u}{\partial x^2}", true),
    (r"\sum_{n=1}^{\infty}\frac{1}{n^2}=\frac{\pi^2}{6}", true),
    (r"\left(\frac{1+\sqrt{a^2+b^2}}{x_i^{n+1}}\right)^2", true),
    (r"\left(\begin{matrix}a&b\\c&d\end{matrix}\right)", true),
    (r"\frac{1}{", false),
];
impl Render for Demo {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(rgb(0xffffff))
            .text_color(rgb(0x202020))
            .text_size(px(14.))
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().flex().child(div().w(px(300.)).child("KaTeX (default)")).child("STIX Two Math (experimental)"))
            .children(FORMULAS.iter().map(|(src, display)| {
                let prototype = layout_stix_tolerant(src, *display, "#dc2626");
                let label = match &prototype {
                    Ok(v) if v.fallback.is_none() => "STIX",
                    _ => "KaTeX fallback",
                };
                let alternative = prototype.map(|v| v.result.layout);
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(div().w(px(300.)).child(math(*src, *display)))
                    .child(div().w(px(300.)).child(math(*src, *display).with_layout(alternative)))
                    .child(label)
            }))
    }
}
fn main() {
    gpui_platform::application().run(|cx: &mut App| {
        load_fonts(cx);
        let bounds = Bounds::centered(None, size(px(830.), px(600.)), cx);
        cx.open_window(WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() }, |_, cx| {
            cx.new(|_| Demo)
        })
        .detach();
        cx.activate(true);
    });
}
