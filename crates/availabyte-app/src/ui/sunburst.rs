use std::f32::consts::PI;

use availabyte_core::{SunburstHit, format_bytes, hit_test_sunburst};
use gpui::{
    Bounds, Context, FontWeight, Hsla, MouseButton, MouseDownEvent, MouseMoveEvent, PathBuilder,
    Pixels, Point, canvas, div, point, prelude::*, px,
};

use crate::state::AvailabyteApp;

const RING_GAP: f32 = 2.0;

fn sunburst_radii(bounds: Bounds<Pixels>) -> (f32, f32) {
    let min_dim = f32::from(bounds.size.width).min(f32::from(bounds.size.height));
    let avail_r = (min_dim * 0.47).max(52.0);
    let inner_r = (avail_r * 0.34).max(28.0);
    let ring_thick = ((avail_r - inner_r) / 3.0).max(8.0);
    (inner_r, ring_thick)
}

pub fn render_sunburst(app: &AvailabyteApp, cx: &mut Context<AvailabyteApp>) -> impl IntoElement {
    let p = app.palette();
    let Some(tree) = app.tree.clone() else {
        return div().size_full().into_any_element();
    };

    let arcs = app.sunburst_arcs.clone();
    let hovered = app.hovered_node;
    let bounds_cell = app.sunburst_bounds.clone();
    let metric = app.settings.size_metric;

    let display_node = hovered
        .filter(|id| id.index() < tree.node_count() && !tree.node(*id).is_removed())
        .unwrap_or(app.current_root);
    let display_name = if display_node == availabyte_core::NodeId::ROOT {
        tree.root_path.to_string_lossy().into_owned()
    } else {
        tree.name(display_node).to_string()
    };
    let display_size = format_bytes(tree.size_of(display_node, metric));

    let prev_bounds = bounds_cell.get();
    let center_w = if f32::from(prev_bounds.size.width) > 10.0 {
        let (inner_r, _) = sunburst_radii(prev_bounds);
        (inner_r * 1.72).clamp(72.0, 180.0)
    } else {
        104.0
    };

    let top_children = tree.children(app.current_root);
    let breakdown_items: Vec<(String, String, Hsla, availabyte_core::NodeId)> = top_children
        .into_iter()
        .take(6)
        .map(|id| {
            let name = tree.name(id).to_string();
            let sz = format_bytes(tree.size_of(id, metric));
            let col = p.category_color(tree.node(id).category);
            (name, sz, col, id)
        })
        .collect();

    let arcs_for_paint = arcs.clone();
    let arcs_for_hover = arcs.clone();
    let arcs_for_click = arcs;
    let bounds_hover = bounds_cell.clone();
    let bounds_click = bounds_cell.clone();

    let center_ring_bg = p.card_alt;

    div()
        .flex_1()
        .min_h_0()
        .overflow_hidden()
        .flex()
        .items_center()
        .gap_4()
        // Sunburst canvas area
        .child(
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .relative()
                .cursor_pointer()
                .child(
                    canvas(
                        move |bounds, _, _| {
                            bounds_cell.set(bounds);
                            bounds
                        },
                        move |bounds, _, window, _| {
                            let cx_pt =
                                f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
                            let cy_pt =
                                f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;

                            let (inner_r, thick) = sunburst_radii(bounds);

                            for arc in &arcs_for_paint {
                                let r_in = inner_r + f32::from(arc.depth - 1) * thick;
                                let r_out = (r_in + thick - RING_GAP).max(r_in + 2.0);
                                let mut col = p.category_color(arc.category);
                                if arc.depth == 2 {
                                    col.l = (col.l * 0.90).clamp(0.1, 0.9);
                                } else if arc.depth >= 3 {
                                    col.l = (col.l * 0.80).clamp(0.1, 0.9);
                                }
                                if hovered == Some(arc.node_id) {
                                    col.l = (col.l + 0.14).min(0.92);
                                }

                                if let Some(path) = build_annular_sector(
                                    cx_pt,
                                    cy_pt,
                                    r_in,
                                    r_out,
                                    arc.start_angle,
                                    arc.end_angle,
                                ) {
                                    window.paint_path(path, col);
                                }
                            }

                            // Subtle center ring border
                            if let Some(center_ring) = build_annular_sector(
                                cx_pt,
                                cy_pt,
                                (inner_r - 2.0).max(4.0),
                                inner_r,
                                0.0,
                                std::f32::consts::TAU - 0.004,
                            ) {
                                window.paint_path(center_ring, center_ring_bg);
                            }
                        },
                    )
                    .size_full(),
                )
                // Center text overlay
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .w(px(center_w))
                                .flex()
                                .flex_col()
                                .items_center()
                                .justify_center()
                                .child(
                                    div()
                                        .text_sm()
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(p.text_primary)
                                        .child(display_size),
                                )
                                .child(
                                    div()
                                        .max_w(px((center_w - 6.0).max(48.0)))
                                        .text_xs()
                                        .text_color(p.text_secondary)
                                        .truncate()
                                        .child(display_name),
                                ),
                        ),
                )
                .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
                    let b = bounds_hover.get();
                    let dx =
                        f32::from(ev.position.x - b.origin.x) - f32::from(b.size.width) * 0.5;
                    let dy =
                        f32::from(ev.position.y - b.origin.y) - f32::from(b.size.height) * 0.5;
                    let (inner_r, thick) = sunburst_radii(b);
                    let next = match hit_test_sunburst(&arcs_for_hover, dx, dy, inner_r, thick) {
                        SunburstHit::Arc(id) => Some(id),
                        SunburstHit::Center | SunburstHit::None => None,
                    };
                    if this.hovered_node != next {
                        this.hovered_node = next;
                        cx.notify();
                    }
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        let b = bounds_click.get();
                        let dx = f32::from(ev.position.x - b.origin.x)
                            - f32::from(b.size.width) * 0.5;
                        let dy = f32::from(ev.position.y - b.origin.y)
                            - f32::from(b.size.height) * 0.5;
                        let (inner_r, thick) = sunburst_radii(b);
                        match hit_test_sunburst(&arcs_for_click, dx, dy, inner_r, thick) {
                            SunburstHit::Arc(id) => this.drill_into(id, cx),
                            SunburstHit::Center => this.drill_up(cx),
                            SunburstHit::None => {}
                        }
                    }),
                ),
        )
        // Right legend
        .child(
            div()
                .w(px(184.0))
                .flex_none()
                .overflow_hidden()
                .flex()
                .flex_col()
                .gap_2()
                .children(breakdown_items.into_iter().enumerate().map(|(idx, (name, sz, col, id))| {
                    div()
                        .id(("sunburst-legend", idx))
                        .px_2()
                        .py(px(4.0))
                        .rounded(px(6.0))
                        .cursor_pointer()
                        .bg(if hovered == Some(id) {
                            p.hover
                        } else {
                            gpui::transparent_black().into()
                        })
                        .hover(|s| s.bg(p.hover))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.drill_into(id, cx);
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
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(div().size(px(8.0)).flex_none().rounded(px(999.0)).bg(col))
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(p.text_primary)
                                        .truncate()
                                        .child(name),
                                ),
                        )
                        .child(
                            div()
                                .flex_none()
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.text_secondary)
                                .child(sz),
                        )
                })),
        )
        .into_any_element()
}

fn build_annular_sector(
    cx: f32,
    cy: f32,
    r_in: f32,
    r_out: f32,
    start_angle: f32,
    end_angle: f32,
) -> Option<gpui::Path> {
    let sweep = end_angle - start_angle;
    if sweep <= 0.002 {
        return None;
    }

    let polar =
        |r: f32, a: f32| -> Point<Pixels> { point(px(cx + r * a.cos()), px(cy + r * a.sin())) };

    let mut builder = PathBuilder::fill();
    builder.move_to(polar(r_out, start_angle));

    if sweep <= PI {
        builder.arc_to(
            point(px(r_out), px(r_out)),
            px(0.0),
            false,
            true,
            polar(r_out, end_angle),
        );
        builder.line_to(polar(r_in, end_angle));
        builder.arc_to(
            point(px(r_in), px(r_in)),
            px(0.0),
            false,
            false,
            polar(r_in, start_angle),
        );
    } else {
        let mid = start_angle + sweep * 0.5;
        builder.arc_to(
            point(px(r_out), px(r_out)),
            px(0.0),
            false,
            true,
            polar(r_out, mid),
        );
        builder.arc_to(
            point(px(r_out), px(r_out)),
            px(0.0),
            false,
            true,
            polar(r_out, end_angle),
        );
        builder.line_to(polar(r_in, end_angle));
        builder.arc_to(
            point(px(r_in), px(r_in)),
            px(0.0),
            false,
            false,
            polar(r_in, mid),
        );
        builder.arc_to(
            point(px(r_in), px(r_in)),
            px(0.0),
            false,
            false,
            polar(r_in, start_angle),
        );
    }

    builder.close();
    builder.build().ok()
}
