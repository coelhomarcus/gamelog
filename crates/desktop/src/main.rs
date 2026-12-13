// No console window next to the app in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod api;
mod autostart;
mod config;
mod edit;
mod format;
mod images;
mod launcher;
mod sessions;
mod shell;
mod state;
mod systems;
mod theme;
mod toast;
mod tray;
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
            // The text the components carry themselves, like the months of the calendar.
            gpui_kit::component::set_locale("pt-BR");
            theme::init(cx);
            toast::init(cx);
            images::init(cx);
            AppState::init(cx);
            // The app still works without the icon; closing the window then quits it.
            if let Err(error) = tray::init(cx) {
                eprintln!("cannot create the tray icon: {error:#}");
            }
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
                window.on_window_should_close(cx, |window, cx| {
                    if AppState::get(cx).config.quit_on_close || !tray::is_present(cx) {
                        return true;
                    }
                    tray::hide(window);
                    false
                });
                cx.new(|cx| Shell::new(window, cx))
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
