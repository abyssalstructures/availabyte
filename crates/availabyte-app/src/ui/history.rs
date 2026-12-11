use availabyte_core::{format_bytes, format_count, format_relative_time, format_signed_bytes};
use gpui::{Context, FontWeight, MouseButton, div, prelude::*, px};

use crate::state::{AvailabyteApp, unix_now_secs};
use crate::ui::scrollbar::render_vertical_scrollbar;
use crate::ui::{card_container, pill_badge};

pub fn render_history(app: &AvailabyteApp, cx: &mut Context<AvailabyteApp>) -> impl IntoElement {
    let p = app.palette();
    let now = unix_now_secs();

    div()
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .flex_row()
        .gap_2()
        .child(
            div()
                .id("history-scroll")
                .flex_1()
                .min_w_0()
                .h_full()
                .overflow_y_scroll()
                .track_scroll(&app.history_scroll)
                .child(
                    div()
                        .w_full()
                        .pb_2()
                        .flex()
                        .flex_col()
                        .gap_4()
        .child(
            card_container(p)
                .p_4()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .text_base()
                                .font_weight(FontWeight::BOLD)
                                .text_color(p.text_primary)
                                .child("Snapshots & Disk Growth Diff"),
                        )
                        .child(div().text_xs().text_color(p.text_secondary).child(
                            "Save lightweight snapshots of any scan and compare two points in time to see exactly what grew.",
                        )),
                )
                .when(app.tree.is_some(), |this| {
                    this.child(
                        div()
                            .id("btn-save-snap")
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
                                    this.save_current_snapshot(cx);
                                }),
                            )
                            .child("Save Snapshot of Current Scan"),
                    )
                }),
        )
        // Saved snapshots list
        .child(
            card_container(p)
                .p_4()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text_primary)
                        .child(format!("Saved Snapshots ({})", app.snapshots.len())),
                )
                .when(app.snapshots.is_empty(), |this| {
                    this.child(
                        div()
                            .py_3()
                            .text_xs()
                            .text_color(p.text_muted)
                            .child("No snapshots saved yet. Scan a drive and click \"Save Snapshot\"."),
                    )
                })
                .children(app.snapshots.iter().enumerate().map(|(idx, snap)| {
                    let prev_same_root_idx = ((idx + 1)..app.snapshots.len())
                        .find(|&j| app.snapshots[j].root_path.eq_ignore_ascii_case(&snap.root_path));
                    div()
                        .id(("snap-row", idx))
                        .px_3()
                        .py(px(8.0))
                        .rounded(px(8.0))
                        .bg(p.card_alt)
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(p.text_primary)
                                        .child(format!(
                                            "{} · {}",
                                            snap.root_path,
                                            format_relative_time(snap.timestamp_secs, now)
                                        )),
                                )
                                .child(div().text_xs().text_color(p.text_muted).child(format!(
                                    "{} · {} files · {}",
                                    format_bytes(snap.total_allocated),
                                    format_count(snap.file_count),
                                    snap.id
                                ))),
                        )
                        .when_some(prev_same_root_idx, |d, prev_idx| {
                            d.child(
                                div()
                                    .id(("compare-snap", idx))
                                    .px_3()
                                    .py(px(5.0))
                                    .rounded(px(6.0))
                                    .bg(p.card)
                                    .border_1()
                                    .border_color(p.border)
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(p.accent)
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            this.compare_snapshots(prev_idx, idx, cx);
                                        }),
                                    )
                                    .child("Compare with Previous"),
                            )
                        })
                })),
        )
        // Diff results
        .when_some(app.selected_diff.as_ref(), |this, (_, _, diff)| {
            let delta_badge = if diff.net_delta >= 0 {
                pill_badge(format_signed_bytes(diff.net_delta), p.danger_soft, p.danger)
            } else {
                pill_badge(
                    format_signed_bytes(diff.net_delta),
                    p.success_soft,
                    p.success,
                )
            };

            this.child(
                card_container(p)
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(p.text_primary)
                                    .child("Folder Changes"),
                            )
                            .child(delta_badge),
                    )
                    .children(diff.entries.iter().take(40).enumerate().map(|(idx, e)| {
                        let grew = e.delta_bytes > 0;
                        div()
                            .id(("diff-row", idx))
                            .px_3()
                            .py(px(6.0))
                            .rounded(px(6.0))
                            .bg(p.card_alt)
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.text_primary)
                                    .child(e.rel_path.clone()),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_3()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(p.text_muted)
                                            .child(format!(
                                                "{} → {}",
                                                format_bytes(e.old_bytes),
                                                format_bytes(e.new_bytes)
                                            )),
                                    )
                                    .child(pill_badge(
                                        format_signed_bytes(e.delta_bytes),
                                        if grew { p.danger_soft } else { p.success_soft },
                                        if grew { p.danger } else { p.success },
                                    )),
                            )
                    })),
            )
        })
                )
        )
        .child(render_vertical_scrollbar(
            "history-sb",
            app.history_scroll.clone(),
            app.is_dragging_scrollbar("history-sb"),
            p,
            cx,
        ))
        .into_any_element()
}
