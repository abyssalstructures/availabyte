use std::path::Path;

use availabyte_core::{
    DiskTree, NodeId, VizMode, explain_item, format_bytes, format_count, format_relative_time,
};
use gpui::{Context, FontWeight, MouseButton, Render, Window, div, prelude::*, px, relative, uniform_list};

use crate::state::{AvailabyteApp, NavTab, ResizeTarget, unix_now_secs};
use crate::theme::ThemePalette;
use crate::ui::scrollbar::render_vertical_scrollbar;
use crate::ui::{card_container, pill_badge, sunburst, treemap};

pub fn render_overview(
    app: &AvailabyteApp,
    suggestions_width: f32,
    cx: &mut Context<AvailabyteApp>,
) -> impl IntoElement {
    let p = app.palette();

    if app.is_viewing_active_scan() {
        return render_scanning_state(app, cx).into_any_element();
    }

    let Some(tree) = app.tree.clone() else {
        return render_drive_picker(app, cx).into_any_element();
    };

    let metric = app.settings.size_metric;
    let density = app.settings.row_density;
    let now = unix_now_secs();
    let root_total = tree.size_of(app.current_root, metric);
    let chart_path = tree.full_path(app.current_root);
    let rows = app.filtered_nodes.clone();
    let staged_snapshot = app.staged_nodes.clone();
    let selected = app.selected_node;
    let is_searching = !app.search_query.trim().is_empty();
    let search_root = is_searching.then(|| chart_path.clone());
    let more_matches = !app.is_searching_tree && rows.len() < app.search_matches;
    let table_title = if !is_searching {
        format!("Top Folders & Files ({})", format_count(rows.len() as u64))
    } else if app.is_searching_tree {
        "Search Results".to_string()
    } else if more_matches {
        format!(
            "Showing {} of {} matches",
            format_count(rows.len() as u64),
            format_count(app.search_matches as u64)
        )
    } else if app.search_matches == 1 {
        "1 match".to_string()
    } else {
        format!("{} matches", format_count(app.search_matches as u64))
    };
    let cloud_disclaimer = app.active_volume_disclaimer();

    let table_scroll_handle = app.table_scroll.0.borrow().base_handle.clone();
    let dragging_suggestions = matches!(
        app.active_resize.map(|r| r.target),
        Some(ResizeTarget::SuggestionsWidth)
    );
    let dragging_top = matches!(
        app.active_resize.map(|r| r.target),
        Some(ResizeTarget::OverviewTopHeight)
    );

    let explainer = if app.settings.show_system_hints {
        app.selected_node
            .or(app.hovered_node)
            .filter(|id| tree.is_live(*id))
            .and_then(|id| {
                let path = tree.full_path(id);
                explain_item(tree.name(id), &path)
            })
    } else {
        None
    };

    div()
        .size_full()
        .flex()
        .flex_col()
        // Optional virtual cloud drive disclaimer banner (e.g., Google Drive)
        .when_some(cloud_disclaimer, |this, msg| {
            this.child(
                card_container(p)
                    .flex_none()
                    .mb_3()
                    .px_4()
                    .py_2()
                    .bg(p.card_alt)
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(pill_badge("Cloud Mount", p.accent_soft, p.accent))
                    .child(div().text_xs().text_color(p.text_secondary).child(msg)),
            )
        })
        // Top row: Storage Composition + vertical resize handle + Smart Cleanup Suggestions
        .child(
            div()
                .h(px(app.settings.overview_top_height))
                .flex_none()
                .flex()
                .items_stretch()
                // Left card: Storage Composition
                .child(
                    card_container(p)
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .overflow_hidden()
                        .p_4()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(
                            div()
                                .flex_none()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .justify_between()
                                .gap_2()
                                .when_some(app.parent_folder(), |row, parent| {
                                    row.child(up_button(tree.full_path(parent), p, cx))
                                })
                                .child(
                                    div()
                                        .id("chart-folder")
                                        .flex_1()
                                        .min_w(px(88.0))
                                        .truncate()
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(p.text_primary)
                                        .tooltip(move |_, cx| {
                                            cx.new(|_| PathTooltip {
                                                path: chart_path.display().to_string(),
                                                palette: p,
                                            })
                                            .into()
                                        })
                                        .child(if app.current_root == NodeId::ROOT {
                                            "Storage Composition".to_string()
                                        } else {
                                            tree.name(app.current_root).to_string()
                                        }),
                                )
                                .child(
                                    div()
                                        .flex_none()
                                        .p(px(2.0))
                                        .rounded(px(8.0))
                                        .bg(p.card_alt)
                                        .border_1()
                                        .border_color(p.border)
                                        .flex()
                                        .gap(px(2.0))
                                        .child(viz_toggle_pill(
                                            "viz-sunburst",
                                            "Sunburst",
                                            app.viz_mode == VizMode::Sunburst,
                                            p,
                                            cx.listener(|this, _, _, cx| {
                                                this.viz_mode = VizMode::Sunburst;
                                                this.hovered_node = None;
                                                this.hovered_other = None;
                                                cx.notify();
                                            }),
                                        ))
                                        .child(viz_toggle_pill(
                                            "viz-treemap",
                                            "Treemap",
                                            app.viz_mode == VizMode::Treemap,
                                            p,
                                            cx.listener(|this, _, _, cx| {
                                                this.viz_mode = VizMode::Treemap;
                                                this.recompute_layouts();
                                                cx.notify();
                                            }),
                                        )),
                                ),
                        )
                        .child(match app.viz_mode {
                            VizMode::Sunburst => sunburst::render_sunburst(app, cx).into_any_element(),
                            VizMode::Treemap => treemap::render_treemap(app, cx).into_any_element(),
                        }),
                )
                // Vertical drag handle between Storage Composition & Smart Cleanup Suggestions
                .child(
                    div()
                        .id("resize-suggestions")
                        .w(px(10.0))
                        .h_full()
                        .flex_none()
                        .cursor_col_resize()
                        .flex()
                        .items_center()
                        .justify_center()
                        .hover(|s| s.bg(p.hover))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                                if ev.click_count >= 2 {
                                    this.reset_single_split(ResizeTarget::SuggestionsWidth, cx);
                                } else {
                                    this.begin_resize(
                                        ResizeTarget::SuggestionsWidth,
                                        ev.position,
                                        cx,
                                    );
                                }
                            }),
                        )
                        .child(
                            div()
                                .w(px(2.0))
                                .h(px(36.0))
                                .rounded(px(999.0))
                                .bg(if dragging_suggestions {
                                    p.accent
                                } else {
                                    p.border
                                }),
                        ),
                )
                // Right card: Smart Cleanup Suggestions (scrollable with visible scrollbar)
                .child(
                    card_container(p)
                        .w(px(suggestions_width))
                        .flex_none()
                        .h_full()
                        .overflow_hidden()
                        .p_4()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(
                            div()
                                .flex_none()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(p.text_primary)
                                        .child("Smart Cleanup Suggestions"),
                                )
                                .child(
                                    div()
                                        .id("link-all-insights")
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(p.accent)
                                        .cursor_pointer()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                this.active_tab = NavTab::Insights;
                                                cx.notify();
                                            }),
                                        )
                                        .child("View all →"),
                                ),
                        )
                        .child(if app.insights.is_empty() {
                            div()
                                .flex_1()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_xs()
                                .text_color(p.text_muted)
                                .child(
                                    "No obvious dev caches, stale installers, or cold bloat found.",
                                )
                                .into_any_element()
                        } else {
                            div()
                                .flex_1()
                                .min_h_0()
                                .flex()
                                .flex_row()
                                .gap_1()
                                .child(
                                    div()
                                        .id("overview-suggestions-scroll")
                                        .flex_1()
                                        .min_w_0()
                                        .h_full()
                                        .overflow_y_scroll()
                                        .track_scroll(&app.suggestions_scroll)
                                        .child(
                                            div()
                                                .w_full()
                                                .pb_1()
                                                .flex()
                                                .flex_col()
                                                .gap_2()
                                                .children(app.insights.iter().enumerate().map(|(idx, g)| {
                                            div()
                                                .id(("suggest-row", idx))
                                                .flex_none()
                                                .px_3()
                                                .py(px(8.0))
                                                .rounded(px(8.0))
                                                .bg(p.card_alt)
                                                .border_1()
                                                .border_color(p.border_subtle)
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .gap_2()
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .flex()
                                                        .flex_col()
                                                        .gap(px(2.0))
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .font_weight(FontWeight::SEMIBOLD)
                                                                .text_color(p.text_primary)
                                                                .truncate()
                                                                .child(g.title.clone()),
                                                        )
                                                        .child(
                                                            div()
                                                                .text_xs()
                                                                .text_color(p.text_muted)
                                                                .truncate()
                                                                .child(g.subtitle.clone()),
                                                        ),
                                                )
                                                .child(
                                                    div()
                                                        .flex_none()
                                                        .flex()
                                                        .items_center()
                                                        .gap_2()
                                                        .child(pill_badge(
                                                            format_bytes(g.total_bytes),
                                                            p.accent_soft,
                                                            p.accent,
                                                        ))
                                                        .child(
                                                            div()
                                                                .id(("review-insight", idx))
                                                                .px(px(10.0))
                                                                .py(px(4.0))
                                                                .rounded(px(6.0))
                                                                .bg(p.card)
                                                                .border_1()
                                                                .border_color(p.border)
                                                                .text_xs()
                                                                .font_weight(FontWeight::MEDIUM)
                                                                .text_color(p.text_primary)
                                                                .cursor_pointer()
                                                                .hover(|s| s.bg(p.hover))
                                                                .on_mouse_down(
                                                                    MouseButton::Left,
                                                                    cx.listener(
                                                                        move |this, _, _, cx| {
                                                                            this.expanded_insight =
                                                                                Some(idx);
                                                                            this.active_tab =
                                                                                NavTab::Insights;
                                                                            cx.notify();
                                                                        },
                                                                    ),
                                                                )
                                                                .child("Review"),
                                                        ),
                                                )
                                        })),
                                        ),
                                )
                                .child(render_vertical_scrollbar(
                                    "suggestions-sb",
                                    app.suggestions_scroll.clone(),
                                    app.is_dragging_scrollbar("suggestions-sb"),
                                    p,
                                    cx,
                                ))
                                .into_any_element()
                        }),
                ),
        )
        // Horizontal drag handle between Top visualization row & Top Folders & Files table
        .child(
            div()
                .id("resize-overview-top")
                .h(px(10.0))
                .w_full()
                .flex_none()
                .cursor_row_resize()
                .flex()
                .items_center()
                .justify_center()
                .hover(|s| s.bg(p.hover))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, ev: &gpui::MouseDownEvent, _, cx| {
                        if ev.click_count >= 2 {
                            this.reset_single_split(ResizeTarget::OverviewTopHeight, cx);
                        } else {
                            this.begin_resize(ResizeTarget::OverviewTopHeight, ev.position, cx);
                        }
                    }),
                )
                .child(
                    div()
                        .h(px(2.0))
                        .w(px(48.0))
                        .rounded(px(999.0))
                        .bg(if dragging_top { p.accent } else { p.border }),
                ),
        )
        // Optional "What is this?" inline explainer strip
        .when_some(explainer, |this, exp| {
            this.child(
                card_container(p)
                    .flex_none()
                    .mb_2()
                    .px_4()
                    .py_3()
                    .bg(p.card_alt)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .flex_col()
                            .gap(px(2.0))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(pill_badge("WHAT IS THIS?", p.accent_soft, p.accent))
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(p.text_primary)
                                            .child(exp.title),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(p.warning)
                                            .child(exp.safety),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(p.text_secondary)
                                    .child(format!("{} — Tip: {}", exp.summary, exp.tip)),
                            ),
                    ),
            )
        })
        // Bottom Wide Card: Top Folders & Files virtualized table
        .child(
            card_container(p)
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .overflow_hidden()
                .child(
                    div()
                        .flex_none()
                        .px_4()
                        .py_3()
                        .border_b_1()
                        .border_color(p.border)
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(p.text_primary)
                                        .child(table_title),
                                )
                                .when(app.is_searching_tree, |d| {
                                    d.child(pill_badge("Searching...", p.accent_soft, p.accent))
                                })
                                .when(more_matches, |d| {
                                    d.child(
                                        div()
                                            .id("show-more-matches")
                                            .px_2()
                                            .py(px(2.0))
                                            .rounded(px(6.0))
                                            .bg(p.accent_soft)
                                            .text_xs()
                                            .text_color(p.accent)
                                            .cursor_pointer()
                                            .hover(|s| s.bg(p.hover))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, _, cx| this.show_more_matches(cx)),
                                            )
                                            .child("Show more"),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(p.text_muted)
                                .child(format!(
                                    "{} · {} in folder",
                                    metric.label(),
                                    format_bytes(root_total)
                                )),
                        ),
                )
                // Table column header
                .child(
                    div()
                        .flex_none()
                        .h(px(32.0))
                        .w_full()
                        .px_4()
                        .bg(p.card_alt)
                        .border_b_1()
                        .border_color(p.border_subtle)
                        .flex()
                        .items_center()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text_muted)
                        .child(div().w(px(48.0)).flex_none().child("Stage"))
                        .child(div().flex_1().min_w_0().pr_3().child(if is_searching {
                            "Name / Folder"
                        } else {
                            "Name"
                        }))
                        .child(div().w(px(136.0)).flex_none().child("Category"))
                        .child(div().w(px(116.0)).flex_none().child("Last Modified"))
                        .child(
                            div()
                                .w(px(210.0))
                                .flex_none()
                                .text_right()
                                .child(metric.label()),
                        )
                        .child(div().w(px(76.0)).flex_none().text_right().child("Action"))
                        .child(div().w(px(14.0)).flex_none()),
                )
                .when(is_searching && !app.is_searching_tree && rows.is_empty(), |d| {
                    d.child(
                        div()
                            .px_4()
                            .py_3()
                            .text_xs()
                            .text_color(p.text_secondary)
                            .child("No matches in this folder. Try fewer filters or press Esc to clear the search."),
                    )
                })
                // Virtualized list container
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .overflow_hidden()
                        .flex()
                        .flex_row()
                        .child(
                            uniform_list(
                                "folder-rows",
                                rows.len(),
                                cx.processor(
                                    move |_this, range: std::ops::Range<usize>, _window, cx| {
                                        let row_h = density.row_height_px()
                                            + if is_searching { 16.0 } else { 0.0 };
                                        let mut items = Vec::with_capacity(range.len());
                                        for ix in range {
                                            let id = rows[ix];
                                            let node = tree.node(id);
                                            let size_bytes = tree.size_of(id, metric);
                                            let frac = (size_bytes as f64 / root_total.max(1) as f64)
                                                .clamp(0.0, 1.0)
                                                as f32;
                                            let is_staged = staged_snapshot.contains(&id);
                                            let is_selected = selected == Some(id);
                                            let cat_col = p.category_color(node.category);
                                            let is_dir = node.is_dir();

                                            items.push(
                                                div()
                                                    .id(("tree-row", ix))
                                                    .w_full()
                                                    .h(px(row_h))
                                                    .px_4()
                                                    .border_b_1()
                                                    .border_color(p.border_subtle)
                                                    .bg(if is_selected {
                                                        p.active_item
                                                    } else {
                                                        gpui::transparent_black().into()
                                                    })
                                                    .hover(|s| s.bg(p.hover))
                                                    .flex()
                                                    .items_center()
                                                    // Stage checkbox
                                                    .child(
                                                        div()
                                                            .w(px(48.0))
                                                            .flex_none()
                                                            .flex()
                                                            .items_center()
                                                            .child(
                                                                div()
                                                                    .id(("stage-chk", ix))
                                                                    .size(px(16.0))
                                                                    .rounded(px(4.0))
                                                                    .border_1()
                                                                    .border_color(if is_staged {
                                                                        p.accent
                                                                    } else {
                                                                        p.border
                                                                    })
                                                                    .bg(if is_staged {
                                                                        p.accent
                                                                    } else {
                                                                        p.card_alt
                                                                    })
                                                                    .cursor_pointer()
                                                                    .flex()
                                                                    .items_center()
                                                                    .justify_center()
                                                                    .text_xs()
                                                                    .text_color(gpui::white())
                                                                    .on_mouse_down(
                                                                        MouseButton::Left,
                                                                        cx.listener(
                                                                            move |this, _, _, cx| {
                                                                                this.toggle_stage(
                                                                                    id, cx,
                                                                                );
                                                                            },
                                                                        ),
                                                                    )
                                                                    .when(is_staged, |c| {
                                                                        c.child("✓")
                                                                    }),
                                                            ),
                                                    )
                                                    // Name + icon + micro-badges
                                                    .child(
                                                        div()
                                                            .id(("row-open", ix))
                                                            .flex_1()
                                                            .min_w_0()
                                                            .overflow_hidden()
                                                            .pr_3()
                                                            .cursor_pointer()
                                                            .on_mouse_down(
                                                                MouseButton::Left,
                                                                cx.listener(move |this, _, _, cx| {
                                                                    if is_dir {
                                                                        this.drill_into(id, cx);
                                                                    } else {
                                                                        this.selected_node =
                                                                            Some(id);
                                                                        cx.notify();
                                                                    }
                                                                }),
                                                            )
                                                            .flex()
                                                            .items_center()
                                                            .gap_2()
                                                            .child(
                                                                div()
                                                                    .flex_none()
                                                                    .px(px(5.0))
                                                                    .py(px(1.0))
                                                                    .rounded(px(4.0))
                                                                    .bg(if is_dir {
                                                                        p.accent_soft
                                                                    } else {
                                                                        p.card_alt
                                                                    })
                                                                    .text_xs()
                                                                    .font_weight(FontWeight::BOLD)
                                                                    .text_color(if is_dir {
                                                                        p.accent
                                                                    } else {
                                                                        p.text_muted
                                                                    })
                                                                    .child(if is_dir {
                                                                        "DIR"
                                                                    } else {
                                                                        "FILE"
                                                                    }),
                                                            )
                                                            .child(entry_label(
                                                                &tree, id, search_root.as_deref(), p,
                                                            ))
                                                            .when(node.is_cloud_only(), |d| {
                                                                d.child(pill_badge(
                                                                    "Cloud 0 B",
                                                                    p.accent_soft,
                                                                    p.accent,
                                                                ))
                                                            })
                                                            .when(node.is_cache(), |d| {
                                                                d.child(pill_badge(
                                                                    "Cache",
                                                                    p.warning_soft,
                                                                    p.warning,
                                                                ))
                                                            })
                                                            .when(
                                                                node.is_hardlink_deduped(),
                                                                |d| {
                                                                    d.child(pill_badge(
                                                                        "Hardlink",
                                                                        p.card_alt,
                                                                        p.text_muted,
                                                                    ))
                                                                },
                                                            )
                                                            .when(node.is_compressed(), |d| {
                                                                d.child(pill_badge(
                                                                    "Compressed",
                                                                    p.success_soft,
                                                                    p.success,
                                                                ))
                                                            }),
                                                    )
                                                    // Category
                                                    .child(
                                                        div()
                                                            .w(px(136.0))
                                                            .flex_none()
                                                            .flex()
                                                            .items_center()
                                                            .gap_2()
                                                            .child(
                                                                div()
                                                                    .size(px(7.0))
                                                                    .flex_none()
                                                                    .rounded(px(999.0))
                                                                    .bg(cat_col),
                                                            )
                                                            .child(
                                                                div()
                                                                    .text_xs()
                                                                    .text_color(p.text_secondary)
                                                                    .truncate()
                                                                    .child(node.category.label()),
                                                            ),
                                                    )
                                                    // Modified
                                                    .child(
                                                        div()
                                                            .w(px(116.0))
                                                            .flex_none()
                                                            .text_xs()
                                                            .text_color(p.text_muted)
                                                            .child(format_relative_time(
                                                                node.mtime_secs,
                                                                now,
                                                            )),
                                                    )
                                                    // Size + bar
                                                    .child(
                                                        div()
                                                            .w(px(210.0))
                                                            .flex_none()
                                                            .flex()
                                                            .items_center()
                                                            .justify_end()
                                                            .gap_3()
                                                            .child(
                                                                div()
                                                                    .text_xs()
                                                                    .font_weight(FontWeight::MEDIUM)
                                                                    .text_color(p.text_primary)
                                                                    .child(format_bytes(
                                                                        size_bytes,
                                                                    )),
                                                            )
                                                            .child(
                                                                div()
                                                                    .w(px(86.0))
                                                                    .h(px(6.0))
                                                                    .flex_none()
                                                                    .rounded(px(999.0))
                                                                    .bg(p.card_alt)
                                                                    .overflow_hidden()
                                                                    .child(
                                                                        div()
                                                                            .h_full()
                                                                            .w(relative(frac))
                                                                            .rounded(px(999.0))
                                                                            .bg(cat_col),
                                                                    ),
                                                            ),
                                                    )
                                                    // Action
                                                    .child(
                                                        div()
                                                            .w(px(76.0))
                                                            .flex_none()
                                                            .flex()
                                                            .justify_end()
                                                            .child(
                                                                div()
                                                                    .id(("row-reveal", ix))
                                                                    .px(px(8.0))
                                                                    .py(px(3.0))
                                                                    .rounded(px(6.0))
                                                                    .bg(p.card_alt)
                                                                    .border_1()
                                                                    .border_color(p.border)
                                                                    .text_xs()
                                                                    .text_color(p.text_secondary)
                                                                    .cursor_pointer()
                                                                    .hover(|s| s.bg(p.hover))
                                                                    .on_mouse_down(
                                                                        MouseButton::Left,
                                                                        cx.listener(
                                                                            move |this, _, _, cx| {
                                                                                this.reveal_node(
                                                                                    id, cx,
                                                                                );
                                                                            },
                                                                        ),
                                                                    )
                                                                    .child("Reveal"),
                                                            ),
                                                    ),
                                            );
                                        }
                                        items
                                    },
                                ),
                            )
                            .track_scroll(&app.table_scroll)
                            .flex_1()
                            .min_w_0()
                            .h_full(),
                        )
                        .child(render_vertical_scrollbar(
                            "table-sb",
                            table_scroll_handle,
                            app.is_dragging_scrollbar("table-sb"),
                            p,
                            cx,
                        )),
                ),
        )
        .into_any_element()
}

struct PathTooltip {
    path: String,
    palette: ThemePalette,
}

impl Render for PathTooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        card_container(self.palette)
            .max_w(px(540.0))
            .px_3()
            .py_2()
            .text_xs()
            .text_color(self.palette.text_primary)
            .child(self.path.clone())
    }
}

fn entry_label(
    tree: &DiskTree,
    id: NodeId,
    search_root: Option<&Path>,
    p: ThemePalette,
) -> impl IntoElement {
    let name = div()
        .min_w_0()
        .text_xs()
        .font_weight(if tree.node(id).is_dir() {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::NORMAL
        })
        .text_color(p.text_primary)
        .truncate()
        .child(tree.name(id).to_string());
    let Some(root) = search_root else {
        return name.into_any_element();
    };

    // Only materialize paths for visible search rows.
    let path = tree.full_path(id);
    let parent = path.parent().unwrap_or(root);
    let folder = if parent == root {
        "Current folder".to_string()
    } else {
        parent.strip_prefix(root).unwrap_or(parent).display().to_string()
    };
    div()
        .id(("search-path", id.index()))
        .min_w_0()
        .flex()
        .flex_col()
        .child(name)
        .child(div().text_xs().text_color(p.text_secondary).truncate().child(folder))
        .tooltip(move |_, cx| {
            cx.new(|_| PathTooltip {
                path: path.display().to_string(),
                palette: p,
            })
            .into()
        })
        .into_any_element()
}

fn render_scanning_state(
    app: &AvailabyteApp,
    cx: &mut Context<AvailabyteApp>,
) -> impl IntoElement {
    let p = app.palette();
    let files = app
        .scan_progress
        .files_scanned
        .load(std::sync::atomic::Ordering::Relaxed);
    let dirs = app
        .scan_progress
        .dirs_scanned
        .load(std::sync::atomic::Ordering::Relaxed);
    let bytes = app
        .scan_progress
        .bytes_scanned
        .load(std::sync::atomic::Ordering::Relaxed);
    let stage = app.scan_progress.stage().label();
    let cloud_disclaimer = app.active_volume_disclaimer();

    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .child(
            card_container(p)
                .w(px(500.0))
                .p_6()
                .flex()
                .flex_col()
                .items_center()
                .gap_3()
                .child(pill_badge(stage, p.accent_soft, p.accent))
                .child(
                    div()
                        .text_lg()
                        .font_weight(FontWeight::BOLD)
                        .text_color(p.text_primary)
                        .child(format!("Scanning {}", app.scanning_label)),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(p.text_secondary)
                        .child(format!(
                            "{} files · {} folders · {} indexed",
                            format_count(files),
                            format_count(dirs),
                            format_bytes(bytes)
                        )),
                )
                .when_some(cloud_disclaimer, |this, msg| {
                    this.child(
                        div()
                            .mt_1()
                            .px_3()
                            .py_2()
                            .rounded(px(8.0))
                            .bg(p.card_alt)
                            .border_1()
                            .border_color(p.border_subtle)
                            .text_xs()
                            .text_color(p.text_secondary)
                            .child(msg),
                    )
                })
                .child(
                    div()
                        .id("welcome-cancel-scan")
                        .mt_2()
                        .px_4()
                        .py_2()
                        .rounded(px(8.0))
                        .bg(p.danger_soft)
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.danger)
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.cancel_scan(cx);
                            }),
                        )
                        .child("Cancel Scan"),
                ),
        )
}

fn render_drive_picker(app: &AvailabyteApp, cx: &mut Context<AvailabyteApp>) -> impl IntoElement {
    let p = app.palette();

    div()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .child(
            card_container(p)
                .w(px(734.0))
                .p_6()
                .flex()
                .flex_col()
                .gap_4()
                .child(
                    div()
                        .text_lg()
                        .font_weight(FontWeight::BOLD)
                        .text_color(p.text_primary)
                        .child("Drives & Locations"),
                )
                .child(if app.volumes.is_empty() {
                    div()
                        .w_full()
                        .py_6()
                        .rounded(px(10.0))
                        .bg(p.card_alt)
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_xs()
                        .text_color(p.text_muted)
                        .child(if app.is_loading_volumes {
                            "Detecting drives..."
                        } else {
                            "No local drives detected — use Scan Custom Folder below."
                        })
                        .into_any_element()
                } else {
                    div()
                        .w_full()
                        .flex()
                        .flex_wrap()
                        .gap_3()
                        .children(app.volumes.iter().enumerate().map(|(idx, vol)| {
                            let pct = if vol.total_bytes > 0 {
                                ((vol.used_bytes as f64 / vol.total_bytes as f64) * 100.0) as f32
                            } else {
                                0.0
                            };
                            let vol_clone = vol.clone();
                            div()
                                .id(("welcome-vol", idx))
                                .w(px(220.0))
                                .p_4()
                                .rounded(px(10.0))
                                .bg(p.card_alt)
                                .border_1()
                                .border_color(p.border)
                                .cursor_pointer()
                                .hover(|s| s.bg(p.hover).border_color(p.accent))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        this.select_or_scan_volume(&vol_clone, cx);
                                    }),
                                )
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w_0()
                                                .text_sm()
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(p.text_primary)
                                                .truncate()
                                                .child(vol.display_name.clone()),
                                        )
                                        .child(
                                            div().flex_none().child(pill_badge(
                                                vol.kind_badge(),
                                                if vol.is_cloud_virtual {
                                                    p.accent_soft
                                                } else {
                                                    p.card
                                                },
                                                if vol.is_cloud_virtual {
                                                    p.accent
                                                } else {
                                                    p.text_muted
                                                },
                                            )),
                                        ),
                                )
                                .child(div().text_xs().text_color(p.text_secondary).child(
                                    format!(
                                        "{} used / {}",
                                        format_bytes(vol.used_bytes),
                                        format_bytes(vol.total_bytes)
                                    ),
                                ))
                                .child(
                                    div()
                                        .w_full()
                                        .h(px(5.0))
                                        .rounded(px(999.0))
                                        .bg(p.card)
                                        .overflow_hidden()
                                        .child(
                                            div()
                                                .h_full()
                                                .w(relative((pct / 100.0).clamp(0.0, 1.0)))
                                                .bg(p.accent),
                                        ),
                                )
                                .when(vol.is_cloud_virtual, |d| {
                                    d.child(
                                        div()
                                            .text_xs()
                                            .text_color(p.text_muted)
                                            .child("Virtual cloud mount · cache usually on C:"),
                                    )
                                })
                        }))
                        .into_any_element()
                })
                .child(
                    div()
                        .pt_1()
                        .flex()
                        .items_center()
                        .justify_start()
                        .child(
                            div()
                                .id("welcome-pick-folder")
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
                                        this.start_scan_custom_folder(cx);
                                    }),
                                )
                                .child("Scan Custom Folder..."),
                        ),
                ),
        )
}

fn up_button(
    parent: std::path::PathBuf,
    p: ThemePalette,
    cx: &mut Context<AvailabyteApp>,
) -> impl IntoElement {
    let shortcut = if cfg!(target_os = "macos") {
        "⌫ Delete"
    } else {
        "Backspace"
    };
    div()
        .id("chart-up")
        .role(gpui::Role::Button)
        .aria_label(format!("Up one level to {}", parent.display()))
        .flex_none()
        .px(px(10.0))
        .py(px(5.0))
        .rounded(px(7.0))
        .border_1()
        .border_color(p.primary_btn_border)
        .bg(p.primary_btn_bg)
        .cursor_pointer()
        .hover(|s| s.bg(p.primary_btn_hover_bg).border_color(p.accent))
        .tooltip(move |_, cx| {
            cx.new(|_| PathTooltip {
                path: format!("Up to {}  ·  {shortcut}", parent.display()),
                palette: p,
            })
            .into()
        })
        .on_click(cx.listener(|this, _, _, cx| this.drill_up(cx)))
        .child(super::up_label("Up one level", p))
}

fn viz_toggle_pill(
    id: &'static str,
    label: &'static str,
    active: bool,
    p: crate::theme::ThemePalette,
    on_click: impl Fn(&gpui::MouseDownEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .px(px(10.0))
        .py(px(4.0))
        .rounded(px(6.0))
        .bg(if active {
            p.card
        } else {
            gpui::transparent_black().into()
        })
        .text_xs()
        .font_weight(if active {
            FontWeight::SEMIBOLD
        } else {
            FontWeight::MEDIUM
        })
        .text_color(if active {
            p.text_primary
        } else {
            p.text_muted
        })
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, on_click)
        .child(label)
}
