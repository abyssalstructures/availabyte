use availabyte_core::{DiskTree, InsightGroup, InsightKind, NodeId, format_bytes, format_count};
use gpui::{Context, Div, FontWeight, Role, Stateful, div, prelude::*, px};

use crate::state::{AvailabyteApp, INSIGHT_PAGE_SIZE};
use crate::theme::ThemePalette;
use crate::ui::scrollbar::render_vertical_scrollbar;
use crate::ui::{PathTooltip, card_container, pill_badge};

pub(super) fn suggestion_row(
    index: usize,
    group: &InsightGroup,
    p: ThemePalette,
    cx: &mut Context<AvailabyteApp>,
) -> Div {
    let action_label = if group.items.is_empty() { "Details" } else { "Review" };
    div()
        .flex_none()
        .px_3()
        .py(px(8.0))
        .rounded(px(8.0))
        .bg(p.card_alt)
        .border_1()
        .border_color(p.border_subtle)
        .flex()
        .flex_wrap()
        .items_center()
        .justify_between()
        .gap_2()
        .child(
            div()
                .flex_1()
                .min_w(px(144.0))
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text_primary)
                        .truncate()
                        .child(group.title.clone()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(p.text_secondary)
                        .truncate()
                        .child(group.subtitle.clone()),
                ),
        )
        .child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .justify_between()
                .gap_2()
                .child(pill_badge(
                    format_bytes(group.total_bytes),
                    p.accent_soft,
                    p.primary_btn_fg,
                ))
                .child(
                    action(("review-insight", index), action_label, p)
                        .aria_label(format!("View details for {}", group.title))
                        .on_click(
                            cx.listener(move |this, _, _, cx| this.review_insight(index, cx)),
                        ),
                ),
        )
}

pub fn render_insights(app: &AvailabyteApp, cx: &mut Context<AvailabyteApp>) -> impl IntoElement {
    let p = app.palette();
    let Some(tree) = app.tree.as_deref() else {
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
    let total = app
        .included_insights()
        .filter(|(_, group)| !group.items.is_empty())
        .map(|(_, group)| group.total_bytes)
        .fold(0, u64::saturating_add);

    let summary = card_container(p)
        .flex_none()
        .p_4()
        .mr(px(22.0))
        .flex()
        .items_center()
        .gap_3()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .text_base()
                        .font_weight(FontWeight::BOLD)
                        .text_color(p.text_primary)
                        .truncate()
                        .child(format!("Cleanup suggestions for {}", tree.root_path.display())),
                )
                .child(div().text_xs().text_color(p.text_secondary).child(
                    if app.insights.is_empty() {
                        "No cleanup suggestions for this scan."
                    } else {
                        "Expand a group to review paths. Excluded types stay out of the total and suggestions on all drives."
                    },
                )),
        )
        .child(pill_badge(
            format!("{} for review", format_bytes(total)),
            p.accent_soft,
            p.primary_btn_fg,
        ));

    div()
        .size_full()
        .flex()
        .flex_col()
        .gap_2()
        .child(summary)
        .child(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .gap_2()
                .child(
                    div()
                        .id("insights-scroll")
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .overflow_y_scroll()
                        .track_scroll(&app.insights_scroll)
                        .flex()
                        .flex_col()
                        .gap_2()
                        .pb_2()
                        .children(
                            app.insights
                                .iter()
                                .enumerate()
                                .map(|(index, group)| insight_card(app, tree, index, group, cx)),
                        ),
                )
                .child(render_vertical_scrollbar(
                    "insights-sb",
                    app.insights_scroll.clone(),
                    app.is_dragging_scrollbar("insights-sb"),
                    p,
                    cx,
                )),
        )
        .into_any_element()
}

fn insight_card(
    app: &AvailabyteApp,
    tree: &DiskTree,
    index: usize,
    group: &InsightGroup,
    cx: &mut Context<AvailabyteApp>,
) -> Div {
    let p = app.palette();
    let kind = group.kind;
    let included = group.is_included(&app.settings);
    let expanded = !group.items.is_empty() && app.expanded_insight == Some(kind);
    let shown = group.items.len().min(app.insight_limit);
    let can_stage = included && !app.is_trashing;
    let mut staged = 0;
    let mut unstaged = shown;
    if included && !app.staged_nodes.is_empty() {
        for (i, id) in group.items.iter().enumerate() {
            if app.staged_nodes.contains(id) {
                staged += 1;
                if i < shown {
                    unstaged -= 1;
                }
            }
        }
    }
    let toggle = cx.listener(move |this, _: &gpui::ClickEvent, _, cx| {
        this.expanded_insight = (!expanded).then_some(kind);
        this.insight_limit = INSIGHT_PAGE_SIZE;
        cx.notify();
    });
    card_container(p)
        .flex_none()
        .p_3()
        .flex()
        .flex_col()
        .gap_3()
        .when(expanded && included, |d| d.border_color(p.primary_btn_border))
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .id(("insight-toggle", index))
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap_3()
                        .when(shown > 0, |d| {
                            d.cursor_pointer()
                                .role(Role::Button)
                                .aria_expanded(expanded)
                                .aria_label(format!("{} {}", if expanded { "Collapse" } else { "Review" }, group.title))
                                .on_click(toggle)
                                .child(
                                    div()
                                        .w(px(12.0))
                                        .text_color(p.text_secondary)
                                        .text_xs()
                                        .child(if expanded { "▼" } else { "▶" }),
                                )
                        })
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .flex()
                                .flex_col()
                                .gap(px(2.0))
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(if included { p.text_primary } else { p.text_secondary })
                                        .truncate()
                                        .child(group.title.clone()),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(p.text_secondary)
                                        .child(group.subtitle.clone()),
                                ),
                        ),
                )
                .when(!included, |d| {
                    d.child(pill_badge("Excluded", p.card_alt, p.text_secondary))
                })
                .when(staged > 0, |d| {
                    d.child(pill_badge(format!("{staged} staged"), p.success_soft, p.success))
                })
                .child(
                    div()
                        .flex_none()
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(if included { p.primary_btn_fg } else { p.text_secondary })
                        .child(format_bytes(group.total_bytes)),
                )
                .when(!app.is_trashing, |d| {
                    if let InsightKind::Cache(cache) = kind {
                        let label = if included { "Exclude type" } else { "Include type" };
                        d.child(
                            action(("cache-inclusion", index), label, p)
                                .aria_label(format!("{label} {}", cache.label()))
                                .on_click(cx.listener(move |this, _, _, cx| this.toggle_cache_type(cache, cx))),
                        )
                    } else {
                        d
                    }
                }),
        )
        .when(expanded && shown > 0, |card| {
            card.child(
                div()
                    .pt_2()
                    .border_t_1()
                    .border_color(p.border)
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .pb_1()
                            .flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_xs()
                                    .text_color(p.text_secondary)
                                    .child(match kind {
                                        InsightKind::Cache(cache) => cache.guidance(),
                                        _ => "Review these files before staging them for removal.",
                                    }),
                            )
                            .when(can_stage && shown > 1 && unstaged > 0, |d| {
                                let label = if shown < group.items.len() {
                                    format!("Stage {unstaged} shown")
                                } else if unstaged < shown {
                                    format!("Stage {unstaged} more")
                                } else {
                                    let unit = if matches!(kind, InsightKind::Cache(_)) { "folders" } else { "files" };
                                    format!("Stage {shown} {unit}")
                                };
                                d.child(
                                    action(("stage-group", index), label, p)
                                        .bg(p.primary_btn_bg)
                                        .border_color(p.primary_btn_border)
                                        .text_color(p.primary_btn_fg)
                                        .on_click(cx.listener(move |this, _, _, cx| this.stage_insight(kind, cx))),
                                )
                            }),
                    )
                    .children(group.items[..shown].iter().map(|&id| {
                        insight_item(app, tree, id, can_stage, cx)
                    }))
                    .when(shown < group.items.len(), |d| {
                        let remaining = group.items.len() - shown;
                        d.child(
                            action(
                                ("insight-more", index),
                                format!("Show {} more · {} remaining", remaining.min(INSIGHT_PAGE_SIZE), format_count(remaining as u64)),
                                p,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.insight_limit += INSIGHT_PAGE_SIZE;
                                cx.notify();
                            })),
                        )
                    }),
            )
        })
}

fn insight_item(
    app: &AvailabyteApp,
    tree: &DiskTree,
    id: NodeId,
    can_stage: bool,
    cx: &mut Context<AvailabyteApp>,
) -> Div {
    let p = app.palette();
    let staged = app.staged_nodes.contains(&id);
    let path = tree.full_path(id).display().to_string();
    let tooltip = path.clone();
    div()
        .px_3()
        .py(px(6.0))
        .rounded(px(8.0))
        .bg(p.card_alt)
        .flex()
        .items_center()
        .gap_3()
        .child(
            div()
                .id(("insight-path", id.index()))
                .flex_1()
                .min_w_0()
                .text_xs()
                .text_color(p.text_primary)
                .truncate()
                .child(path.clone())
                .tooltip(move |_, cx| {
                    cx.new(|_| PathTooltip {
                        path: tooltip.clone(),
                        palette: p,
                    })
                    .into()
                }),
        )
        .child(
            div()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(p.text_secondary)
                .child(format_bytes(tree.size_of(id, app.settings.size_metric))),
        )
        .child(
            action(("insight-reveal", id.index()), "Reveal", p)
                .aria_label(format!("Reveal {path}"))
                .on_click(cx.listener(move |this, _, _, cx| this.reveal_node(id, cx))),
        )
        .when(can_stage, |row| {
            let label = if staged { "Unstage" } else { "Stage" };
            row.child(
                action(("insight-stage", id.index()), label, p)
                    .aria_label(format!("{label} {path}"))
                    .when(staged, |d| {
                        d.bg(p.primary_btn_bg)
                            .border_color(p.primary_btn_border)
                            .text_color(p.primary_btn_fg)
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_stage(id, cx))),
            )
        })
}

fn action(
    id: (&'static str, usize),
    label: impl Into<gpui::SharedString>,
    p: ThemePalette,
) -> Stateful<Div> {
    let label = label.into();
    div()
        .id(id)
        .role(Role::Button)
        .aria_label(label.clone())
        .flex_none()
        .px(px(10.0))
        .py(px(5.0))
        .rounded(px(6.0))
        .bg(p.card)
        .border_1()
        .border_color(p.border)
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(p.text_primary)
        .cursor_pointer()
        .hover(|s| s.bg(p.hover).border_color(p.primary_btn_border))
        .child(label)
}
