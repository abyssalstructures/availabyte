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
                        .when(app.is_trashing, |d| d.opacity(0.5))
                        .when(!app.is_trashing, |d| {
                            d.cursor_pointer().hover(|s| s.bg(p.hover)).on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.clear_staged(cx);
                                }),
                            )
                        })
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
                .child(if app.is_trashing {
                    if cfg!(windows) {
                        "Moving to Recycle Bin..."
                    } else {
                        "Moving to Trash..."
                    }
                } else if cfg!(windows) {
                    "Move to Recycle Bin"
                } else {
                    "Move to Trash"
                }),
        )
}

pub fn render_confirm_modal(
    app: &AvailabyteApp,
    cx: &mut Context<AvailabyteApp>,
) -> impl IntoElement {
    let p = app.palette();
    let (count, bytes) = app.staged_summary();
    let staged_ids = app.coalesced_staged_nodes();
    let preview_paths: Vec<String> = app
        .tree
        .as_ref()
        .map(|tree| {
            staged_ids
                .iter()
                .take(8)
                .map(|&id| tree.full_path(id).to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    let remaining = staged_ids.len().saturating_sub(preview_paths.len());

    div()
        .id("trash-confirm-backdrop")
        .occlude()
        .absolute()
        .inset_0()
        .bg(rgba(0x00000099))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| {
                this.confirm_trash_open = false;
                cx.notify();
            }),
        )
        .flex()
        .items_center()
        .justify_center()
        .child(
            card_container(p)
                .id("trash-confirm-card")
                .w(px(480.0))
                .p_6()
                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                    cx.stop_propagation();
                })
                .flex()
                .flex_col()
                .gap_4()
                .child(
                    div()
                        .text_base()
                        .font_weight(FontWeight::BOLD)
                        .text_color(p.text_primary)
                        .child(if cfg!(windows) {
                            "Move staged items to Recycle Bin?"
                        } else {
                            "Move staged items to Trash?"
                        }),
                )
                .child(div().text_sm().text_color(p.text_secondary).child(if cfg!(windows) {
                    format!(
                        "{count} item(s) totaling {} will be moved to your OS Recycle Bin. You can restore them from Recycle Bin if needed.",
                        format_bytes(bytes)
                    )
                } else {
                    format!(
                        "{count} item(s) totaling {} will be moved to your Trash. You can restore them from Trash if needed.",
                        format_bytes(bytes)
                    )
                }))
                .when(!preview_paths.is_empty(), |this| {
                    this.child(
                        div()
                            .w_full()
                            .p_3()
                            .rounded(px(8.0))
                            .bg(p.card_alt)
                            .border_1()
                            .border_color(p.border_subtle)
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .children(preview_paths.into_iter().map(|path| {
                                div()
                                    .text_xs()
                                    .text_color(p.text_secondary)
                                    .truncate()
                                    .child(path)
                            }))
                            .when(remaining > 0, |d| {
                                d.child(
                                    div()
                                        .pt_1()
                                        .text_xs()
                                        .text_color(p.text_muted)
                                        .child(format!("… and {remaining} more item(s)")),
                                )
                            }),
                    )
                })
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
                                .child(if cfg!(windows) {
                                    "Move to Recycle Bin"
                                } else {
                                    "Move to Trash"
                                }),
                        ),
                ),
        )
}
