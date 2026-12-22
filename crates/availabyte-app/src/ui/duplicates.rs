use std::sync::atomic::Ordering;

use availabyte_core::{format_bytes, format_count};
use gpui::{Context, FontWeight, MouseButton, div, prelude::*, px};

use crate::state::{AvailabyteApp, staged_ancestor};
use crate::ui::scrollbar::render_vertical_scrollbar;
use crate::ui::{card_container, pill_badge};

pub fn render_duplicates(app: &AvailabyteApp, cx: &mut Context<AvailabyteApp>) -> impl IntoElement {
    let p = app.palette();
    let Some(tree) = app.tree.clone() else {
        return card_container(p)
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .text_sm()
            .text_color(p.text_muted)
            .child("Scan a drive or folder first to search for exact duplicate files.")
            .into_any_element();
    };

    let live_group_count = app.dupe_groups.len();
    let total_reclaimable = app
        .dupe_groups
        .iter()
        .map(|g| g.reclaimable_bytes)
        .fold(0, u64::saturating_add);
    let hashed = app.dupe_progress.files_hashed.load(Ordering::Relaxed);
    let total_cand = app.dupe_progress.total_candidates.load(Ordering::Relaxed);

    div()
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .flex_row()
        .gap_2()
        .child(
            div()
                .id("dupes-scroll")
                .flex_1()
                .min_w_0()
                .h_full()
                .overflow_y_scroll()
                .track_scroll(&app.dupes_scroll)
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
                        .gap_4()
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
                                        .child("Exact Duplicate Finder (BLAKE3)"),
                                )
                                .child(div().text_xs().text_color(p.text_secondary).child(format!(
                                    "Compare files of at least {} MiB. Keep the newest copy in each group.",
                                    app.settings.min_dupe_size_mb
                                ))),
                        )
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_3()
                                .when(live_group_count > 0, |d| {
                                    d.child(pill_badge(
                                        format!(
                                            "{} {} · est. {} reclaimable",
                                            format_count(live_group_count as u64),
                                            if live_group_count == 1 { "group" } else { "groups" },
                                            format_bytes(total_reclaimable)
                                        ),
                                        p.warning_soft,
                                        p.warning,
                                    ))
                                })
                                .child(
                                    div()
                                        .id("btn-find-dupes")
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
                                        .hover(|s| {
                                            s.bg(p.primary_btn_hover_bg).border_color(p.accent)
                                        })
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(|this, _, _, cx| {
                                                if !this.is_finding_dupes {
                                                    this.start_dupe_scan(cx);
                                                }
                                            }),
                                        )
                                        .child(if app.is_finding_dupes {
                                            format!(
                                                "Hashing {}/{}...",
                                                format_count(hashed),
                                                format_count(total_cand)
                                            )
                                        } else {
                                            "Scan for Duplicates".to_string()
                                        }),
                                ),
                        ),
                )
                .when(live_group_count == 0 && !app.is_finding_dupes, |this| {
                    this.child(
                        card_container(p)
                            .p_6()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_xs()
                            .text_color(p.text_muted)
                            .child("Click \"Scan for Duplicates\" above to check the current folder/drive for identical files."),
                    )
                })
                .children(app.dupe_groups.iter().take(200).enumerate().map(|(g_idx, group)| {
                    let keeper = group.nodes[0];
                    let conflict = staged_ancestor(&tree, keeper, &app.staged_nodes);
                    let can_stage = conflict.is_none() && !app.is_trashing;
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
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            div()
                                                .text_sm()
                                                .font_weight(FontWeight::BOLD)
                                                .text_color(p.text_primary)
                                                .child(format!(
                                                    "{} logical each",
                                                    format_bytes(group.file_size)
                                                )),
                                        )
                                        .child(pill_badge(
                                            format!("{} copies", group.nodes.len()),
                                            p.card_alt,
                                            p.text_secondary,
                                        ))
                                        .child(pill_badge(
                                            format!(
                                                "Extras use {} on disk",
                                                format_bytes(group.reclaimable_bytes)
                                            ),
                                            p.success_soft,
                                            p.success,
                                        ))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(p.text_muted)
                                                .child(format!("blake3:{}", &group.hash_hex[..12])),
                                        ),
                                )
                                .child(
                                    div()
                                        .id(("stage-dupes", g_idx))
                                        .px_3()
                                        .py(px(5.0))
                                        .rounded(px(6.0))
                                        .bg(p.card_alt)
                                        .border_1()
                                        .border_color(p.border)
                                        .text_xs()
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(if can_stage {
                                            p.text_primary
                                        } else {
                                            p.text_muted
                                        })
                                        .when(can_stage, |button| {
                                            button
                                                .cursor_pointer()
                                                .hover(|s| s.bg(p.hover))
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _, _, cx| {
                                                        this.stage_duplicate_extras(g_idx, keeper, cx);
                                                    }),
                                                )
                                        })
                                        .child("Stage Extras (Keep Newest)"),
                                ),
                        )
                        .when_some(conflict, |card, folder| {
                            card.child(
                                div()
                                    .px_3()
                                    .py_2()
                                    .rounded(px(6.0))
                                    .bg(p.warning_soft)
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .text_xs()
                                    .text_color(p.warning)
                                    .child(
                                        div().flex_1().min_w_0().truncate().child(format!(
                                            "The newest copy is inside a staged folder · {}",
                                            tree.full_path(folder).display()
                                        )),
                                    )
                                    .when(!app.is_trashing, |d| {
                                        d.child(
                                            div()
                                                .id(("unstage-dupe-folder", g_idx))
                                                .flex_none()
                                                .px_2()
                                                .py(px(3.0))
                                                .rounded(px(6.0))
                                                .bg(p.card)
                                                .cursor_pointer()
                                                .hover(|s| s.bg(p.hover))
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(move |this, _, _, cx| {
                                                        if !this.is_trashing && this.staged_nodes.remove(&folder) {
                                                            cx.notify();
                                                        }
                                                    }),
                                                )
                                                .child("Unstage folder"),
                                        )
                                    }),
                            )
                        })
                        .children(group.nodes.iter().copied().enumerate().map(|(n_idx, nid)| {
                            let path_str = tree.full_path(nid).to_string_lossy().into_owned();
                            let staged = app.staged_nodes.contains(&nid);
                            let in_staged_folder = staged_ancestor(&tree, nid, &app.staged_nodes).is_some();
                            let uid = (g_idx << 20) | (n_idx & 0xF_FFFF);

                            div()
                                .id(("dupe-item", uid))
                                .px_3()
                                .py(px(6.0))
                                .rounded(px(6.0))
                                .bg(p.card_alt)
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_3()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .when(n_idx == 0, |d| {
                                            d.child(pill_badge("Newest", p.accent_soft, p.accent))
                                        })
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(p.text_primary)
                                                .truncate()
                                                .child(path_str),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex_none()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .child(
                                            div()
                                                .id(("dupe-reveal", uid))
                                                .px_2()
                                                .py(px(2.0))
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
                                        .child(if in_staged_folder {
                                            pill_badge("Folder staged", p.warning_soft, p.warning)
                                                .into_any_element()
                                        } else {
                                            div()
                                                .id(("dupe-stage", uid))
                                                .px_2()
                                                .py(px(2.0))
                                                .rounded(px(6.0))
                                                .bg(if staged { p.accent } else { p.card })
                                                .border_1()
                                                .border_color(if staged { p.accent } else { p.border })
                                                .text_xs()
                                                .text_color(if staged {
                                                    gpui::white().into()
                                                } else {
                                                    p.text_primary
                                                })
                                                .when(app.is_trashing, |d| d.opacity(0.5))
                                                .when(!app.is_trashing, |d| {
                                                    d.cursor_pointer().on_mouse_down(
                                                        MouseButton::Left,
                                                        cx.listener(move |this, _, _, cx| {
                                                            this.toggle_stage(nid, cx);
                                                        }),
                                                    )
                                                })
                                                .child(if staged { "Staged" } else { "Stage" })
                                                .into_any_element()
                                        }),
                                )
                        }))
                })),
                ),
        )
        .child(render_vertical_scrollbar(
            "dupes-sb",
            app.dupes_scroll.clone(),
            app.is_dragging_scrollbar("dupes-sb"),
            p,
            cx,
        ))
        .into_any_element()
}
