use availabyte_core::{compute_treemap, format_bytes, hit_test_treemap};
use gpui::{
    Bounds, Context, FontWeight, MouseButton, MouseDownEvent, MouseMoveEvent, canvas, div, point,
    prelude::*, px, quad, size,
};

use crate::state::AvailabyteApp;

pub fn render_treemap(app: &AvailabyteApp, cx: &mut Context<AvailabyteApp>) -> impl IntoElement {
    let p = app.palette();
    let Some(tree) = app.tree.clone() else {
        return div().size_full().into_any_element();
    };

    let metric = app.settings.size_metric;
    let hovered = app.hovered_node;
    let current_root = app.current_root;
    let bounds_cell = app.treemap_bounds.clone();
    let bounds_hover = bounds_cell.clone();
    let bounds_click = bounds_cell.clone();

    let tree_for_prepaint = tree.clone();
    let tree_for_hover = tree.clone();
    let tree_for_click = tree.clone();

    let hover_banner = hovered
        .filter(|id| id.index() < tree.node_count() && !tree.node(*id).is_removed())
        .map(|id| {
            format!(
                "{} · {} ({})",
                tree.name(id),
                format_bytes(tree.size_of(id, metric)),
                tree.node(id).category.label()
            )
        })
        .unwrap_or_else(|| "Hover a block to inspect · Click to open folder".to_string());

    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .flex_1()
                .min_h_0()
                .relative()
                .cursor_pointer()
                .rounded(px(8.0))
                .overflow_hidden()
                .child(
                    canvas(
                        move |bounds, _, _| {
                            bounds_cell.set(bounds);
                            let w = f32::from(bounds.size.width).max(16.0);
                            let h = f32::from(bounds.size.height).max(16.0);
                            compute_treemap(&tree_for_prepaint, current_root, metric, w, h)
                        },
                        move |bounds, rects, window, _| {
                            for rect in rects {
                                let mut bg = p.category_color(rect.category);
                                let is_hover = hovered == Some(rect.node_id);
                                if is_hover {
                                    bg.l = (bg.l + 0.14).min(0.92);
                                }
                                let inset = 1.5_f32;
                                let q_bounds = Bounds {
                                    origin: point(
                                        bounds.origin.x + px(rect.x + inset),
                                        bounds.origin.y + px(rect.y + inset),
                                    ),
                                    size: size(
                                        px((rect.w - inset * 2.0).max(1.0)),
                                        px((rect.h - inset * 2.0).max(1.0)),
                                    ),
                                };
                                window.paint_quad(quad(
                                    q_bounds,
                                    px(4.0),
                                    bg,
                                    if is_hover { px(1.5) } else { px(0.0) },
                                    p.text_primary,
                                    Default::default(),
                                ));
                            }
                        },
                    )
                    .size_full(),
                )
                .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
                    let b = bounds_hover.get();
                    let lx = f32::from(ev.position.x - b.origin.x);
                    let ly = f32::from(ev.position.y - b.origin.y);
                    let w = f32::from(b.size.width);
                    let h = f32::from(b.size.height);
                    let live_rects =
                        compute_treemap(&tree_for_hover, this.current_root, metric, w, h);
                    let next = hit_test_treemap(&live_rects, lx, ly);
                    if this.hovered_node != next {
                        this.hovered_node = next;
                        cx.notify();
                    }
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                        let b = bounds_click.get();
                        let lx = f32::from(ev.position.x - b.origin.x);
                        let ly = f32::from(ev.position.y - b.origin.y);
                        let w = f32::from(b.size.width);
                        let h = f32::from(b.size.height);
                        let live_rects =
                            compute_treemap(&tree_for_click, this.current_root, metric, w, h);
                        if let Some(id) = hit_test_treemap(&live_rects, lx, ly) {
                            this.drill_into(id, cx);
                        }
                    }),
                ),
        )
        .child(
            div()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.text_secondary)
                .truncate()
                .child(hover_banner),
        )
        .into_any_element()
}
