use availabyte_core::WindowFrameMode;
use gpui::{
    AnyElement, App, Bounds, BoxShadow, Context, Corners, CursorStyle, FontWeight,
    HitboxBehavior, Hsla, MAX_BUTTONS_PER_SIDE, MouseButton, PathBuilder, Pixels, Point,
    ResizeEdge, Size, Tiling, Window, WindowButton, WindowButtonLayout, WindowControls,
    WindowDecorations, canvas, div, point, prelude::*, px, transparent_black,
};

use crate::state::AvailabyteApp;
use crate::theme::ThemePalette;

const CSD_SHADOW_SIZE: Pixels = px(8.0);
const CSD_FRAME_BORDER: Pixels = px(1.0);
const CSD_CORNER_RADIUS: Pixels = px(10.0);
const CSD_TITLEBAR_HEIGHT: Pixels = px(36.0);

/// Only untiled edges reserve space inside the viewport for the client frame.
pub fn content_width(mut width: Pixels, decorations: gpui::Decorations) -> Pixels {
    if let gpui::Decorations::Client { tiling } = decorations {
        if !tiling.left {
            width -= CSD_SHADOW_SIZE + CSD_FRAME_BORDER;
        }
        if !tiling.right {
            width -= CSD_SHADOW_SIZE + CSD_FRAME_BORDER;
        }
    }
    width.max(px(0.0))
}

#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn preferred_window_decorations(mode: WindowFrameMode) -> WindowDecorations {
    match mode {
        WindowFrameMode::Integrated => WindowDecorations::Client,
        WindowFrameMode::System => WindowDecorations::Server,
    }
}

fn default_button_layout() -> WindowButtonLayout {
    WindowButtonLayout {
        left: [None; MAX_BUTTONS_PER_SIDE],
        right: [
            Some(WindowButton::Minimize),
            Some(WindowButton::Maximize),
            Some(WindowButton::Close),
        ],
    }
}

fn filter_buttons(
    slots: [Option<WindowButton>; MAX_BUTTONS_PER_SIDE],
    controls: WindowControls,
) -> Vec<WindowButton> {
    slots
        .into_iter()
        .flatten()
        .filter(|btn| match btn {
            WindowButton::Minimize => controls.minimize,
            WindowButton::Maximize => controls.maximize,
            WindowButton::Close => true,
        })
        .collect()
}

pub fn resolve_csd_buttons(
    layout: Option<WindowButtonLayout>,
    controls: WindowControls,
) -> (Vec<WindowButton>, Vec<WindowButton>) {
    let layout = layout.unwrap_or_else(default_button_layout);
    let left = filter_buttons(layout.left, controls);
    let mut right = filter_buttons(layout.right, controls);

    if !left.contains(&WindowButton::Close) && !right.contains(&WindowButton::Close) {
        right.push(WindowButton::Close);
    }

    (left, right)
}

pub fn resize_edge(
    pos: Point<Pixels>,
    border: Pixels,
    size: Size<Pixels>,
    tiling: Tiling,
) -> Option<ResizeEdge> {
    let top = !tiling.top && pos.y < border;
    let bottom = !tiling.bottom && pos.y > size.height - border;
    let left = !tiling.left && pos.x < border;
    let right = !tiling.right && pos.x > size.width - border;

    match (top, bottom, left, right) {
        (true, _, true, _) => Some(ResizeEdge::TopLeft),
        (true, _, _, true) => Some(ResizeEdge::TopRight),
        (_, true, true, _) => Some(ResizeEdge::BottomLeft),
        (_, true, _, true) => Some(ResizeEdge::BottomRight),
        (true, _, false, false) => Some(ResizeEdge::Top),
        (_, true, false, false) => Some(ResizeEdge::Bottom),
        (false, false, true, _) => Some(ResizeEdge::Left),
        (false, false, false, true) => Some(ResizeEdge::Right),
        (false, false, false, false) => None,
    }
}

fn resize_cursor(edge: ResizeEdge) -> CursorStyle {
    match edge {
        ResizeEdge::Top | ResizeEdge::Bottom => CursorStyle::ResizeUpDown,
        ResizeEdge::Left | ResizeEdge::Right => CursorStyle::ResizeLeftRight,
        ResizeEdge::TopLeft | ResizeEdge::BottomRight => CursorStyle::ResizeUpLeftDownRight,
        ResizeEdge::TopRight | ResizeEdge::BottomLeft => CursorStyle::ResizeUpRightDownLeft,
    }
}

pub fn wrap_window_chrome(
    app: &AvailabyteApp,
    window: &mut Window,
    cx: &mut Context<AvailabyteApp>,
    content: AnyElement,
) -> AnyElement {
    let gpui::Decorations::Client { tiling } = window.window_decorations() else {
        window.set_client_inset(px(0.0));
        return content;
    };

    let p = app.palette();
    let active = window.is_window_active();
    let frame_border = if active { p.border } else { p.border_subtle };

    window.set_client_inset(CSD_SHADOW_SIZE);
    window.set_client_corner_radii(Corners {
        top_left: if tiling.top || tiling.left {
            px(0.0)
        } else {
            CSD_CORNER_RADIUS
        },
        top_right: if tiling.top || tiling.right {
            px(0.0)
        } else {
            CSD_CORNER_RADIUS
        },
        bottom_right: if tiling.bottom || tiling.right {
            px(0.0)
        } else {
            CSD_CORNER_RADIUS
        },
        bottom_left: if tiling.bottom || tiling.left {
            px(0.0)
        } else {
            CSD_CORNER_RADIUS
        },
    });

    div()
        .id("csd-window-backdrop")
        .size_full()
        .bg(transparent_black())
        .when(!tiling.top, |d| d.pt(CSD_SHADOW_SIZE))
        .when(!tiling.bottom, |d| d.pb(CSD_SHADOW_SIZE))
        .when(!tiling.left, |d| d.pl(CSD_SHADOW_SIZE))
        .when(!tiling.right, |d| d.pr(CSD_SHADOW_SIZE))
        .child(
            canvas(
                |_bounds, window, _cx| {
                    window.insert_hitbox(
                        Bounds::new(point(px(0.0), px(0.0)), window.viewport_size()),
                        HitboxBehavior::Normal,
                    )
                },
                move |_bounds, hitbox, window, _cx| {
                    if let Some(edge) = resize_edge(
                        window.mouse_position(),
                        CSD_SHADOW_SIZE,
                        window.viewport_size(),
                        tiling,
                    ) {
                        window.set_cursor_style(resize_cursor(edge), &hitbox);
                    }
                },
            )
            .size_full()
            .absolute(),
        )
        .on_mouse_move(move |ev, window, _| {
            if resize_edge(
                ev.position,
                CSD_SHADOW_SIZE,
                window.viewport_size(),
                tiling,
            )
            .is_some()
            {
                window.refresh();
            }
        })
        .on_mouse_down(MouseButton::Left, move |ev, window, _| {
            if let Some(edge) = resize_edge(
                ev.position,
                CSD_SHADOW_SIZE,
                window.viewport_size(),
                tiling,
            ) {
                window.start_window_resize(edge);
            }
        })
        .child(
            div()
                .id("csd-window-frame")
                .size_full()
                .flex()
                .flex_col()
                .overflow_hidden()
                .bg(p.canvas)
                .cursor(CursorStyle::Arrow)
                .border_color(frame_border)
                .when(!(tiling.top || tiling.left), |d| {
                    d.rounded_tl(CSD_CORNER_RADIUS)
                })
                .when(!(tiling.top || tiling.right), |d| {
                    d.rounded_tr(CSD_CORNER_RADIUS)
                })
                .when(!(tiling.bottom || tiling.left), |d| {
                    d.rounded_bl(CSD_CORNER_RADIUS)
                })
                .when(!(tiling.bottom || tiling.right), |d| {
                    d.rounded_br(CSD_CORNER_RADIUS)
                })
                .when(!tiling.top, |d| d.border_t(CSD_FRAME_BORDER))
                .when(!tiling.bottom, |d| d.border_b(CSD_FRAME_BORDER))
                .when(!tiling.left, |d| d.border_l(CSD_FRAME_BORDER))
                .when(!tiling.right, |d| d.border_r(CSD_FRAME_BORDER))
                .when(!tiling.is_tiled(), |d| {
                    d.shadow(vec![
                        BoxShadow::new(
                            px(0.0),
                            px(0.0),
                            Hsla {
                                h: 0.0,
                                s: 0.0,
                                l: 0.0,
                                a: if active { 0.36 } else { 0.20 },
                            },
                        )
                        .blur_radius(CSD_SHADOW_SIZE / 2.0),
                    ])
                })
                .child(render_csd_titlebar(window, cx, p))
                .child(div().flex_1().min_h_0().w_full().overflow_hidden().child(content)),
        )
        .into_any_element()
}

fn render_csd_titlebar(window: &Window, cx: &App, p: ThemePalette) -> impl IntoElement {
    let active = window.is_window_active();
    let maximized = window.is_maximized();
    let controls = window.window_controls();
    let (left_buttons, right_buttons) = resolve_csd_buttons(cx.button_layout(), controls);

    div()
        .id("csd-titlebar")
        .h(CSD_TITLEBAR_HEIGHT)
        .w_full()
        .flex_none()
        .px_2()
        .bg(p.sidebar)
        .border_b_1()
        .border_color(p.border)
        .flex()
        .items_center()
        .justify_between()
        .on_mouse_down(MouseButton::Left, move |ev, window, _| {
            if ev.click_count >= 2 && controls.maximize {
                window.zoom_window();
            } else {
                window.start_window_move();
            }
        })
        .on_mouse_down(MouseButton::Right, move |ev, window, _| {
            if controls.window_menu {
                window.show_window_menu(ev.position);
            }
        })
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .justify_start()
                .when(!left_buttons.is_empty(), |d| {
                    d.child(render_csd_button_group(
                        "csd-controls-left",
                        left_buttons,
                        active,
                        maximized,
                        p,
                    ))
                }),
        )
        .child(
            div()
                .flex_none()
                .px_2()
                .text_xs()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if active {
                    p.text_secondary
                } else {
                    p.text_muted
                })
                .child("Availabyte"),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .justify_end()
                .when(!right_buttons.is_empty(), |d| {
                    d.child(render_csd_button_group(
                        "csd-controls-right",
                        right_buttons,
                        active,
                        maximized,
                        p,
                    ))
                }),
        )
}

fn render_csd_button_group(
    id: &'static str,
    buttons: Vec<WindowButton>,
    active: bool,
    maximized: bool,
    p: ThemePalette,
) -> impl IntoElement {
    // Stop mouse-down bubbling here (parent of the buttons) so child buttons'
    // `on_click` still captures `pending_mouse_down` during bubble without
    // triggering titlebar window-move or window-menu handlers.
    div()
        .id(id)
        .flex()
        .items_center()
        .gap(px(4.0))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
        .children(
            buttons
                .into_iter()
                .map(|btn| render_csd_button(btn, active, maximized, p)),
        )
}

fn render_csd_button(
    button: WindowButton,
    active: bool,
    maximized: bool,
    p: ThemePalette,
) -> impl IntoElement {
    let icon_color: Hsla = if button == WindowButton::Close {
        if active { p.text_primary } else { p.text_muted }
    } else if active {
        p.text_secondary
    } else {
        p.text_muted
    }
    .into();

    let base = div()
        .id(("csd-win-btn", button as u64))
        .w(px(28.0))
        .h(px(26.0))
        .rounded(px(6.0))
        .border_1()
        .border_color(transparent_black())
        .cursor_pointer()
        .flex()
        .items_center()
        .justify_center()
        .child(paint_window_button_glyph(button, maximized, icon_color));

    match button {
        WindowButton::Minimize => base
            .hover(move |s| s.bg(p.hover))
            .on_click(|_, window, _| {
                window.minimize_window();
            }),
        WindowButton::Maximize => base
            .hover(move |s| s.bg(p.hover))
            .on_click(|_, window, _| {
                window.zoom_window();
            }),
        WindowButton::Close => base
            .hover(move |s| s.bg(p.danger_soft).border_color(p.danger))
            .on_click(|_, window, _| {
                window.remove_window();
            }),
    }
}

fn paint_window_button_glyph(
    button: WindowButton,
    maximized: bool,
    color: Hsla,
) -> impl IntoElement {
    canvas(
        |bounds, _, _| bounds,
        move |bounds, _, window, _| {
            let cx = f32::from(bounds.origin.x) + f32::from(bounds.size.width) * 0.5;
            let cy = f32::from(bounds.origin.y) + f32::from(bounds.size.height) * 0.5;

            let path = match button {
                WindowButton::Minimize => {
                    let mut b = PathBuilder::stroke(px(1.3));
                    b.move_to(point(px(cx - 4.5), px(cy)));
                    b.line_to(point(px(cx + 4.5), px(cy)));
                    b.build()
                }
                WindowButton::Maximize if !maximized => {
                    let mut b = PathBuilder::stroke(px(1.3));
                    let l = cx - 4.2;
                    let r = cx + 4.2;
                    let t = cy - 4.2;
                    let bot = cy + 4.2;
                    b.move_to(point(px(l), px(t)));
                    b.line_to(point(px(r), px(t)));
                    b.line_to(point(px(r), px(bot)));
                    b.line_to(point(px(l), px(bot)));
                    b.close();
                    b.build()
                }
                WindowButton::Maximize => {
                    let mut b = PathBuilder::stroke(px(1.2));
                    let fl = cx - 4.2;
                    let fr = cx + 2.4;
                    let ft = cy - 2.4;
                    let fb = cy + 4.2;
                    b.move_to(point(px(fl), px(ft)));
                    b.line_to(point(px(fr), px(ft)));
                    b.line_to(point(px(fr), px(fb)));
                    b.line_to(point(px(fl), px(fb)));
                    b.close();
                    b.move_to(point(px(cx - 2.2), px(ft)));
                    b.line_to(point(px(cx - 2.2), px(cy - 4.2)));
                    b.line_to(point(px(cx + 4.2), px(cy - 4.2)));
                    b.line_to(point(px(cx + 4.2), px(cy + 2.2)));
                    b.line_to(point(px(fr), px(cy + 2.2)));
                    b.build()
                }
                WindowButton::Close => {
                    let mut b = PathBuilder::stroke(px(1.4));
                    b.move_to(point(px(cx - 4.2), px(cy - 4.2)));
                    b.line_to(point(px(cx + 4.2), px(cy + 4.2)));
                    b.move_to(point(px(cx + 4.2), px(cy - 4.2)));
                    b.line_to(point(px(cx - 4.2), px(cy + 4.2)));
                    b.build()
                }
            };

            if let Ok(path) = path {
                window.paint_path(path, color);
            }
        },
    )
    .size(px(10.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::size;

    #[test]
    fn content_width_accounts_for_each_visible_frame_edge() {
        let width = px(1000.0);
        let client = |tiling| content_width(width, gpui::Decorations::Client { tiling });
        assert_eq!(content_width(width, gpui::Decorations::Server), width);
        assert_eq!(client(Tiling::default()), px(982.0));
        assert_eq!(client(Tiling::tiled()), width);
        let left_tiled = Tiling {
            left: true,
            ..Tiling::default()
        };
        assert_eq!(client(left_tiled), px(991.0));
    }

    #[test]
    fn resolve_csd_buttons_handles_defaults_sides_and_close_fallback() {
        let full = WindowControls::default();
        let (left, right) = resolve_csd_buttons(None, full);
        assert!(left.is_empty());
        assert_eq!(
            right,
            vec![
                WindowButton::Minimize,
                WindowButton::Maximize,
                WindowButton::Close
            ]
        );

        let left_layout = WindowButtonLayout {
            left: [
                Some(WindowButton::Close),
                Some(WindowButton::Minimize),
                Some(WindowButton::Maximize),
            ],
            right: [None; MAX_BUTTONS_PER_SIDE],
        };
        let (left, right) = resolve_csd_buttons(Some(left_layout), full);
        assert_eq!(
            left,
            vec![
                WindowButton::Close,
                WindowButton::Minimize,
                WindowButton::Maximize
            ]
        );
        assert!(right.is_empty());

        let restricted = WindowControls {
            fullscreen: false,
            maximize: false,
            minimize: false,
            window_menu: false,
        };
        let (left, right) = resolve_csd_buttons(None, restricted);
        assert!(left.is_empty());
        assert_eq!(right, vec![WindowButton::Close]);

        let empty_layout = WindowButtonLayout {
            left: [None; MAX_BUTTONS_PER_SIDE],
            right: [None; MAX_BUTTONS_PER_SIDE],
        };
        let (left, right) = resolve_csd_buttons(Some(empty_layout), full);
        assert!(left.is_empty());
        assert_eq!(right, vec![WindowButton::Close]);
    }

    #[test]
    fn resize_edge_respects_corners_edges_and_tiling() {
        let win_size = size(px(800.0), px(600.0));
        let border = px(8.0);
        let floating = Tiling::default();

        assert_eq!(
            resize_edge(point(px(2.0), px(2.0)), border, win_size, floating),
            Some(ResizeEdge::TopLeft)
        );
        assert_eq!(
            resize_edge(point(px(796.0), px(3.0)), border, win_size, floating),
            Some(ResizeEdge::TopRight)
        );
        assert_eq!(
            resize_edge(point(px(4.0), px(595.0)), border, win_size, floating),
            Some(ResizeEdge::BottomLeft)
        );
        assert_eq!(
            resize_edge(point(px(795.0), px(597.0)), border, win_size, floating),
            Some(ResizeEdge::BottomRight)
        );
        assert_eq!(
            resize_edge(point(px(400.0), px(2.0)), border, win_size, floating),
            Some(ResizeEdge::Top)
        );
        assert_eq!(
            resize_edge(point(px(400.0), px(596.0)), border, win_size, floating),
            Some(ResizeEdge::Bottom)
        );
        assert_eq!(
            resize_edge(point(px(2.0), px(300.0)), border, win_size, floating),
            Some(ResizeEdge::Left)
        );
        assert_eq!(
            resize_edge(point(px(795.0), px(300.0)), border, win_size, floating),
            Some(ResizeEdge::Right)
        );
        assert_eq!(
            resize_edge(point(px(400.0), px(300.0)), border, win_size, floating),
            None
        );

        assert_eq!(
            resize_edge(point(px(2.0), px(2.0)), border, win_size, Tiling::tiled()),
            None
        );

        let left_tiled = Tiling {
            top: true,
            bottom: true,
            left: true,
            right: false,
        };
        assert_eq!(
            resize_edge(point(px(2.0), px(300.0)), border, win_size, left_tiled),
            None
        );
        assert_eq!(
            resize_edge(point(px(796.0), px(300.0)), border, win_size, left_tiled),
            Some(ResizeEdge::Right)
        );
    }

    #[test]
    fn preferred_window_decorations_maps_frame_modes() {
        assert_eq!(
            preferred_window_decorations(WindowFrameMode::Integrated),
            WindowDecorations::Client
        );
        assert_eq!(
            preferred_window_decorations(WindowFrameMode::System),
            WindowDecorations::Server
        );
    }
}
