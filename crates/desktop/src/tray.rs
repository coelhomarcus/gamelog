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
    menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem},
};
use windows_sys::Win32::UI::WindowsAndMessaging::{SW_HIDE, SW_SHOW, ShowWindow};

use crate::state::sync_accounts;

/// The id `build.rs` gives `assets/icon.ico` in the executable's resources.
const ICON_RESOURCE: u16 = 1;

const OPEN: &str = "open";
const SYNC: &str = "sync";
const QUIT: &str = "quit";

enum Command {
    Open,
    Sync,
    Quit,
}

/// The icon disappears when this is dropped.
struct Tray(#[expect(dead_code, reason = "only kept alive")] TrayIcon);

impl Global for Tray {}

pub fn init(cx: &mut App) -> Result<()> {
    let menu = Menu::with_items(&[
        &MenuItem::with_id(OPEN, "Abrir GameLog", true, None),
        &MenuItem::with_id(SYNC, "Sincronizar contas", true, None),
        &PredefinedMenuItem::separator(),
        &MenuItem::with_id(QUIT, "Sair", true, None),
    ])?;
    let icon = TrayIconBuilder::new()
        .with_icon(Icon::from_resource(ICON_RESOURCE, None)?)
        .with_tooltip("GameLog")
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
        let command = match event.id.0.as_str() {
            OPEN => Command::Open,
            SYNC => Command::Sync,
            QUIT => Command::Quit,
            _ => return,
        };
        sender.send(command).ok();
    })));
    cx.spawn(async move |cx| {
        while let Some(command) = commands.recv().await {
            cx.update(|cx| run(command, cx));
        }
    })
    .detach();

    cx.set_global(Tray(icon));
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

pub fn hide(window: &Window) {
    set_visible(window, false);
}

fn run(command: Command, cx: &mut App) {
    match command {
        Command::Quit => cx.quit(),
        Command::Open => in_main_window(cx, |window, _| {
            set_visible(window, true);
            window.activate_window();
        }),
        Command::Sync => in_main_window(cx, sync_accounts),
    }
}

/// The app has a single window; dialogs are drawn inside it.
fn in_main_window(cx: &mut App, f: impl FnOnce(&mut Window, &mut App)) {
    if let Some(handle) = cx.windows().first().copied() {
        handle.update(cx, |_, window, cx| f(window, cx)).ok();
    }
}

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
