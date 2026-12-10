use availabyte_core::format_bytes;
use gpui::{Context, FontWeight, MouseButton, div, prelude::*, px};

use crate::state::AvailabyteApp;
use crate::ui::scrollbar::render_vertical_scrollbar;
use crate::ui::{card_container, pill_badge};

pub fn render_insights(app: &AvailabyteApp, cx: &mut Context<AvailabyteApp>) -> impl IntoElement {
    let p = app.palette();
    let Some(tree) = app.tree.clone() else {
        return card_container(p)
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .text_sm()
            .text_color(p.text_muted)
            .child("Scan a drive or folder first to surface Smart Insights.")
            .into_any_element();
    };

    let metric = app.settings.size_metric;
    let total_reclaimable: u64 = app
        .insights
        .iter()
        .filter(|g| !g.items.is_empty())
        .map(|g| g.total_bytes)
        .sum();

    div()
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .flex_row()
        .gap_2()
        .child(
            div()
                .id("insights-scroll")
                .flex_1()
                .min_w_0()
                .h_full()
                .overflow_y_scroll()
                .track_scroll(&app.insights_scroll)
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
                                .child("Smart Space Insights"),
                        )
                        .child(div().text_xs().text_color(p.text_secondary).child(
                            "Automatically detects rebuildable dev caches, stale installers, large cold files, and hidden shadow/system space.",
                        )),
                )
                .child(pill_badge(
                    format!("Reclaimable candidates: {}", format_bytes(total_reclaimable)),
                    p.accent_soft,
                    p.accent,
                )),
        )
        .children(app.insights.iter().enumerate().map(|(g_idx, group)| {
            let is_expanded = app.expanded_insight == Some(g_idx);
            let group_items = group.items.clone();
            let stage_items = group.items.clone();

            card_container(p)
                .p_4()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            div()
                                .id(("insight-toggle", g_idx))
                                .flex_1()
                                .min_w_0()
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        this.expanded_insight = if this.expanded_insight == Some(g_idx) {
                                            None
                                        } else {
                                            Some(g_idx)
                                        };
                                        cx.notify();
                                    }),
                                )
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(p.text_primary)
                                        .child(group.title.clone()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(p.text_secondary)
                                        .child(group.subtitle.clone()),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(pill_badge(
                                    format_bytes(group.total_bytes),
                                    p.warning_soft,
                                    p.warning,
                                ))
                                .when(!stage_items.is_empty(), |d| {
                                    d.child(
                                        div()
                                            .id(("stage-group", g_idx))
                                            .px_3()
                                            .py(px(6.0))
                                            .rounded(px(8.0))
                                            .bg(p.card_alt)
                                            .border_1()
                                            .border_color(p.border)
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(p.text_primary)
                                            .cursor_pointer()
                                            .hover(|s| s.bg(p.hover))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    this.stage_many(&stage_items, cx);
                                                }),
                                            )
                                            .child("Stage All"),
                                    )
                                }),
                        ),
                )
                .when(is_expanded && !group_items.is_empty(), |this| {
                    this.child(
                        div()
                            .pt_2()
                            .border_t_1()
                            .border_color(p.border_subtle)
                            .flex()
                            .flex_col()
                            .gap_1()
                            .children(group_items.into_iter().take(40).enumerate().map(|(i_idx, nid)| {
                                let path_str = tree.full_path(nid).to_string_lossy().into_owned();
                                let sz = format_bytes(tree.size_of(nid, metric));
                                let staged = app.staged_nodes.contains(&nid);
                                let uid = g_idx * 1000 + i_idx;

                                div()
                                    .id(("insight-item", uid))
                                    .px_3()
                                    .py(px(7.0))
                                    .rounded(px(8.0))
                                    .bg(p.card_alt)
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_3()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_xs()
                                            .text_color(p.text_primary)
                                            .truncate()
                                            .child(path_str),
                                    )
                                    .child(
                                        div()
                                            .flex_none()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(FontWeight::SEMIBOLD)
                                                    .text_color(p.text_secondary)
                                                    .child(sz),
                                            )
                                            .child(
                                                div()
                                                    .id(("insight-reveal", uid))
                                                    .px(px(8.0))
                                                    .py(px(3.0))
                                                    .rounded(px(6.0))
                                                    .bg(p.card)
                                                    .border_1()
                                                    .border_color(p.border)
                                                    .text_xs()
                                                    .text_color(p.text_secondary)
                                                    .cursor_pointer()
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |this, _, _, cx| {
                                                            this.reveal_node(nid, cx);
                                                        }),
                                                    )
                                                    .child("Reveal"),
                                            )
                                            .child(
                                                div()
                                                    .id(("insight-stage", uid))
                                                    .px(px(9.0))
                                                    .py(px(3.0))
                                                    .rounded(px(6.0))
                                                    .bg(if staged { p.accent } else { p.card })
                                                    .border_1()
                                                    .border_color(if staged { p.accent } else { p.border })
                                                    .text_xs()
                                                    .font_weight(FontWeight::MEDIUM)
                                                    .text_color(if staged {
                                                        gpui::white().into()
                                                    } else {
                                                        p.text_primary
                                                    })
                                                    .cursor_pointer()
                                                    .on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |this, _, _, cx| {
                                                            this.toggle_stage(nid, cx);
                                                        }),
                                                    )
                                                    .child(if staged { "Staged" } else { "Stage" }),
                                            ),
                                    )
                            })),
                    )
                })
        }))
                )
        )
        .child(render_vertical_scrollbar(
            "insights-sb",
            app.insights_scroll.clone(),
            app.is_dragging_scrollbar("insights-sb"),
            p,
            cx,
        ))
        .into_any_element()
}
