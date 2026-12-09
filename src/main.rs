//! Strata · 本地推理控制台 —— Windows 原生桌面管理器。

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod cli;
mod fonts;
mod hardware;
mod i18n;
mod icons;
mod model;
mod platform;
mod service;
mod storage;
mod telemetry;
mod theme;
mod tray;
mod ui;

use app::App;
use iced::{Size, window};

fn main() -> iced::Result {
    if !platform::ensure_single_instance() {
        return Ok(());
    }

    let settings = storage::load_settings().unwrap_or_default();
    let tray_mode = std::env::args().any(|arg| arg == "--tray");
    let start_hidden = tray_mode && settings.tray;

    iced::application(App::new, App::update, App::view)
        .title("Strata · 本地推理控制台")
        .default_font(fonts::regular())
        .theme(App::theme)
        .subscription(App::subscription)
        .window(window::Settings {
            size: Size::new(
                settings.window_width.max(980.0),
                settings.window_height.max(620.0),
            ),
            min_size: Some(Size::new(980.0, 620.0)),
            visible: !start_hidden,
            icon: icons::window_icon(64),
            ..window::Settings::default()
        })
        .antialiasing(true)
        .run()
}
