//! The games played last, in the menu Windows opens over the icon of the taskbar. Each opens as its
//! shortcut on the desktop would, so it works with the app closed too.

use std::{env, path::PathBuf};

use anyhow::Result;
use gpui_kit::{App, Global, Task};
use windows::{
    Win32::{
        Storage::EnhancedStorage::PKEY_Title,
        System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, StructuredStorage::PROPVARIANT},
        UI::Shell::{
            Common::{IObjectArray, IObjectCollection},
            DestinationList, EnumerableObjectCollection, ICustomDestinationList, IShellLinkW,
            PropertiesSystem::IPropertyStore,
        },
    },
    core::{HSTRING, Interface as _},
};

use crate::{
    api::runtime,
    instance,
    shortcut::{self, Com},
    state::{AppState, recent_games, shortcut_icon},
};

/// As many as Windows shows by default.
const GAMES: usize = 10;

struct Entry {
    title: String,
    arguments: String,
    icon: Option<PathBuf>,
}

#[derive(Default)]
struct JumpList {
    /// What it lists now.
    shown: Option<Vec<(i64, String)>>,
    /// Replaced by the next one, so that a slow icon never brings an older list back.
    _writing: Option<Task<()>>,
}

impl Global for JumpList {}

pub fn init(cx: &mut App) {
    cx.set_global(JumpList::default());
    cx.observe(&AppState::global(cx), |_, cx| update(cx))
        .detach();
}

/// Writes the list again when the games in it change, though the state changes far more often.
fn update(cx: &mut App) {
    let state = AppState::get(cx);
    // Before the catalogue is read there is no game, and the list of the last time is still right.
    if state.library.games.is_empty() {
        return;
    }
    let games: Vec<(i64, String)> = recent_games(state)
        .filter(|game| state.last_played(game.id).is_some())
        .take(GAMES)
        .map(|game| (game.id, game.data.title.clone()))
        .collect();
    if cx.global::<JumpList>().shown.as_ref() == Some(&games) {
        return;
    }
    let icons: Vec<_> = games.iter().map(|(id, _)| shortcut_icon(*id, cx)).collect();
    let listed = games.clone();
    let writing = cx.spawn(async move |_| {
        let entries = runtime().spawn(async move {
            let mut entries = Vec::new();
            for ((id, title), icon) in listed.into_iter().zip(icons) {
                entries.push(Entry {
                    arguments: format!("{} {id}", instance::PLAY),
                    title,
                    icon: icon.await,
                });
            }
            entries
        });
        let Ok(entries) = entries.await else { return };
        // Only now, and from here: this task is dropped when there is a newer list.
        let written = runtime().spawn_blocking(move || write(&entries));
        // Turned off in the settings of Windows, it is refused. Nothing depends on it.
        if let Ok(Err(error)) = written.await {
            eprintln!("cannot write the list of the taskbar: {error:#}");
        }
    });
    cx.set_global(JumpList {
        shown: Some(games),
        _writing: Some(writing),
    });
}

/// Blocks: run it off the main thread.
fn write(entries: &[Entry]) -> Result<()> {
    let _com = Com::init()?;
    let program = env::current_exe()?;
    // SAFETY: COM is ready on this thread for as long as `_com` lives, and every string handed over
    // outlives its call.
    unsafe {
        let list: ICustomDestinationList =
            CoCreateInstance(&DestinationList, None, CLSCTX_INPROC_SERVER)?;
        let mut slots = 0;
        let removed: IObjectArray = list.BeginList(&mut slots)?;
        let removed = arguments_of(&removed)?;
        let items: IObjectCollection =
            CoCreateInstance(&EnumerableObjectCollection, None, CLSCTX_INPROC_SERVER)?;
        // Windows refuses the whole list when it has one the user took out of it.
        let kept = (entries.iter()).filter(|entry| !removed.contains(&entry.arguments));
        for entry in kept.take(slots as usize) {
            let about = format!("Jogar {} pelo Uroboros", entry.title);
            let link = shortcut::link(&program, &entry.arguments, &about, entry.icon.as_deref())?;
            let store: IPropertyStore = link.cast()?;
            store.SetValue(&PKEY_Title, &PROPVARIANT::from(entry.title.as_str()))?;
            store.Commit()?;
            items.AddObject(&link)?;
        }
        if items.GetCount()? > 0 {
            list.AppendCategory(&HSTRING::from("Jogados recentemente"), &items)?;
        }
        list.CommitList()?;
    }
    Ok(())
}

/// # Safety
///
/// COM has to be ready on this thread.
unsafe fn arguments_of(links: &IObjectArray) -> Result<Vec<String>> {
    let mut found = Vec::new();
    // SAFETY: as the caller says; the buffer is passed with its length.
    unsafe {
        for at in 0..links.GetCount()? {
            let link: IShellLinkW = links.GetAt(at)?;
            let mut buffer = [0u16; 1024];
            link.GetArguments(&mut buffer)?;
            let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
            found.push(String::from_utf16_lossy(&buffer[..end]));
        }
    }
    Ok(found)
}
