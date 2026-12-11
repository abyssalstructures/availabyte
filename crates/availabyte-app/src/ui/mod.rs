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
