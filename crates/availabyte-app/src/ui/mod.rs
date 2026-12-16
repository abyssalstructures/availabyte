pub mod duplicates;
pub mod header;
pub mod history;
pub mod insights;
pub mod overview;
pub mod scrollbar;
pub mod settings;
pub mod sidebar;
pub mod staging_bar;
pub mod sunburst;
pub mod treemap;
pub mod window_chrome;

use gpui::{Div, FontWeight, PathBuilder, SharedString, canvas, div, point, prelude::*, px};

use crate::theme::ThemePalette;

pub fn card_container(p: ThemePalette) -> Div {
    div()
        .bg(p.card)
        .border_1()
        .border_color(p.border)
        .rounded(px(12.0))
}

fn up_label(label: &'static str, p: ThemePalette) -> Div {
    let arrow = canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let at = |x, y| bounds.origin + point(px(x), px(y));
            let mut path = PathBuilder::stroke(px(1.5));
            path.move_to(at(1.5, 6.0));
            path.line_to(at(6.0, 1.5));
            path.line_to(at(10.5, 6.0));
            path.move_to(at(6.0, 1.5));
            path.line_to(at(6.0, 11.0));
            if let Ok(path) = path.build() {
                window.paint_path(path, p.primary_btn_fg);
            }
        },
    );
    div()
        .flex()
        .items_center()
        .gap_1()
        .text_xs()
        .text_color(p.primary_btn_fg)
        .font_weight(FontWeight::SEMIBOLD)
        .child(arrow.size(px(12.0)))
        .child(label)
}

pub fn pill_badge(label: impl Into<SharedString>, bg: gpui::Rgba, fg: gpui::Rgba) -> Div {
    div()
        .px(px(8.0))
        .py(px(2.0))
        .rounded(px(999.0))
        .bg(bg)
        .text_color(fg)
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .child(label.into())
}

struct PathTooltip {
    path: String,
    palette: ThemePalette,
}

impl gpui::Render for PathTooltip {
    fn render(&mut self, _: &mut gpui::Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
        card_container(self.palette)
            .max_w(px(540.0))
            .px_3()
            .py_2()
            .text_xs()
            .text_color(self.palette.text_primary)
            .child(self.path.clone())
    }
}
