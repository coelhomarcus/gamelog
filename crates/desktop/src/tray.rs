//! The icon in the notification area, which keeps the app at hand while its window is hidden.
//!
//! GPUI has no tray of its own. `tray-icon` gives the icon a hidden window on the main thread,
//! whose messages GPUI's loop already dispatches, and reports clicks to global handlers that
//! must be `Send`. Those handlers only forward a command to a GPUI task, which acts on the app.

use std::sync::Arc;

use anyhow::Result;
use gpui_kit::{App, Global, Window};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use tokio::sync::mpsc;
use tray_icon::{
    Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent,
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem, Submenu},
};
use windows_sys::Win32::UI::WindowsAndMessaging::{IsIconic, SW_HIDE, SW_SHOW, ShowWindow};

use crate::state::{AppState, in_main_window, play, recent_games, sync_accounts};

/// The id `build.rs` gives `assets/icon.ico` in the executable's resources.
const ICON_RESOURCE: u16 = 1;

const OPEN: &str = "open";
const SYNC: &str = "sync";
const QUIT: &str = "quit";
/// Followed by the id of the game to start.
const PLAY: &str = "play:";
/// The games "Jogar" offers, the last played first.
const RECENT_GAMES: usize = 5;

enum Command {
    Open,
    Sync,
    Quit,
    Play(i64),
}

struct Tray {
    /// The icon disappears when this is dropped.
    _icon: TrayIcon,
    /// "Jogar", filled with the games of the catalogue this computer can start.
    recent: Submenu,
    /// What `recent` lists now, as (app id, title).
    shown: Vec<(i64, String)>,
}

impl Global for Tray {}

pub fn init(cx: &mut App) -> Result<()> {
    let recent = Submenu::new("Jogar", false);
    let menu = Menu::with_items(&[
        &MenuItem::with_id(OPEN, "Abrir Uroboros", true, None),
        &recent,
        &MenuItem::with_id(SYNC, "Sincronizar contas", true, None),
        &PredefinedMenuItem::separator(),
        &MenuItem::with_id(QUIT, "Sair", true, None),
    ])?;
    let icon = TrayIconBuilder::new()
        .with_icon(Icon::from_resource(ICON_RESOURCE, None)?)
        .with_tooltip("Uroboros")
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()?;

    let (sender, mut commands) = mpsc::unbounded_channel();
    let clicks = sender.clone();
    TrayIconEvent::set_event_handler(Some(move |event| {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } = event
        {
            clicks.send(Command::Open).ok();
        }
    }));
    MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
        let id = event.id.0.as_str();
        let command = match id {
            OPEN => Command::Open,
            SYNC => Command::Sync,
            QUIT => Command::Quit,
            _ => match id.strip_prefix(PLAY).and_then(|app_id| app_id.parse().ok()) {
                Some(game_id) => Command::Play(game_id),
                None => return,
            },
        };
        sender.send(command).ok();
    })));
    cx.spawn(async move |cx| {
        while let Some(command) = commands.recv().await {
            cx.update(|cx| run(command, cx));
        }
    })
    .detach();

    cx.set_global(Tray {
        _icon: icon,
        recent,
        shown: Vec::new(),
    });
    show_recent(cx);
    cx.observe(&AppState::global(cx), |_, cx| show_recent(cx))
        .detach();
    // Windows leaves the icon of a process that ended without removing it until the pointer
    // passes over it.
    cx.on_app_quit(|cx| {
        if cx.has_global::<Tray>() {
            cx.remove_global::<Tray>();
        }
        async {}
    })
    .detach();
    Ok(())
}

/// Without the icon a hidden window could not be brought back.
pub fn is_present(cx: &App) -> bool {
    cx.has_global::<Tray>()
}

/// Brings the window back from the notification area, or to the front.
pub fn show(cx: &mut App) {
    in_main_window(cx, |window, _| {
        set_visible(window, true);
        window.activate_window();
    });
}

pub fn hide(window: &Window) {
    set_visible(window, false);
}

fn run(command: Command, cx: &mut App) {
    match command {
        Command::Quit => cx.quit(),
        Command::Open => show(cx),
        Command::Sync => in_main_window(cx, sync_accounts),
        Command::Play(game_id) => in_main_window(cx, |window, cx| play(game_id, window, cx)),
    }
}

/// Lists in "Jogar" the games this computer can start, the last played first. The menu is rebuilt only
/// when that list changes, though the state changes far more often.
fn show_recent(cx: &mut App) {
    if !cx.has_global::<Tray>() {
        return;
    }
    let games: Vec<(i64, String)> = recent_games(AppState::get(cx))
        .take(RECENT_GAMES)
        .map(|game| (game.id, game.data.title.clone()))
        .collect();
    let tray = cx.global_mut::<Tray>();
    if tray.shown == games {
        return;
    }
    while tray.recent.remove_at(0).is_some() {}
    for (game_id, title) in &games {
        let item = MenuItem::with_id(format!("{PLAY}{game_id}"), title, true, None);
        if let Err(error) = tray.recent.append(&item) {
            eprintln!("cannot list a game in the tray: {error}");
        }
    }
    tray.recent.set_enabled(!games.is_empty());
    tray.shown = games;
}

/// Whether the user, or Uroboros itself, left the window in the taskbar.
pub fn is_minimized(window: &Window) -> bool {
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return false;
    };
    let RawWindowHandle::Win32(handle) = handle.as_raw() else {
        return false;
    };
    // SAFETY: the handle belongs to a live window of this thread.
    unsafe { IsIconic(handle.hwnd.get() as _) != 0 }
}

/// The app has a single window; dialogs are drawn inside it.
/// GPUI can only minimise a window, which would leave it in the taskbar.
fn set_visible(window: &Window, visible: bool) {
    let Ok(handle) = HasWindowHandle::window_handle(window) else {
        return;
    };
    if let RawWindowHandle::Win32(handle) = handle.as_raw() {
        let command = if visible { SW_SHOW } else { SW_HIDE };
        // SAFETY: the handle belongs to a live window of this thread.
        unsafe { ShowWindow(handle.hwnd.get() as _, command) };
    }
}
