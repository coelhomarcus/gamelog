// No console window next to the app in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod api;
mod autostart;
mod config;
mod format;
mod images;
mod shell;
mod state;
mod systems;
mod theme;
mod toast;
mod views;
mod widgets;

use gpui_kit::component::TitleBar;
use gpui_kit::{AppContext as _, Bounds, TaskExt as _, WindowBounds, WindowOptions, px, size};

use crate::{shell::Shell, state::AppState};

fn main() {
    gpui_kit::application()
        // The default bundle only has the icons the components themselves use.
        .with_assets(gpui_kit::assets::AllAssets)
        .run(|cx| {
            gpui_kit::init(cx);
            theme::init(cx);
            toast::init(cx);
            images::init(cx);
            AppState::init(cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(1320.), px(860.)),
                    cx,
                ))),
                window_min_size: Some(size(px(920.), px(600.))),
                ..TitleBar::window_options()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                window.set_window_title("GameLog");
                cx.new(|cx| Shell::new(window, cx))
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
