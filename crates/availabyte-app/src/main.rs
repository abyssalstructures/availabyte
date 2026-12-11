#![cfg_attr(all(target_os = "windows", not(test)), windows_subsystem = "windows")]

mod state;
mod theme;
mod ui;

use std::io::Write;

use availabyte_core::{crash_log_path, format::unix_now_secs};
use gpui::{App, Bounds, TitlebarOptions, WindowBounds, WindowOptions, prelude::*, px, size};
use gpui_platform::application;
use state::AvailabyteApp;

fn install_panic_hook() {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(log_path) = crash_log_path() {
            if let Some(parent) = log_path.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            if let Ok(mut file) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&log_path)
            {
                let ts = unix_now_secs();
                let loc = info
                    .location()
                    .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
                    .unwrap_or_else(|| "<unknown>".to_string());
                let _ = writeln!(file, "[{ts}] PANIC at {loc}: {info}");
            }
        }
        prev(info);
    }));
}

#[cfg(target_os = "linux")]
fn load_linux_window_icon() -> Option<std::sync::Arc<image::RgbaImage>> {
    image::load_from_memory_with_format(
        include_bytes!("../assets/icon-64.png"),
        image::ImageFormat::Png,
    )
    .ok()
    .map(|img| std::sync::Arc::new(img.to_rgba8()))
}

fn main() {
    install_panic_hook();
    application().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1380.0), px(880.0)), cx);
        #[allow(unused_mut)]
        let mut options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("Availabyte".into()),
                ..Default::default()
            }),
            focus: true,
            app_id: Some("availabyte".into()),
            window_min_size: Some(size(px(820.0), px(560.0))),
            ..Default::default()
        };
        #[cfg(target_os = "linux")]
        {
            let initial_settings = availabyte_core::load_settings();
            options.window_decorations = Some(ui::window_chrome::preferred_window_decorations(
                initial_settings.window_frame,
            ));
            options.icon = load_linux_window_icon();
        }
        cx.open_window(
            options,
            |window, cx| cx.new(|cx| AvailabyteApp::new(window, cx)),
        )
        .detach_and_log_err(cx);

        cx.on_window_closed(|cx, _| {
            cx.quit();
        })
        .detach();
        cx.activate(true);
    });
}
