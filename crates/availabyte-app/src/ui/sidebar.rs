use std::sync::{Arc, OnceLock};

use availabyte_core::format_bytes;
use gpui::{
    App, Context, FontWeight, Image, ImageFormat, ImageSource, MouseButton, RenderImage, div, img,
    prelude::*, px, relative,
};

use crate::state::{AvailabyteApp, NavTab};
use crate::ui::pill_badge;
use crate::ui::scrollbar::render_vertical_scrollbar;

fn app_brand_icon(is_light: bool, cx: &App) -> ImageSource {
    static DARK_ICON: OnceLock<Option<Arc<RenderImage>>> = OnceLock::new();
    static LIGHT_ICON: OnceLock<Option<Arc<RenderImage>>> = OnceLock::new();
    let (cache, bytes): (&OnceLock<Option<Arc<RenderImage>>>, &'static [u8]) = if is_light {
        (&LIGHT_ICON, include_bytes!("../../assets/icon-light-64.png"))
    } else {
        (&DARK_ICON, include_bytes!("../../assets/icon-dark-64.png"))
    };
    let decoded = cache.get_or_init(|| {
        Image::from_bytes(ImageFormat::Png, bytes.to_vec())
            .to_image_data(cx.svg_renderer())
            .ok()
    });
    if let Some(render) = decoded {
        ImageSource::Render(render.clone())
    } else {
        ImageSource::Image(Arc::new(Image::from_bytes(ImageFormat::Png, bytes.to_vec())))
    }
}

pub fn render_sidebar(app: &AvailabyteApp, cx: &mut Context<AvailabyteApp>) -> impl IntoElement {
    let p = app.palette();

    let insights_count = app.included_insights().count();
    let dupes_count = app.dupe_groups.len();
    let snaps_count = app.snapshots.len();

    div()
        .w(px(app.settings.sidebar_width))
        .h_full()
        .flex_none()
        .overflow_hidden()
        .bg(p.sidebar)
        .flex()
        .flex_col()
        // Brand row (fixed top)
        .child(
            div()
                .flex_none()
                .px_3()
                .pt_3()
                .pb_2()
                .child(
                    div()
                        .px_2()
                        .py_1()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(img(app_brand_icon(p.light_factor >= 0.5, cx)).size(px(26.0)).flex_none())
                                .child(
                                    div()
                                        .text_base()
                                        .font_weight(FontWeight::BOLD)
                                        .text_color(p.text_primary)
                                        .child("Availabyte"),
                                ),
                        )
                        .child(pill_badge(
                            concat!("v", env!("CARGO_PKG_VERSION")),
                            p.card_alt,
                            p.text_muted,
                        )),
                ),
        )
        // Drives section (flexible height with internal scroll + scrollbar)
        .child(
            div()
                .flex_1()
                .min_h_0()
                .px_3()
                .pb_2()
                .flex()
                .flex_col()
                .gap_2()
                .child(
                    div()
                        .flex_none()
                        .px_2()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.text_muted)
                                .child("DRIVES"),
                        )
                        .child(
                            div()
                                .id("btn-refresh-drives")
                                .px(px(6.0))
                                .py(px(1.0))
                                .rounded(px(4.0))
                                .cursor_pointer()
                                .hover(|s| s.bg(p.hover).text_color(p.text_primary))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.refresh_volumes(cx);
                                    }),
                                )
                                .text_xs()
                                .text_color(p.text_muted)
                                .child(if app.is_loading_volumes {
                                    "..."
                                } else {
                                    "Refresh"
                                }),
                        ),
                )
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_row()
                        .child(
                            div()
                                .id("sidebar-drives-scroll")
                                .flex_1()
                                .min_w_0()
                                .h_full()
                                .overflow_y_scroll()
                                .track_scroll(&app.drives_scroll)
                                .child(
                                    div()
                                        .w_full()
                                        .pb_1()
                                        .flex()
                                        .flex_col()
                                        .gap(px(6.0))
                                        .children(app.volumes.iter().enumerate().map(|(idx, vol)| {
                                    let is_active =
                                        app.active_target.as_ref() == Some(&vol.mount_point);
                                    let is_scanning_this = app.is_scanning
                                        && app.scanning_path.as_ref() == Some(&vol.mount_point);
                                    let is_cached =
                                        app.cached_scans.contains_key(&vol.mount_point);
                                    let pct = if vol.total_bytes > 0 {
                                        ((vol.used_bytes as f64 / vol.total_bytes as f64) * 100.0)
                                            .clamp(0.0, 100.0) as f32
                                    } else {
                                        0.0
                                    };
                                    let vol_clone = vol.clone();

                                    div()
                                        .id(("sidebar-drive", idx))
                                        .flex_none()
                                        .px(px(10.0))
                                        .py(px(7.0))
                                        .rounded(px(10.0))
                                        .bg(if is_active { p.active_item } else { p.card })
                                        .border_1()
                                        .border_color(if is_active { p.accent } else { p.border })
                                        .cursor_pointer()
                                        .hover(|s| s.bg(p.hover))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                this.search_focused = false;
                                                this.select_or_scan_volume(&vol_clone, cx);
                                            }),
                                        )
                                        .flex()
                                        .flex_col()
                                        .gap(px(4.0))
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .gap_1()
                                                .child(
                                                    div()
                                                        .flex_1()
                                                        .min_w_0()
                                                        .text_sm()
                                                        .font_weight(FontWeight::SEMIBOLD)
                                                        .text_color(p.text_primary)
                                                        .truncate()
                                                        .child(vol.display_name.clone()),
                                                )
                                                .child(
                                                    div()
                                                        .flex_none()
                                                        .flex()
                                                        .items_center()
                                                        .gap_1()
                                                        .when(is_scanning_this, |d| {
                                                            d.child(
                                                                div()
                                                                    .text_xs()
                                                                    .font_weight(FontWeight::SEMIBOLD)
                                                                    .text_color(p.accent)
                                                                    .child("Scanning"),
                                                            )
                                                        })
                                                        .when(!is_scanning_this && is_cached, |d| {
                                                            d.child(
                                                                div()
                                                                    .size(px(6.0))
                                                                    .rounded(px(999.0))
                                                                    .bg(p.success),
                                                            )
                                                        })
                                                        .when(!is_scanning_this, |d| {
                                                            d.child(
                                                                div()
                                                                    .text_xs()
                                                                    .text_color(if vol.is_cloud_virtual {
                                                                        p.accent
                                                                    } else {
                                                                        p.text_muted
                                                                    })
                                                                    .child(if vol.is_cloud_virtual {
                                                                        "Cloud".to_string()
                                                                    } else {
                                                                        vol.filesystem.clone()
                                                                    }),
                                                            )
                                                        }),
                                                ),
                                        )
                                        .child(
                                            div().text_xs().text_color(p.text_secondary).child(
                                                format!(
                                                    "{:.0}% used · {} free",
                                                    pct,
                                                    format_bytes(vol.free_bytes)
                                                ),
                                            ),
                                        )
                                        .child(
                                            div()
                                                .w_full()
                                                .h(px(4.0))
                                                .rounded(px(999.0))
                                                .bg(p.card_alt)
                                                .overflow_hidden()
                                                .child(
                                                    div()
                                                        .h_full()
                                                        .w(relative(pct / 100.0))
                                                        .rounded(px(999.0))
                                                        .bg(if pct > 88.0 {
                                                            p.danger
                                                        } else if pct > 75.0 {
                                                            p.warning
                                                        } else {
                                                            p.accent
                                                        }),
                                                ),
                                        )
                                })),
                                ),
                        )
                        .child(render_vertical_scrollbar(
                            "drives-sb",
                            app.drives_scroll.clone(),
                            app.is_dragging_scrollbar("drives-sb"),
                            p,
                            cx,
                        )),
                )
                .child(
                    div()
                        .id("scan-custom-folder")
                        .flex_none()
                        .px_3()
                        .py(px(7.0))
                        .rounded(px(8.0))
                        .border_1()
                        .border_dashed()
                        .border_color(p.border)
                        .cursor_pointer()
                        .hover(|s| s.bg(p.hover))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                this.search_focused = false;
                                this.start_scan_custom_folder(cx);
                            }),
                        )
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.text_secondary)
                        .child("+ Scan Custom Folder..."),
                ),
        )
        // Navigation section (fixed above footer)
        .child(
            div()
                .flex_none()
                .px_3()
                .py_2()
                .border_t_1()
                .border_color(p.border)
                .flex()
                .flex_col()
                .gap_1()
                .child(
                    div()
                        .px_2()
                        .py(px(2.0))
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text_muted)
                        .child("WORKSPACE"),
                )
                .child(nav_item(
                    "nav-overview",
                    "Overview",
                    None,
                    app.active_tab == NavTab::Overview,
                    p,
                    cx.listener(|this, _, _, cx| {
                        this.active_tab = NavTab::Overview;
                        this.search_focused = false;
                        cx.notify();
                    }),
                ))
                .child(nav_item(
                    "nav-insights",
                    "Smart Insights",
                    (insights_count > 0).then(|| insights_count.to_string()),
                    app.active_tab == NavTab::Insights,
                    p,
                    cx.listener(|this, _, _, cx| {
                        this.active_tab = NavTab::Insights;
                        this.search_focused = false;
                        cx.notify();
                    }),
                ))
                .child(nav_item(
                    "nav-duplicates",
                    "Duplicates",
                    (dupes_count > 0).then(|| dupes_count.to_string()),
                    app.active_tab == NavTab::Duplicates,
                    p,
                    cx.listener(|this, _, _, cx| {
                        this.active_tab = NavTab::Duplicates;
                        this.search_focused = false;
                        cx.notify();
                    }),
                ))
                .child(nav_item(
                    "nav-history",
                    "Snapshots & Diff",
                    (snaps_count > 0).then(|| snaps_count.to_string()),
                    app.active_tab == NavTab::History,
                    p,
                    cx.listener(|this, _, _, cx| {
                        this.active_tab = NavTab::History;
                        this.search_focused = false;
                        cx.notify();
                    }),
                )),
        )
        // Bottom pinned Settings + Admin status
        .child(
            div()
                .flex_none()
                .p_3()
                .border_t_1()
                .border_color(p.border)
                .flex()
                .flex_col()
                .gap_2()
                .child(nav_item(
                    "nav-settings",
                    "Settings",
                    Some(
                        if cfg!(target_os = "macos") {
                            "⌘,"
                        } else {
                            "Ctrl+,"
                        }
                        .to_string(),
                    ),
                    app.active_tab == NavTab::Settings,
                    p,
                    cx.listener(|this, _, _, cx| {
                        this.active_tab = NavTab::Settings;
                        this.search_focused = false;
                        cx.notify();
                    }),
                ))
                .when(cfg!(windows), |this| {
                    this.child(
                        div()
                            .id("privilege-pill")
                            .px(px(10.0))
                            .py(px(6.0))
                            .rounded(px(8.0))
                            .bg(if app.is_elevated {
                                p.success_soft
                            } else {
                                p.card_alt
                            })
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(if app.is_elevated {
                                        p.success
                                    } else {
                                        p.text_muted
                                    })
                                    .child(if app.is_elevated {
                                        "Admin · MFT Ready"
                                    } else {
                                        "Standard · Parallel Scan"
                                    }),
                            )
                            .when(!app.is_elevated, |this| {
                                this.cursor_pointer()
                                    .hover(|s| s.bg(p.hover))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.trigger_elevated_relaunch(cx);
                                        }),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .text_color(p.accent)
                                            .child(if app.is_elevating {
                                                "Elevating..."
                                            } else {
                                                "Boost"
                                            }),
                                    )
                            }),
                    )
                }),
        )
}

fn nav_item(
    id: &'static str,
    label: &'static str,
    badge: Option<String>,
    active: bool,
    p: crate::theme::ThemePalette,
    on_click: impl Fn(&gpui::MouseDownEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .px_3()
        .py(px(7.0))
        .rounded(px(8.0))
        .bg(if active {
            p.active_item
        } else {
            gpui::transparent_black().into()
        })
        .cursor_pointer()
        .hover(|s| s.bg(p.hover))
        .on_mouse_down(MouseButton::Left, on_click)
        .flex()
        .items_center()
        .justify_between()
        .child(
            div()
                .text_sm()
                .font_weight(if active {
                    FontWeight::SEMIBOLD
                } else {
                    FontWeight::MEDIUM
                })
                .text_color(if active {
                    p.text_primary
                } else {
                    p.text_secondary
                })
                .child(label),
        )
        .when_some(badge, |this, b| {
            this.child(pill_badge(b, p.card_alt, p.text_muted))
        })
}
