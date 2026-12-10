use availabyte_core::format_bytes;
use gpui::{Context, FontWeight, MouseButton, div, prelude::*, px, rgba};

use crate::state::AvailabyteApp;
use crate::ui::card_container;

pub fn render_staging_bar(
    app: &AvailabyteApp,
    cx: &mut Context<AvailabyteApp>,
) -> impl IntoElement {
    let p = app.palette();
    let (count, bytes) = app.staged_summary();

    div()
        .h(px(58.0))
        .w_full()
        .flex_none()
        .px_5()
        .bg(p.sidebar)
        .border_t_1()
        .border_color(p.border)
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text_primary)
                        .child(format!(
                            "{count} item(s) staged · {}",
                            format_bytes(bytes)
                        )),
                )
                .child(
                    div()
                        .id("btn-clear-staged")
                        .px_2()
                        .py_1()
                        .rounded(px(6.0))
                        .text_xs()
                        .text_color(p.text_secondary)
                        .cursor_pointer()
                        .hover(|s| s.bg(p.hover))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.clear_staged(cx);
                            }),
                        )
                        .child("Clear"),
                ),
        )
        .child(
            div()
                .id("btn-move-to-trash")
                .px_4()
                .py_2()
                .rounded(px(8.0))
                .bg(p.primary_btn_bg)
                .border_1()
                .border_color(p.primary_btn_border)
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.primary_btn_fg)
                .cursor_pointer()
                .hover(|s| s.bg(p.primary_btn_hover_bg).border_color(p.accent))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _, _, cx| {
                        this.request_trash_staged(cx);
                    }),
                )
                .child("Move to Recycle Bin"),
        )
}

pub fn render_confirm_modal(
    app: &AvailabyteApp,
    cx: &mut Context<AvailabyteApp>,
) -> impl IntoElement {
    let p = app.palette();
    let (count, bytes) = app.staged_summary();

    div()
        .id("trash-confirm-backdrop")
        .absolute()
        .inset_0()
        .bg(rgba(0x00000099))
        .flex()
        .items_center()
        .justify_center()
        .child(
            card_container(p)
                .w(px(440.0))
                .p_6()
                .flex()
                .flex_col()
                .gap_4()
                .child(
                    div()
                        .text_base()
                        .font_weight(FontWeight::BOLD)
                        .text_color(p.text_primary)
                        .child("Move staged items to Recycle Bin?"),
                )
                .child(div().text_sm().text_color(p.text_secondary).child(format!(
                    "{count} item(s) totaling {} will be moved to your OS Recycle Bin. You can restore them from Recycle Bin if needed.",
                    format_bytes(bytes)
                )))
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap_2()
                        .child(
                            div()
                                .id("modal-cancel-trash")
                                .px_4()
                                .py_2()
                                .rounded(px(8.0))
                                .bg(p.card_alt)
                                .border_1()
                                .border_color(p.border)
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.text_primary)
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.confirm_trash_open = false;
                                        cx.notify();
                                    }),
                                )
                                .child("Cancel"),
                        )
                        .child(
                            div()
                                .id("modal-confirm-trash")
                                .px_4()
                                .py_2()
                                .rounded(px(8.0))
                                .bg(p.danger)
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(gpui::white())
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.commit_trash_staged(cx);
                                    }),
                                )
                                .child("Move to Recycle Bin"),
                        ),
                ),
        )
}
