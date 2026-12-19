// No console window next to the app in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod album;
mod api;
mod backup;
mod boxes;
mod config;
mod edit;
mod export;
mod format;
mod grow;
mod hint;
mod images;
mod index;
mod instance;
mod logos;
mod menu;
mod motion;
mod nav;
mod profile;
mod shell;
mod state;
mod systems;
mod theme;
mod toast;
mod update;
mod views;
mod widgets;

use gpui_kit::component::TitleBar;
use gpui_kit::{
    AppContext as _, Bounds, TaskExt as _, Window, WindowBounds, WindowOptions, px, size,
};

use crate::{
    shell::Shell,
    state::{AppState, MainWindow, in_main_window},
};

fn main() {
    // The installer and the updates run the app with a task of their own, which ends it here.
    let just_updated = update::startup();
    config::adopt_legacy_folders();
    config::adopt_roaming_folder();
    // A Uroboros is already open: it comes to the front, and this one is not needed.
    if instance::hand_over() {
        return;
    }
    // One that could not be installed is not tried again and again.
    if !just_updated {
        update::install_pending();
    }
    // Prepare the local header before the first window. Neither the database
    // nor a network request belongs on this path.
    let config = config::Config::load();
    let accounts = profile::cached_accounts();
    let me = profile::shown(&profile::current(&config), &accounts);
    let portrait = images::initial_portrait(me.picture);
    gpui_kit::application()
        // The default bundle only has the icons the components themselves use.
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            // The text the components carry themselves, like the months of the calendar.
            gpui_kit::component::set_locale("pt-BR");
            theme::init(cx);
            config.motion.apply(cx);
            views::game_box::init(cx);
            toast::init(cx);
            images::init(portrait, cx);
            AppState::init(config, accounts, cx);
            update::init(cx);
            if let Some(mut requests) = instance::listen() {
                cx.spawn(async move |cx| {
                    while requests.recv().await.is_some() {
                        cx.update(|cx| in_main_window(cx, |window, _| bring_to_front(window)));
                    }
                })
                .detach();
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
                window.set_window_title("Uroboros");
                cx.set_global(MainWindow(window.window_handle()));
                window.on_window_should_close(cx, |_, cx| {
                    // The window of the friends does not keep the app open by itself.
                    cx.quit();
                    true
                });
                cx.new(|cx| Shell::new(window, cx))
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}

/// Shows the window over the others, out of the taskbar if it was minimised there.
pub fn bring_to_front(window: &mut Window) {
    #[cfg(windows)]
    restore(window);
    window.activate_window();
}

#[cfg(windows)]
fn restore(window: &Window) {
    use raw_window_handle::RawWindowHandle;
    use windows_sys::Win32::UI::WindowsAndMessaging::{IsIconic, SW_RESTORE, ShowWindow};
    // By its trait: GPUI has a `window_handle` of its own.
    if let Ok(handle) = raw_window_handle::HasWindowHandle::window_handle(window)
        && let RawWindowHandle::Win32(handle) = handle.as_raw()
    {
        let hwnd = handle.hwnd.get() as _;
        // SAFETY: the handle belongs to a live window of this thread.
        unsafe {
            if IsIconic(hwnd) != 0 {
                ShowWindow(hwnd, SW_RESTORE);
            }
        }
    }
}
