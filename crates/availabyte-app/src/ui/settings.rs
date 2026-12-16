use availabyte_core::{
    CacheType, RowDensity, ScanEnginePref, SizeMetric, ThemeMode, VizMode, WindowFrameMode,
    settings_path,
};
use gpui::{Context, FontWeight, MouseButton, div, prelude::*, px};

use crate::state::AvailabyteApp;
use crate::ui::scrollbar::render_vertical_scrollbar;
use crate::ui::{card_container, pill_badge};

pub fn render_settings(app: &AvailabyteApp, cx: &mut Context<AvailabyteApp>) -> impl IntoElement {
    let p = app.palette();
    let s = &app.settings;
    let cfg_path = settings_path()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| "OS config directory".to_string());

    div()
        .flex_1()
        .min_h_0()
        .w_full()
        .flex()
        .flex_row()
        .gap_2()
        .child(
            div()
                .id("settings-scroll")
                .flex_1()
                .min_w_0()
                .h_full()
                .overflow_y_scroll()
                .track_scroll(&app.settings_scroll)
                .child(
                    div()
                        .w_full()
                        .pb_2()
                        .flex()
                        .flex_col()
                        .gap_4()
        // Appearance card
        .child(
            card_container(p)
                .p_5()
                .flex()
                .flex_col()
                .gap_4()
                .child(section_title("Appearance", p))
                .child(setting_row(
                    "Color Theme",
                    "Dark mode is default; switch anytime between Dark and Alabaster Light.",
                    p,
                    div()
                        .flex()
                        .gap_2()
                        .child(option_chip(
                            "set-theme-dark",
                            "Dark (Default)",
                            s.theme == ThemeMode::Dark,
                            p,
                            cx.listener(|this, _, _, cx| {
                                this.set_theme(ThemeMode::Dark, cx);
                            }),
                        ))
                        .child(option_chip(
                            "set-theme-light",
                            "Light",
                            s.theme == ThemeMode::Light,
                            p,
                            cx.listener(|this, _, _, cx| {
                                this.set_theme(ThemeMode::Light, cx);
                            }),
                        )),
                ))
                .when(cfg!(target_os = "linux"), |card| {
                    card.child(setting_row(
                        "Window Frame",
                        "Integrated uses Availabyte's theme-matched titlebar on Wayland and composited X11; System requests native window manager borders.",
                        p,
                        div()
                            .flex()
                            .gap_2()
                            .child(option_chip(
                                "set-frame-integrated",
                                "Integrated (Default)",
                                s.window_frame == WindowFrameMode::Integrated,
                                p,
                                cx.listener(|this, _, window, cx| {
                                    this.set_window_frame(
                                        WindowFrameMode::Integrated,
                                        window,
                                        cx,
                                    );
                                }),
                            ))
                            .child(option_chip(
                                "set-frame-system",
                                "System",
                                s.window_frame == WindowFrameMode::System,
                                p,
                                cx.listener(|this, _, window, cx| {
                                    this.set_window_frame(WindowFrameMode::System, window, cx);
                                }),
                            )),
                    ))
                })
                .child(setting_row(
                    "Table Row Density",
                    "Switch between airy Studio rows and compact high-density rows.",
                    p,
                    div()
                        .flex()
                        .gap_2()
                        .child(option_chip(
                            "set-density-comf",
                            "Comfortable",
                            s.row_density == RowDensity::Comfortable,
                            p,
                            cx.listener(|this, _, _, cx| {
                                this.update_settings(
                                    |cfg| cfg.row_density = RowDensity::Comfortable,
                                    cx,
                                );
                            }),
                        ))
                        .child(option_chip(
                            "set-density-comp",
                            "Compact",
                            s.row_density == RowDensity::Compact,
                            p,
                            cx.listener(|this, _, _, cx| {
                                this.update_settings(
                                    |cfg| cfg.row_density = RowDensity::Compact,
                                    cx,
                                );
                            }),
                        )),
                ))
                .child(setting_row(
                    "Default Visualization",
                    "Choose the initial chart view on the Overview screen.",
                    p,
                    div()
                        .flex()
                        .gap_2()
                        .child(option_chip(
                            "set-viz-sunburst",
                            "Sunburst",
                            s.default_viz == VizMode::Sunburst,
                            p,
                            cx.listener(|this, _, _, cx| {
                                this.viz_mode = VizMode::Sunburst;
                                this.update_settings(
                                    |cfg| cfg.default_viz = VizMode::Sunburst,
                                    cx,
                                );
                            }),
                        ))
                        .child(option_chip(
                            "set-viz-treemap",
                            "Treemap",
                            s.default_viz == VizMode::Treemap,
                            p,
                            cx.listener(|this, _, _, cx| {
                                this.viz_mode = VizMode::Treemap;
                                this.update_settings(
                                    |cfg| cfg.default_viz = VizMode::Treemap,
                                    cx,
                                );
                            }),
                        )),
                ))
                .child(setting_row(
                    "Workspace Layout",
                    "Drag panel dividers in the main window or double-click a handle to reset it.",
                    p,
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(
                            div().text_xs().text_color(p.text_muted).child(format!(
                                "Sidebar {:.0}px · Top {:.0}px · Suggestions {:.0}px",
                                s.sidebar_width, s.overview_top_height, s.suggestions_width
                            )),
                        )
                        .child(
                            div()
                                .id("settings-reset-layout")
                                .px_3()
                                .py(px(6.0))
                                .rounded(px(8.0))
                                .bg(p.card_alt)
                                .border_1()
                                .border_color(p.border)
                                .text_xs()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(p.text_primary)
                                .cursor_pointer()
                                .hover(|st| st.bg(p.hover))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.reset_layout(cx);
                                    }),
                                )
                                .child("Reset Layout"),
                        ),
                )),
        )
        // Scanning & Performance card
        .child(
            card_container(p)
                .p_5()
                .flex()
                .flex_col()
                .gap_4()
                .child(section_title("Scanning & Accuracy", p))
                .when(cfg!(windows), |card| {
                    card.child(setting_row(
                        "Scan Engine",
                        "Auto uses raw sequential NTFS $MFT when elevated and falls back to parallel Win32 scanning.",
                        p,
                        div()
                            .flex()
                            .gap_2()
                            .child(option_chip(
                                "set-eng-mft",
                                "Auto (MFT + Parallel)",
                                s.scan_engine == ScanEnginePref::AutoMft,
                                p,
                                cx.listener(|this, _, _, cx| {
                                    this.update_settings(
                                        |cfg| cfg.scan_engine = ScanEnginePref::AutoMft,
                                        cx,
                                    );
                                }),
                            ))
                            .child(option_chip(
                                "set-eng-walk",
                                "Parallel Walker Only",
                                s.scan_engine == ScanEnginePref::StandardParallel,
                                p,
                                cx.listener(|this, _, _, cx| {
                                    this.update_settings(
                                        |cfg| cfg.scan_engine = ScanEnginePref::StandardParallel,
                                        cx,
                                    );
                                }),
                            )),
                    ))
                })
                .when(cfg!(target_os = "linux"), |card| {
                    card.child(setting_row(
                        "Scan Engine",
                        "Parallel Unix walker honors mount boundaries, deduplicates hardlinks, and computes allocated blocks.",
                        p,
                        pill_badge("Standard Parallel Scanner · Linux", p.accent_soft, p.accent),
                    ))
                    .child(setting_row(
                        "Filesystem Permissions",
                        "System folders such as /root, /etc/ssl/private, or other-user directories require elevated permissions to scan in full.",
                        p,
                        pill_badge(
                            if app.is_elevated {
                                "Running as Root"
                            } else {
                                "Standard User"
                            },
                            if app.is_elevated {
                                p.success_soft
                            } else {
                                p.card_alt
                            },
                            if app.is_elevated {
                                p.success
                            } else {
                                p.text_secondary
                            },
                        ),
                    ))
                })
                .child(setting_row(
                    "Primary Size Metric",
                    "Size on Disk respects cluster allocation, compression, hardlinks, and cloud placeholders (0 B).",
                    p,
                    div()
                        .flex()
                        .gap_2()
                        .child(option_chip(
                            "set-metric-alloc",
                            "Size on Disk",
                            s.size_metric == SizeMetric::Allocated,
                            p,
                            cx.listener(|this, _, _, cx| {
                                this.update_settings(
                                    |cfg| cfg.size_metric = SizeMetric::Allocated,
                                    cx,
                                );
                            }),
                        ))
                        .child(option_chip(
                            "set-metric-logical",
                            "Logical Size",
                            s.size_metric == SizeMetric::Logical,
                            p,
                            cx.listener(|this, _, _, cx| {
                                this.update_settings(
                                    |cfg| cfg.size_metric = SizeMetric::Logical,
                                    cx,
                                );
                            }),
                        )),
                ))
                .when(cfg!(windows), |card| {
                    card.child(setting_row(
                        "Administrator Privileges",
                        "Windows requires elevation to read raw NTFS $MFT tables directly for sub-second drive scans.",
                        p,
                        if app.is_elevated {
                            pill_badge("Elevated · MFT Turbo Active", p.success_soft, p.success)
                                .into_any_element()
                        } else {
                            div()
                                .id("set-relaunch-admin")
                                .px_3()
                                .py(px(6.0))
                                .rounded(px(8.0))
                                .bg(p.accent_soft)
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.accent)
                                .cursor_pointer()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.trigger_elevated_relaunch(cx);
                                    }),
                                )
                                .child(if app.is_elevating {
                                    "Elevating..."
                                } else {
                                    "Relaunch as Administrator"
                                })
                                .into_any_element()
                        },
                    ))
                }),
        )
        // Cleanup & Safety card
        .child(
            card_container(p)
                .p_5()
                .flex()
                .flex_col()
                .gap_4()
                .child(section_title("Cleanup & Safety", p))
                .child(cache_preferences(app, cx))
                .child(setting_row(
                    if cfg!(windows) {
                        "Confirm Before Recycle Bin"
                    } else {
                        "Confirm Before Trash"
                    },
                    if cfg!(windows) {
                        "Show a confirmation dialog before sending staged files and folders to the Recycle Bin."
                    } else {
                        "Show a confirmation dialog before sending staged files and folders to the Trash."
                    },
                    p,
                    option_chip(
                        "set-confirm-trash",
                        if s.confirm_before_trash {
                            "Enabled"
                        } else {
                            "Disabled"
                        },
                        s.confirm_before_trash,
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.update_settings(
                                |cfg| cfg.confirm_before_trash = !cfg.confirm_before_trash,
                                cx,
                            );
                        }),
                    ),
                ))
                .child(setting_row(
                    "\"What is this?\" System Hints",
                    "Display plain-English explanations when inspecting system folders like WinSxS, ext4.vhdx, or hiberfil.sys.",
                    p,
                    option_chip(
                        "set-sys-hints",
                        if s.show_system_hints {
                            "Enabled"
                        } else {
                            "Disabled"
                        },
                        s.show_system_hints,
                        p,
                        cx.listener(|this, _, _, cx| {
                            this.update_settings(
                                |cfg| cfg.show_system_hints = !cfg.show_system_hints,
                                cx,
                            );
                        }),
                    ),
                ))
                .child(setting_row(
                    "Minimum Duplicate File Size",
                    "Skip tiny files during BLAKE3 duplicate analysis to keep duplicate scans instant.",
                    p,
                    div()
                        .flex()
                        .gap_2()
                        .child(option_chip(
                            "set-dupe-1",
                            "1 MB",
                            s.min_dupe_size_mb == 1,
                            p,
                            cx.listener(|this, _, _, cx| {
                                this.update_settings(|cfg| cfg.min_dupe_size_mb = 1, cx);
                            }),
                        ))
                        .child(option_chip(
                            "set-dupe-10",
                            "10 MB",
                            s.min_dupe_size_mb == 10,
                            p,
                            cx.listener(|this, _, _, cx| {
                                this.update_settings(|cfg| cfg.min_dupe_size_mb = 10, cx);
                            }),
                        ))
                        .child(option_chip(
                            "set-dupe-50",
                            "50 MB",
                            s.min_dupe_size_mb == 50,
                            p,
                            cx.listener(|this, _, _, cx| {
                                this.update_settings(|cfg| cfg.min_dupe_size_mb = 50, cx);
                            }),
                        )),
                )),
        )
        // About card
        .child(
            card_container(p)
                .p_5()
                .flex()
                .flex_col()
                .gap_2()
                .child(section_title("About Availabyte", p))
                .child(div().text_xs().text_color(p.text_secondary).child(
                    concat!(
                        "Availabyte v",
                        env!("CARGO_PKG_VERSION"),
                        " · Free & Open Source under the Apache-2.0 License · Built in pure Rust with GPUI.",
                    ),
                ))
                .child(setting_row(
                    "Quit Availabyte",
                    "Close the window and exit Availabyte.",
                    p,
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(pill_badge("Ctrl+Q", p.card_alt, p.text_muted))
                        .child(
                            div()
                                .id("set-quit-app")
                                .px_3()
                                .py(px(6.0))
                                .rounded(px(8.0))
                                .bg(p.danger_soft)
                                .border_1()
                                .border_color(p.danger)
                                .text_xs()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.danger)
                                .cursor_pointer()
                                .hover(|s| s.opacity(0.9))
                                .on_click(|_, window, _| {
                                    window.remove_window();
                                })
                                .child("Quit"),
                        ),
                ))
                .child(
                    div()
                        .text_xs()
                        .text_color(p.text_muted)
                        .child(format!("Settings file: {cfg_path}")),
                ),
        )
                )
        )
        .child(render_vertical_scrollbar(
            "settings-sb",
            app.settings_scroll.clone(),
            app.is_dragging_scrollbar("settings-sb"),
            p,
            cx,
        ))
        .into_any_element()
}

fn cache_preferences(app: &AvailabyteApp, cx: &mut Context<AvailabyteApp>) -> impl IntoElement {
    let p = app.palette();
    div()
        .pt_2()
        .border_t_1()
        .border_color(p.border_subtle)
        .flex()
        .flex_col()
        .gap_2()
        .child(div().text_xs().font_weight(FontWeight::SEMIBOLD).child("Cache suggestions"))
        .child(div().text_xs().text_color(p.text_secondary).child(
            "Checked types appear in cleanup suggestions on all drives. Unchecking a type also unstages matching items and their parent folders.",
        ))
        .child(
            div().flex().flex_wrap().gap_2().children(
                CacheType::ALL.into_iter().enumerate().map(|(index, kind)| {
                    let enabled = !app.settings.excluded_cache_types.contains(&kind);
                    div()
                        .id(("cache-pref", index))
                        .role(gpui::Role::CheckBox)
                        .aria_label(if app.is_trashing {
                            format!("{} (unavailable during cleanup)", kind.label())
                        } else {
                            kind.label().to_string()
                        })
                        .aria_toggled(enabled.into())
                        .when(app.is_trashing, |d| d.opacity(0.5))
                        .w(px(190.0))
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap_2()
                        .px(px(10.0))
                        .py(px(6.0))
                        .rounded(px(6.0))
                        .bg(p.card_alt)
                        .text_xs()
                        .text_color(if enabled { p.text_primary } else { p.text_secondary })
                        .when(!app.is_trashing, |d| {
                            d.cursor_pointer().hover(|s| s.bg(p.hover)).on_click(
                                cx.listener(move |this, _, _, cx| this.toggle_cache_type(kind, cx))
                            )
                        })
                        .child(
                            div()
                                .size(px(15.0))
                                .rounded(px(4.0))
                                .border_1()
                                .border_color(if enabled { p.accent } else { p.text_muted })
                                .flex()
                                .items_center()
                                .justify_center()
                                .when(enabled, |d| d.bg(p.accent).text_color(gpui::white()).child("✓")),
                        )
                        .child(kind.label())
                }),
            ),
        )
}

fn section_title(title: &'static str, p: crate::theme::ThemePalette) -> impl IntoElement {
    div()
        .text_sm()
        .font_weight(FontWeight::BOLD)
        .text_color(p.text_primary)
        .child(title)
}

fn setting_row(
    title: &'static str,
    subtitle: &'static str,
    p: crate::theme::ThemePalette,
    control: impl IntoElement,
) -> impl IntoElement {
    div()
        .pt_2()
        .border_t_1()
        .border_color(p.border_subtle)
        .flex()
        .items_center()
        .justify_between()
        .gap_6()
        .child(
            div()
                .flex_1()
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_xs()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(p.text_primary)
                        .child(title),
                )
                .child(div().text_xs().text_color(p.text_muted).child(subtitle)),
        )
        .child(control)
}

fn option_chip(
    id: &'static str,
    label: &'static str,
    active: bool,
    p: crate::theme::ThemePalette,
    on_click: impl Fn(&gpui::MouseDownEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .px_3()
        .py(px(6.0))
        .rounded(px(8.0))
        .bg(if active { p.accent_soft } else { p.card_alt })
        .border_1()
        .border_color(if active { p.accent } else { p.border })
        .text_xs()
        .font_weight(FontWeight::MEDIUM)
        .text_color(if active { p.accent } else { p.text_secondary })
        .cursor_pointer()
        .hover(|s| s.bg(p.hover))
        .on_mouse_down(MouseButton::Left, on_click)
        .child(label)
}
