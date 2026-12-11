use std::sync::atomic::Ordering;

use availabyte_core::{format_bytes, format_count};
use gpui::{Context, FontWeight, MouseButton, div, prelude::*, px};

use crate::state::AvailabyteApp;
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

    let live_groups: Vec<_> = app
        .dupe_groups
        .iter()
        .filter_map(|g| {
            let live_nodes: Vec<_> = g
                .nodes
                .iter()
                .copied()
                .filter(|&nid| tree.is_live(nid))
                .collect();
            if live_nodes.len() >= 2 {
                let live_reclaimable = g.file_size.saturating_mul((live_nodes.len() - 1) as u64);
                Some((g, live_nodes, live_reclaimable))
            } else {
                None
            }
        })
        .collect();
    let live_group_count = live_groups.len();
    let total_reclaimable: u64 = live_groups.iter().map(|(_, _, r)| *r).sum();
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
                                    "3-stage pipeline: exact size → partial 32 KB hash → full parallel BLAKE3 (min file size: {} MB).",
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
                                            "{} groups · {} reclaimable",
                                            live_group_count,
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
                .children(live_groups.into_iter().take(200).enumerate().map(|(g_idx, (group, live_nodes, live_reclaimable))| {
                    let extras: Vec<_> = live_nodes.iter().copied().skip(1).collect();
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
                                                    "{} each",
                                                    format_bytes(group.file_size)
                                                )),
                                        )
                                        .child(pill_badge(
                                            format!("{} copies", live_nodes.len()),
                                            p.card_alt,
                                            p.text_secondary,
                                        ))
                                        .child(pill_badge(
                                            format!("Save {}", format_bytes(live_reclaimable)),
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
                                        .text_color(p.text_primary)
                                        .cursor_pointer()
                                        .hover(|s| s.bg(p.hover))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                this.stage_many(&extras, cx);
                                            }),
                                        )
                                        .child("Stage Extras (Keep Newest)"),
                                ),
                        )
                        .children(live_nodes.into_iter().enumerate().map(|(n_idx, nid)| {
                            let path_str = tree.full_path(nid).to_string_lossy().into_owned();
                            let staged = app.staged_nodes.contains(&nid);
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
                                        .child(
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
