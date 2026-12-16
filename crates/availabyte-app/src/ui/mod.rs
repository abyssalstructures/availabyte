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

use gpui::{Div, FontWeight, SharedString, div, prelude::*, px};

use crate::theme::ThemePalette;

pub fn card_container(p: ThemePalette) -> Div {
    div()
        .bg(p.card)
        .border_1()
        .border_color(p.border)
        .rounded(px(12.0))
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
