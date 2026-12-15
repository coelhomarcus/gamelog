// No console window next to the app in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod api;
mod autostart;
mod backup;
mod config;
mod downloads;
mod edit;
mod emulators;
mod export;
mod format;
mod grow;
mod hint;
mod images;
mod index;
mod instance;
mod jump_list;
mod launcher;
mod logos;
mod menu;
mod nav;
mod owned;
mod pcsx2;
mod playing;
mod profile;
mod roms;
mod sessions;
mod shell;
mod shortcut;
mod state;
mod systems;
mod theme;
mod toast;
mod tray;
mod update;
mod views;
mod widgets;

use gpui_kit::component::TitleBar;
use gpui_kit::{AppContext as _, Bounds, TaskExt as _, WindowBounds, WindowOptions, px, size};

use crate::{
    instance::Request,
    shell::Shell,
    state::{AppState, MainWindow},
};

fn main() {
    // The installer and the updates run the app with a task of their own, which ends it here.
    let just_updated = update::startup();
    config::adopt_legacy_folders();
    config::adopt_roaming_folder();
    let request = Request::from_args();
    // A Uroboros is already open: it does what was asked, and this one is not needed.
    if instance::hand_over(request) {
        return;
    }
    // One that could not be installed is not tried again and again.
    if !just_updated {
        update::install_pending();
    }
    gpui_kit::application()
        // The default bundle only has the icons the components themselves use.
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            // The text the components carry themselves, like the months of the calendar.
            gpui_kit::component::set_locale("pt-BR");
            theme::init(cx);
            toast::init(cx);
            images::init(cx);
            AppState::init(cx);
            update::init(cx);
            // The app still works without the icon; closing the window then quits it.
            if let Err(error) = tray::init(cx) {
                eprintln!("cannot create the tray icon: {error:#}");
            }
            jump_list::init(cx);
            if let Some(mut requests) = instance::listen() {
                cx.spawn(async move |cx| {
                    while let Some(request) = requests.recv().await {
                        cx.update(|cx| answer(request, cx));
                    }
                })
                .detach();
            }
            // Opened to start a game, the app stays in the notification area.
            let hidden = matches!(request, Request::Play(_)) && tray::is_present(cx);
            answer(request, cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(1320.), px(860.)),
                    cx,
                ))),
                window_min_size: Some(size(px(920.), px(600.))),
                show: !hidden,
                ..TitleBar::window_options()
            };
            gpui_kit::open_window(options, cx, |window, cx| {
                window.set_window_title("Uroboros");
                cx.set_global(MainWindow(window.window_handle()));
                window.on_window_should_close(cx, |window, cx| {
                    if AppState::get(cx).config.quit_on_close || !tray::is_present(cx) {
                        // The window of the friends does not keep the app open by itself.
                        cx.quit();
                        return true;
                    }
                    tray::hide(window);
                    false
                });
                cx.new(|cx| Shell::new(window, cx))
            })
            .detach_and_log_err(cx);
            if !hidden {
                cx.activate(true);
            }
        });
}

/// What this or a later instance was opened for.
fn answer(request: Request, cx: &mut gpui_kit::App) {
    match request {
        Request::Open => tray::show(cx),
        Request::Play(game_id) => {
            AppState::global(cx).update(cx, |state, cx| state.play_when_ready(game_id, cx));
        }
    }
}
