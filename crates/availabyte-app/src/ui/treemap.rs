use availabyte_core::layout::{ChartItem, treemap_rect_at};
use availabyte_core::{compute_treemap, format_bytes, format_count, hit_test_treemap};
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
    let hovered_other = app.hovered_other;
    let current_root = app.current_root;
    let tree_gen = app.tree_generation;
    let bounds_cell = app.treemap_bounds.clone();
    let bounds_hover = bounds_cell.clone();
    let bounds_click = bounds_cell.clone();

    let cache = app.treemap_cache.clone();
    let cache_prepaint = cache.clone();
    let cache_hover = cache.clone();
    let cache_click = cache;
    let tree_for_prepaint = tree.clone();

    let hover_banner = if let Some((_, count, size)) = hovered_other {
        format!(
            "Other items ({}) · {}",
            format_count(count as u64),
            format_bytes(size)
        )
    } else if let Some(id) = hovered.filter(|id| tree.is_live(*id)) {
        format!(
            "{} · {} ({})",
            tree.name(id),
            format_bytes(tree.size_of(id, metric)),
            tree.node(id).category.label()
        )
    } else {
        "Hover a block to inspect · Click to open folder".to_string()
    };

    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .gap_2()
        .child(
            div()
                .id("treemap-chart")
                .flex_1()
                .min_h_0()
                .relative()
                .when(hovered_other.is_none(), |d| d.cursor_pointer())
                .on_hover(cx.listener(|this, inside: &bool, _, cx| {
                    if !inside && (this.hovered_node.is_some() || this.hovered_other.is_some()) {
                        this.hovered_node = None;
                        this.hovered_other = None;
                        cx.notify();
                    }
                }))
                .rounded(px(8.0))
                .overflow_hidden()
                .child(
                    canvas(
                        move |bounds, _, _| {
                            bounds_cell.set(bounds);
                            let w = f32::from(bounds.size.width).max(16.0);
                            let h = f32::from(bounds.size.height).max(16.0);
                            let w_u32 = w.round().max(0.0) as u32;
                            let h_u32 = h.round().max(0.0) as u32;
                            let mut guard = cache_prepaint.borrow_mut();
                            if guard.tree_gen != tree_gen
                                || guard.root != current_root
                                || guard.metric != metric
                                || guard.width != w_u32
                                || guard.height != h_u32
                            {
                                guard.tree_gen = tree_gen;
                                guard.root = current_root;
                                guard.metric = metric;
                                guard.width = w_u32;
                                guard.height = h_u32;
                                guard.rects =
                                    compute_treemap(&tree_for_prepaint, current_root, metric, w, h);
                            }
                            guard.rects.clone()
                        },
                        move |bounds, rects, window, _| {
                            for rect in rects {
                                let mut bg = p.category_color(rect.category);
                                let is_hover = match rect.item {
                                    ChartItem::Node(id) => hovered == Some(id),
                                    ChartItem::Other { .. } => hovered_other.is_some(),
                                };
                                if is_hover {
                                    bg.l = (bg.l + 0.14).min(0.92);
                                }
                                let inset = 1.5_f32.min(rect.w.min(rect.h) * 0.15);
                                let half_short_side = rect.w.min(rect.h) * 0.5 - inset;
                                let q_bounds = Bounds {
                                    origin: point(
                                        bounds.origin.x + px(rect.x + inset),
                                        bounds.origin.y + px(rect.y + inset),
                                    ),
                                    size: size(px(rect.w - inset * 2.0), px(rect.h - inset * 2.0)),
                                };
                                window.paint_quad(quad(
                                    q_bounds,
                                    px(4.0_f32.min(half_short_side)),
                                    bg,
                                    if is_hover {
                                        px(1.5_f32.min(half_short_side))
                                    } else {
                                        px(0.0)
                                    },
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
                    let cache = cache_hover.borrow();
                    let (next, other) = match treemap_rect_at(&cache.rects, lx, ly) {
                        Some(rect) => match rect.item {
                            ChartItem::Node(id) => (Some(id), None),
                            ChartItem::Other { parent, count } => {
                                (None, Some((parent, count, rect.size)))
                            }
                        },
                        None => (None, None),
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
                        let lx = f32::from(ev.position.x - b.origin.x);
                        let ly = f32::from(ev.position.y - b.origin.y);
                        // Opening a folder invalidates the cache, so release the read borrow first.
                        let hit = hit_test_treemap(&cache_click.borrow().rects, lx, ly);
                        if let Some(id) = hit {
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
