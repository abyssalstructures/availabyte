use std::f32::consts::FRAC_PI_4;
use std::sync::atomic::Ordering;

use availabyte_core::{NodeId, format_count};
use gpui::{
    Context, FontWeight, Hsla, MouseButton, PathBuilder, canvas, div, point, prelude::*, px, rgb,
};

use crate::state::{AvailabyteApp, NavTab};
use crate::theme::lerp_rgba;
use crate::ui::pill_badge;

pub fn render_header(app: &AvailabyteApp, cx: &mut Context<AvailabyteApp>) -> impl IntoElement {
    let p = app.palette();
    let viewing_active_scan = app.is_viewing_active_scan();

    let title: String = if app.active_tab == NavTab::Settings {
        "Settings".to_string()
    } else if app.active_tab == NavTab::Insights {
        "Smart Insights".to_string()
    } else if app.active_tab == NavTab::Duplicates {
        "Duplicate Finder".to_string()
    } else if app.active_tab == NavTab::History {
        "Snapshots & Diff".to_string()
    } else if viewing_active_scan {
        format!("Scanning {}", app.scanning_label)
    } else if let Some(tree) = &app.tree {
        if app.current_root == NodeId::ROOT {
            tree.root_path.to_string_lossy().into_owned()
        } else {
            tree.name(app.current_root).to_string()
        }
    } else {
        "Select a Drive or Folder".to_string()
    };

    let path_segments: Vec<(NodeId, String)> = match (&app.tree, app.active_tab) {
        (Some(tree), NavTab::Overview) if !viewing_active_scan => tree
            .ancestors(app.current_root)
            .into_iter()
            .map(|id| {
                let lbl = if id == NodeId::ROOT {
                    tree.root_path.to_string_lossy().into_owned()
                } else {
                    tree.name(id).to_string()
                };
                (id, lbl)
            })
            .collect(),
        _ => Vec::new(),
    };

    let scan_pill = if app.is_scanning {
        let files = app.scan_progress.files_scanned.load(Ordering::Relaxed);
        let stage = app.scan_progress.stage().label();
        let text = if viewing_active_scan {
            format!("{stage} · {} files", format_count(files))
        } else {
            format!("{} · {stage} · {} files", app.scanning_label, format_count(files))
        };
        Some((text, true))
    } else {
        app.tree.as_ref().map(|tree| {
            (
                format!(
                    "{} · {:.2}s · {} files",
                    tree.scan_mode_label,
                    tree.scan_duration_ms as f64 / 1000.0,
                    format_count(tree.node(NodeId::ROOT).file_count as u64)
                ),
                false,
            )
        })
    };

    let sun_color: Hsla = lerp_rgba(p.text_muted, p.warning, p.light_factor).into();
    let moon_color: Hsla = lerp_rgba(p.accent, p.text_muted, p.light_factor).into();
    let knob_bg = lerp_rgba(rgb(0x2A344B), rgb(0xFFFFFF), p.light_factor);
    let knob_border = lerp_rgba(p.accent, p.warning, p.light_factor);
    let thumb_left = 4.0 + (1.0 - p.light_factor) * 30.0;
    let sun_rotation = p.light_factor * FRAC_PI_4;

    div()
        .h(px(64.0))
        .w_full()
        .flex_none()
        .px_5()
        .bg(p.sidebar)
        .border_b_1()
        .border_color(p.border)
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        // Left: Interactive breadcrumbs (or view title), scan pill, toast
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap_3()
                .child(if !path_segments.is_empty() {
                    let display_segments: Vec<(NodeId, String)> = if path_segments.len() > 5 {
                        let len = path_segments.len();
                        let mut out = Vec::with_capacity(5);
                        out.push(path_segments[0].clone());
                        out.push((path_segments[len - 4].0, "…".to_string()));
                        out.extend(path_segments[len - 3..].iter().cloned());
                        out
                    } else {
                        path_segments
                    };
                    let seg_count = display_segments.len();

                    div()
                        .min_w_0()
                        .overflow_hidden()
                        .flex()
                        .items_center()
                        .gap(px(4.0))
                        .children(display_segments.into_iter().enumerate().flat_map(
                            |(i, (nid, lbl))| {
                                let is_last = i + 1 == seg_count;
                                let mut elems = Vec::with_capacity(2);
                                if i > 0 {
                                    elems.push(
                                        div()
                                            .flex_none()
                                            .text_sm()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(p.text_muted)
                                            .child("›")
                                            .into_any_element(),
                                    );
                                }
                                if is_last {
                                    elems.push(
                                        div()
                                            .min_w_0()
                                            .px(px(4.0))
                                            .text_base()
                                            .font_weight(FontWeight::BOLD)
                                            .text_color(p.text_primary)
                                            .truncate()
                                            .child(lbl)
                                            .into_any_element(),
                                    );
                                } else {
                                    elems.push(
                                        div()
                                            .id(("crumb", i))
                                            .flex_none()
                                            .max_w(px(180.0))
                                            .px(px(8.0))
                                            .py(px(3.0))
                                            .rounded(px(6.0))
                                            .bg(p.card_alt)
                                            .border_1()
                                            .border_color(p.border)
                                            .cursor_pointer()
                                            .hover(|s| {
                                                s.bg(p.accent_soft).border_color(p.accent)
                                            })
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(move |this, _, _, cx| {
                                                    this.drill_into(nid, cx);
                                                }),
                                            )
                                            .text_sm()
                                            .font_weight(FontWeight::MEDIUM)
                                            .text_color(p.accent)
                                            .truncate()
                                            .child(lbl)
                                            .into_any_element(),
                                    );
                                }
                                elems
                            },
                        ))
                        .into_any_element()
                } else {
                    div()
                        .min_w_0()
                        .text_lg()
                        .font_weight(FontWeight::BOLD)
                        .text_color(p.text_primary)
                        .truncate()
                        .child(title)
                        .into_any_element()
                })
                .when_some(scan_pill, |this, (label, is_running)| {
                    let pill = pill_badge(
                        label,
                        if is_running { p.accent_soft } else { p.card_alt },
                        if is_running { p.accent } else { p.text_secondary },
                    );
                    this.child(
                        div()
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(if is_running && !viewing_active_scan {
                                div()
                                    .id("jump-active-scan")
                                    .cursor_pointer()
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.active_target = this.scanning_path.clone();
                                            this.tree = None;
                                            this.active_tab = NavTab::Overview;
                                            cx.notify();
                                        }),
                                    )
                                    .child(pill)
                                    .into_any_element()
                            } else {
                                pill.into_any_element()
                            })
                            .when(is_running, |d| {
                                d.child(
                                    div()
                                        .id("btn-cancel-scan")
                                        .px_2()
                                        .py(px(2.0))
                                        .rounded(px(6.0))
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
                                        .child("Cancel"),
                                )
                            }),
                    )
                })
                .when_some(app.status_toast.clone(), |this, toast| {
                    this.child(div().flex_none().child(pill_badge(toast, p.success_soft, p.success)))
                }),
        )
        // Right: Search bar, Reset Layout (when customized), Rescan, Animated Sun/Moon toggle
        .child(
            div()
                .flex_none()
                .flex()
                .items_center()
                .gap_2()
                // Search / Filter Pill
                .child(
                    div()
                        .id("header-search-box")
                        .w(px(280.0))
                        .h(px(34.0))
                        .px_3()
                        .rounded(px(8.0))
                        .bg(p.card)
                        .border_1()
                        .border_color(if app.search_focused {
                            p.accent
                        } else {
                            p.border
                        })
                        .cursor_text()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                this.search_focused = true;
                                this.active_tab = NavTab::Overview;
                                window.focus(&this.root_focus_handle, cx);
                                cx.notify();
                            }),
                        )
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_xs()
                                .truncate()
                                .text_color(if app.search_query.is_empty() && !app.search_focused {
                                    p.text_muted
                                } else {
                                    p.text_primary
                                })
                                .child(if app.search_query.is_empty() {
                                    if app.search_focused {
                                        "| Type query: >500mb ext:mp4 age:>6m".to_string()
                                    } else {
                                        "Search files, >500mb, ext:mp4...".to_string()
                                    }
                                } else if app.search_focused {
                                    format!("{}|", app.search_query)
                                } else {
                                    app.search_query.clone()
                                }),
                        )
                        .child(if !app.search_query.is_empty() {
                            div()
                                .id("clear-search")
                                .px(px(5.0))
                                .rounded(px(4.0))
                                .bg(p.card_alt)
                                .text_xs()
                                .text_color(p.text_secondary)
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.search_query.clear();
                                        this.recompute_filtered(cx);
                                        cx.notify();
                                    }),
                                )
                                .child("×")
                                .into_any_element()
                        } else {
                            div()
                                .px(px(6.0))
                                .py(px(1.0))
                                .rounded(px(4.0))
                                .bg(p.card_alt)
                                .text_xs()
                                .text_color(p.text_muted)
                                .child("Ctrl+K")
                                .into_any_element()
                        }),
                )
                .when(app.settings.has_custom_layout(), |this| {
                    this.child(
                        div()
                            .id("btn-reset-layout")
                            .h(px(34.0))
                            .px_3()
                            .rounded(px(8.0))
                            .bg(p.card)
                            .border_1()
                            .border_color(p.border)
                            .cursor_pointer()
                            .hover(|s| s.bg(p.hover))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.reset_layout(cx);
                                }),
                            )
                            .flex()
                            .items_center()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.text_secondary)
                            .child("Reset Layout"),
                    )
                })
                .when(app.tree.is_some() && !viewing_active_scan, |this| {
                    this.child(
                        div()
                            .id("btn-rescan")
                            .h(px(34.0))
                            .px_3()
                            .rounded(px(8.0))
                            .bg(p.card)
                            .border_1()
                            .border_color(p.border)
                            .cursor_pointer()
                            .hover(|s| s.bg(p.hover))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.rescan_current(cx);
                                }),
                            )
                            .flex()
                            .items_center()
                            .text_xs()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(p.text_primary)
                            .child("Rescan"),
                    )
                })
                // Sun (Light) / Moon (Dark) animated sliding toggle pill
                .child(
                    div()
                        .id("btn-theme-toggle")
                        .w(px(66.0))
                        .h(px(34.0))
                        .p(px(3.0))
                        .rounded(px(999.0))
                        .bg(p.card_alt)
                        .border_1()
                        .border_color(p.border)
                        .cursor_pointer()
                        .hover(|s| s.border_color(p.accent))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.toggle_theme(cx);
                            }),
                        )
                        .relative()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .absolute()
                                .top(px(3.0))
                                .left(px(thumb_left))
                                .size(px(26.0))
                                .rounded(px(999.0))
                                .bg(knob_bg)
                                .border_1()
                                .border_color(knob_border)
                                .shadow_sm(),
                        )
                        .child(
                            div()
                                .w(px(28.0))
                                .h(px(26.0))
                                .relative()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(sun_icon(sun_color, sun_rotation)),
                        )
                        .child(
                            div()
                                .w(px(28.0))
                                .h(px(26.0))
                                .relative()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(moon_icon(moon_color)),
                        ),
                ),
        )
}

fn sun_icon(color: Hsla, rotation_rad: f32) -> impl IntoElement {
    canvas(
        |bounds, _, _| bounds,
        move |bounds, _, window, _| {
            let cx = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
            let cy = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;
            let r = 2.8_f32;

            let mut circle = PathBuilder::fill();
            circle.move_to(point(px(cx + r), px(cy)));
            circle.arc_to(
                point(px(r), px(r)),
                px(0.0),
                false,
                true,
                point(px(cx - r), px(cy)),
            );
            circle.arc_to(
                point(px(r), px(r)),
                px(0.0),
                false,
                true,
                point(px(cx + r), px(cy)),
            );
            circle.close();
            if let Ok(path) = circle.build() {
                window.paint_path(path, color);
            }

            let mut rays = PathBuilder::stroke(px(1.3));
            for i in 0..8 {
                let a = (i as f32) * FRAC_PI_4 + rotation_rad;
                let (s, c) = a.sin_cos();
                rays.move_to(point(px(cx + 4.3 * c), px(cy + 4.3 * s)));
                rays.line_to(point(px(cx + 6.0 * c), px(cy + 6.0 * s)));
            }
            if let Ok(path) = rays.build() {
                window.paint_path(path, color);
            }
        },
    )
    .size(px(14.0))
}

fn moon_icon(color: Hsla) -> impl IntoElement {
    canvas(
        |bounds, _, _| bounds,
        move |bounds, _, window, _| {
            let cx = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
            let cy = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;

            let r_outer = 5.4_f32;
            let r_inner = 5.5_f32;
            let a1 = 50.0_f32.to_radians();
            let a_mid = 155.0_f32.to_radians();
            let a2 = 260.0_f32.to_radians();

            let pt = |r: f32, a: f32| point(px(cx + r * a.cos()), px(cy + r * a.sin()));

            let mut builder = PathBuilder::fill();
            builder.move_to(pt(r_outer, a1));
            builder.arc_to(
                point(px(r_outer), px(r_outer)),
                px(0.0),
                false,
                true,
                pt(r_outer, a_mid),
            );
            builder.arc_to(
                point(px(r_outer), px(r_outer)),
                px(0.0),
                false,
                true,
                pt(r_outer, a2),
            );
            builder.arc_to(
                point(px(r_inner), px(r_inner)),
                px(0.0),
                false,
                false,
                pt(r_outer, a1),
            );
            builder.close();
            if let Ok(path) = builder.build() {
                window.paint_path(path, color);
            }
        },
    )
    .size(px(14.0))
}
