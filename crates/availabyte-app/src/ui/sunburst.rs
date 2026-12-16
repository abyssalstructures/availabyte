use std::f32::consts::PI;

use availabyte_core::layout::ChartItem;
use availabyte_core::{NodeId, SunburstHit, format_bytes, format_count, hit_test_sunburst};
use gpui::{
    Bounds, Context, FontWeight, MouseButton, MouseDownEvent, MouseMoveEvent, PathBuilder, Pixels,
    Point, canvas, div, point, prelude::*, px,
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
    let hovered_other = app.hovered_other;
    let is_hovered = move |item| match item {
        ChartItem::Node(id) => hovered == Some(id),
        ChartItem::Other { parent, .. } => hovered_other.is_some_and(|(id, _, _)| id == parent),
    };
    let bounds_cell = app.sunburst_bounds.clone();
    let metric = app.settings.size_metric;
    let can_go_up = app.parent_folder().is_some();
    let center_hovered = can_go_up && hovered == Some(app.current_root);
    let show_up = can_go_up && hovered_other.is_none() && (hovered.is_none() || center_hovered);

    let display_node = hovered
        .filter(|id| tree.is_live(*id))
        .unwrap_or(app.current_root);
    let (display_name, display_size) = if let Some((_, count, bytes)) = hovered_other {
        let label = if count == 1 {
            "1 item".to_string()
        } else {
            format!("{} items", format_count(count as u64))
        };
        (label, format_bytes(bytes))
    } else {
        let name = if display_node == NodeId::ROOT {
            tree.root_path.to_string_lossy().into_owned()
        } else {
            tree.name(display_node).to_string()
        };
        (name, format_bytes(tree.size_of(display_node, metric)))
    };

    let prev_bounds = bounds_cell.get();
    let center_w = if f32::from(prev_bounds.size.width) > 10.0 {
        let (inner_r, _) = sunburst_radii(prev_bounds);
        (inner_r * 1.72).clamp(72.0, 180.0)
    } else {
        104.0
    };

    // Reuse the arcs in metric order. Reserve a legend row for grouped items.
    let top_level = arcs.iter().take_while(|arc| arc.depth == 1);
    let other = top_level.clone().find(|arc| arc.item.node_id().is_none());
    let breakdown_items: Vec<_> = top_level
        .filter(|arc| arc.item.node_id().is_some())
        .take(if other.is_some() { 5 } else { 6 })
        .chain(other)
        .copied()
        .collect();

    let arcs_for_paint = arcs.clone();
    let arcs_for_hover = arcs.clone();
    let arcs_for_click = arcs;
    let bounds_hover = bounds_cell.clone();
    let bounds_click = bounds_cell.clone();

    let center_ring_bg = if center_hovered { p.accent } else { p.card_alt };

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
                .id("sunburst-chart")
                .flex_1()
                .min_w_0()
                .h_full()
                .relative()
                .when(hovered.is_some(), |d| d.cursor_pointer())
                .on_hover(cx.listener(|this, inside: &bool, _, cx| {
                    if !inside && (this.hovered_node.is_some() || this.hovered_other.is_some()) {
                        this.hovered_node = None;
                        this.hovered_other = None;
                        cx.notify();
                    }
                }))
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

                            for arc in arcs_for_paint.iter() {
                                let r_in = inner_r + f32::from(arc.depth - 1) * thick;
                                let r_out = (r_in + thick - RING_GAP).max(r_in + 2.0);
                                let mut col = p.category_color(arc.category);
                                if arc.depth == 2 {
                                    col.l = (col.l * 0.90).clamp(0.1, 0.9);
                                } else if arc.depth >= 3 {
                                    col.l = (col.l * 0.80).clamp(0.1, 0.9);
                                }
                                if is_hovered(arc.item) {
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
                                .child(if show_up {
                                    super::up_label("Up", p)
                                } else {
                                    div()
                                        .max_w(px((center_w - 6.0).max(48.0)))
                                        .text_xs()
                                        .text_color(p.text_secondary)
                                        .truncate()
                                        .child(display_name)
                                }),
                        ),
                )
                .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
                    let b = bounds_hover.get();
                    let dx = f32::from(ev.position.x - b.origin.x) - f32::from(b.size.width) * 0.5;
                    let dy = f32::from(ev.position.y - b.origin.y) - f32::from(b.size.height) * 0.5;
                    let (inner_r, thick) = sunburst_radii(b);
                    let (next, other) =
                        match hit_test_sunburst(&arcs_for_hover, dx, dy, inner_r, thick) {
                            SunburstHit::Arc(id) => (Some(id), None),
                            SunburstHit::Other {
                                parent,
                                count,
                                size,
                            } => (None, Some((parent, count, size))),
                            SunburstHit::Center if can_go_up => (Some(this.current_root), None),
                            SunburstHit::Center | SunburstHit::None => (None, None),
                        };
                    if this.hovered_node != next || this.hovered_other != other {
                        this.hovered_node = next;
                        this.hovered_other = other;
                        cx.notify();
                    }
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        let b = bounds_click.get();
                        let dx =
                            f32::from(ev.position.x - b.origin.x) - f32::from(b.size.width) * 0.5;
                        let dy =
                            f32::from(ev.position.y - b.origin.y) - f32::from(b.size.height) * 0.5;
                        let (inner_r, thick) = sunburst_radii(b);
                        match hit_test_sunburst(&arcs_for_click, dx, dy, inner_r, thick) {
                            SunburstHit::Arc(id) => this.drill_into(id, cx),
                            SunburstHit::Center => this.drill_up(cx),
                            SunburstHit::Other { .. } | SunburstHit::None => {}
                        }
                    }),
                ),
        )
        // Right legend
        .child(
            div()
                .w(px(184.0))
                .max_w(gpui::relative(0.5))
                .flex_none()
                .overflow_hidden()
                .flex()
                .flex_col()
                .gap_2()
                .children(breakdown_items.into_iter().enumerate().map(|(idx, arc)| {
                    let name = match arc.item {
                        ChartItem::Node(id) => tree.name(id).to_string(),
                        ChartItem::Other { count, .. } => {
                            format!("Other ({})", format_count(count as u64))
                        }
                    };
                    let col = p.category_color(arc.category);
                    div()
                        .id(("sunburst-legend", idx))
                        .px_2()
                        .py(px(4.0))
                        .rounded(px(6.0))
                        .bg(if is_hovered(arc.item) {
                            p.hover
                        } else {
                            gpui::transparent_black().into()
                        })
                        .when_some(arc.item.node_id(), |d, id| {
                            d.cursor_pointer().hover(|s| s.bg(p.hover)).on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.drill_into(id, cx);
                                }),
                            )
                        })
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
                                .child(format_bytes(arc.size)),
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
