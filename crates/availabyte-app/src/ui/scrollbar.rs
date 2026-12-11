use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    Bounds, Context, Hsla, MouseButton, MouseDownEvent, ScrollHandle, canvas, div, point,
    prelude::*, px, quad, size,
};

use crate::state::AvailabyteApp;
use crate::theme::ThemePalette;

#[derive(Clone)]
pub struct ActiveScrollbarDrag {
    pub id: &'static str,
    pub handle: ScrollHandle,
    pub track_top: f32,
    pub track_height: f32,
    pub grab_offset_px: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScrollbarGeometry {
    pub track_x: f32,
    pub track_y: f32,
    pub track_w: f32,
    pub track_h: f32,
    pub track_r: f32,
    pub thumb_x: f32,
    pub thumb_y: f32,
    pub thumb_w: f32,
    pub thumb_h: f32,
    pub thumb_r: f32,
}

pub fn compute_scrollbar_geometry(
    bounds_x: f32,
    bounds_y: f32,
    bounds_w: f32,
    bounds_h: f32,
    viewport_h: f32,
    max_y: f32,
    scroll_y: f32,
) -> Option<ScrollbarGeometry> {
    if max_y <= 1.0 || viewport_h <= 1.0 || bounds_h <= 8.0 {
        return None;
    }

    let track_w = 8.0_f32;
    let track_x = bounds_x + (bounds_w - track_w).max(0.0) * 0.5;
    let track_y = bounds_y + 3.0;
    let track_h = (bounds_h - 6.0).max(8.0);
    let track_r = (track_w * 0.5).min(track_h * 0.5);

    let thumb_w = 6.0_f32;
    let thumb_x = track_x + 1.0;
    let content_h = viewport_h + max_y;
    let thumb_h = ((viewport_h / content_h) * track_h).clamp(28.0_f32.min(track_h), track_h);
    let thumb_r = (thumb_w * 0.5).min(thumb_h * 0.5);

    let clamped_scroll = scroll_y.clamp(0.0, max_y);
    let thumb_y = track_y + (clamped_scroll / max_y) * (track_h - thumb_h);

    Some(ScrollbarGeometry {
        track_x,
        track_y,
        track_w,
        track_h,
        track_r,
        thumb_x,
        thumb_y,
        thumb_w,
        thumb_h,
        thumb_r,
    })
}

pub fn scrollbar_grab_offset(
    handle: &ScrollHandle,
    track_top: f32,
    track_height: f32,
    pointer_y: f32,
) -> (f32, bool) {
    let viewport_h = f32::from(handle.bounds().size.height);
    let max_y = f32::from(handle.max_offset().y);
    if max_y <= 1.0 || track_height <= 1.0 || viewport_h <= 1.0 {
        return (0.0, false);
    }

    let content_h = viewport_h + max_y;
    let thumb_h =
        ((viewport_h / content_h) * track_height).clamp(28.0_f32.min(track_height), track_height);
    let scroll_y = (-f32::from(handle.offset().y)).clamp(0.0, max_y);
    let thumb_y = track_top + (scroll_y / max_y) * (track_height - thumb_h);

    if pointer_y >= thumb_y && pointer_y <= thumb_y + thumb_h {
        (pointer_y - thumb_y, false)
    } else {
        (thumb_h * 0.5, true)
    }
}

pub fn apply_scrollbar_pointer(
    handle: &ScrollHandle,
    track_top: f32,
    track_height: f32,
    pointer_y: f32,
    grab_offset_px: f32,
) {
    let viewport_h = f32::from(handle.bounds().size.height);
    let max_y = f32::from(handle.max_offset().y);
    if max_y <= 1.0 || track_height <= 1.0 || viewport_h <= 1.0 {
        return;
    }

    let content_h = viewport_h + max_y;
    let thumb_h =
        ((viewport_h / content_h) * track_height).clamp(28.0_f32.min(track_height), track_height);
    let scrollable_track = (track_height - thumb_h).max(1.0);
    let ratio = ((pointer_y - track_top - grab_offset_px) / scrollable_track).clamp(0.0, 1.0);
    handle.set_offset(point(px(0.0), px(-(ratio * max_y))));
}

pub fn render_vertical_scrollbar(
    id: &'static str,
    handle: ScrollHandle,
    is_dragging: bool,
    p: ThemePalette,
    cx: &mut Context<AvailabyteApp>,
) -> impl IntoElement {
    let bounds_cell = Rc::new(Cell::new(Bounds::default()));
    let bounds_paint = bounds_cell.clone();
    let bounds_click = bounds_cell;

    let handle_paint = handle.clone();
    let handle_click = handle;

    let mut track_bg: Hsla = p.border.into();
    track_bg.a = if p.light_factor > 0.5 { 0.55 } else { 0.42 };
    let mut thumb_color: Hsla = if is_dragging {
        p.accent.into()
    } else {
        p.text_secondary.into()
    };
    thumb_color.a = if is_dragging { 0.92 } else { 0.65 };

    div()
        .id(id)
        .w(px(14.0))
        .h_full()
        .flex_none()
        .flex()
        .items_stretch()
        .cursor_pointer()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                let b = bounds_click.get();
                let track_top = f32::from(b.origin.y) + 3.0;
                let track_height = (f32::from(b.size.height) - 6.0).max(8.0);
                let pointer_y = f32::from(ev.position.y);
                let (grab_offset_px, should_jump) =
                    scrollbar_grab_offset(&handle_click, track_top, track_height, pointer_y);
                if should_jump {
                    apply_scrollbar_pointer(
                        &handle_click,
                        track_top,
                        track_height,
                        pointer_y,
                        grab_offset_px,
                    );
                }
                this.active_scrollbar = Some(ActiveScrollbarDrag {
                    id,
                    handle: handle_click.clone(),
                    track_top,
                    track_height,
                    grab_offset_px,
                });
                cx.notify();
            }),
        )
        .child(
            canvas(
                move |bounds, _, _| {
                    bounds_paint.set(bounds);
                    bounds
                },
                move |bounds, _, window, _| {
                    let max_y = f32::from(handle_paint.max_offset().y);
                    let viewport_h = f32::from(handle_paint.bounds().size.height);
                    let scroll_y = -f32::from(handle_paint.offset().y);

                    let Some(geom) = compute_scrollbar_geometry(
                        f32::from(bounds.origin.x),
                        f32::from(bounds.origin.y),
                        f32::from(bounds.size.width),
                        f32::from(bounds.size.height),
                        viewport_h,
                        max_y,
                        scroll_y,
                    ) else {
                        return;
                    };

                    let track_bounds = Bounds {
                        origin: point(px(geom.track_x), px(geom.track_y)),
                        size: size(px(geom.track_w), px(geom.track_h)),
                    };
                    window.paint_quad(quad(
                        track_bounds,
                        px(geom.track_r),
                        track_bg,
                        px(0.0),
                        gpui::transparent_black(),
                        Default::default(),
                    ));

                    let thumb_bounds = Bounds {
                        origin: point(px(geom.thumb_x), px(geom.thumb_y)),
                        size: size(px(geom.thumb_w), px(geom.thumb_h)),
                    };
                    window.paint_quad(quad(
                        thumb_bounds,
                        px(geom.thumb_r),
                        thumb_color,
                        px(0.0),
                        gpui::transparent_black(),
                        Default::default(),
                    ));
                },
            )
            .size_full(),
        )
}

#[cfg(test)]
mod tests {
    use super::compute_scrollbar_geometry;

    #[test]
    fn returns_none_when_no_overflow() {
        assert_eq!(
            compute_scrollbar_geometry(0.0, 0.0, 14.0, 400.0, 400.0, 0.0, 0.0),
            None
        );
        assert_eq!(
            compute_scrollbar_geometry(0.0, 0.0, 14.0, 400.0, 400.0, 1.0, 0.0),
            None
        );
        assert_eq!(
            compute_scrollbar_geometry(0.0, 0.0, 14.0, 6.0, 6.0, 120.0, 0.0),
            None
        );
    }

    #[test]
    fn radii_never_exceed_half_quad_dimensions() {
        let geom = compute_scrollbar_geometry(100.0, 50.0, 14.0, 300.0, 300.0, 600.0, 100.0)
            .expect("expected geometry");
        assert!(geom.track_r <= geom.track_w * 0.5);
        assert!(geom.track_r <= geom.track_h * 0.5);
        assert!(geom.thumb_r <= geom.thumb_w * 0.5);
        assert!(geom.thumb_r <= geom.thumb_h * 0.5);
    }

    #[test]
    fn thumb_stays_within_track_at_all_scroll_positions() {
        let max_y = 900.0;
        for &scroll_y in &[0.0, max_y * 0.5, max_y] {
            let geom = compute_scrollbar_geometry(200.0, 10.0, 14.0, 400.0, 380.0, max_y, scroll_y)
                .expect("expected geometry");
            assert!(geom.thumb_y >= geom.track_y - 1e-4);
            assert!(
                geom.thumb_y + geom.thumb_h <= geom.track_y + geom.track_h + 1e-4,
                "thumb_bottom {} exceeded track_bottom {}",
                geom.thumb_y + geom.thumb_h,
                geom.track_y + geom.track_h
            );
        }
    }
}
