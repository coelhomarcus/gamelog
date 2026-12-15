//! The library: the games this computer starts, and those an account lets it install. It is not
//! the catalogue, which the diary shows: a game bought and never logged is in the library only,
//! and a console game in the backlog is in the diary only.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, Utc};
use uroboros_shared::{AccountList, GameStatus, Platform, PlatformGame};

use crate::{
    config::{IconSource, Launch},
    downloads::{self, Outcome, Stage},
    format, launcher,
    nav::{Owned, Route, Tab},
    state::AppState,
    systems,
};

/// A game of the library, as its list shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub owned: Owned,
    pub title: String,
    pub image_url: Option<String>,
    pub image_explicit: bool,
    /// The small square that stands for it in a list, when that is known here.
    pub icon_url: Option<String>,
    /// To look that up by, when it is not: the title, and the Steam app where there is one.
    pub icon_title: String,
    pub steam_app: Option<i64>,
    /// This computer starts it now.
    pub is_installed: bool,
    /// How it comes to this computer, to filter by. Empty for a game of the catalogue no longer
    /// here.
    pub sources: Vec<Source>,
    /// The system it is played on, as `systems` knows it.
    pub system: Option<&'static str>,
    pub last_played: Option<DateTime<Utc>>,
    /// The user took it out of the list. It is listed only when asked for.
    pub is_hidden: bool,
}

/// How a game of the library comes to this computer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Steam,
    Jast,
    /// A program or a shortcut the user chose.
    Program,
    /// A file an emulator reads.
    Emulator,
}

impl Source {
    pub const ALL: [Self; 4] = [Self::Steam, Self::Jast, Self::Program, Self::Emulator];
}

/// What a game of the library is now: the catalogue may have taken it since it was listed.
pub enum Resolved<'a> {
    Game(i64),
    Account(&'a PlatformGame),
}

/// Every game of the library, in no order.
/// The game the library opens on: the one played last, else the first by name.
pub fn first(state: &AppState) -> Option<Owned> {
    let mut entries = entries(state);
    entries.retain(|entry| !entry.is_hidden);
    let latest = (entries.iter())
        .filter(|entry| entry.last_played.is_some())
        .max_by_key(|entry| entry.last_played);
    latest
        .or_else(|| (entries.iter()).min_by_key(|entry| crate::format::fold(&entry.title)))
        .map(|entry| entry.owned)
}

pub fn entries(state: &AppState) -> Vec<Entry> {
    let mut entries = Vec::new();
    // The Steam apps of the catalogue's games, which an account game must not list twice.
    let mut catalogued_apps = HashSet::new();
    // A game of the catalogue may know its Steam app without being linked to the account.
    let icons: HashMap<&str, &str> = (state.library.platform_games.iter())
        .filter(|game| game.platform == Platform::Steam)
        .filter_map(|game| Some((game.external_id.as_str(), game.icon_url.as_deref()?)))
        .collect();
    for game in &state.library.games {
        if !is_in_library(game.id, state) {
            continue;
        }
        let is_installed = state.can_play(game.id);
        let steam_app = state.steam_app_of(game.id);
        catalogued_apps.extend(steam_app);
        // The one chosen for its shortcut is the one the user wants to know it by.
        let chosen = match state.config.launches.get(&game.id) {
            Some(Launch {
                icon: Some(IconSource::Url(url)),
                ..
            }) => Some(url.as_str()),
            _ => None,
        };
        let of_steam = || icons.get(steam_app?.to_string().as_str()).copied();
        let sources = sources_of(game.id, steam_app, state);
        // Steam, JAST Store and programs are games of this computer, whatever the diary says.
        let system = (game.data.platform.as_deref())
            .and_then(systems::find)
            .map(|system| system.code)
            .or_else(|| {
                let is_pc = sources.iter().any(|source| *source != Source::Emulator);
                is_pc.then_some(PC)
            });
        entries.push(Entry {
            owned: Owned::Game(game.id),
            title: game.data.title.clone(),
            image_url: game.data.cover_url.clone(),
            image_explicit: game.data.cover_explicit,
            icon_url: chosen.or_else(of_steam).map(str::to_owned),
            icon_title: game.data.title.clone(),
            steam_app,
            is_installed,
            sources,
            system,
            last_played: state.last_played(game.id),
            is_hidden: state.is_hidden_from_library(Owned::Game(game.id)),
        });
    }
    let mut seen = HashSet::new();
    for game in &state.library.platform_games {
        if game.hidden || game.game_id.is_some_and(|id| state.game(id).is_some()) {
            continue;
        }
        if is_beside_its_game(game, &state.library.platform_games) {
            continue;
        }
        let Some(owned) = owned_of(game) else {
            continue;
        };
        if let Owned::Steam(app) = owned
            && catalogued_apps.contains(&app)
        {
            continue;
        }
        if !seen.insert(owned) {
            continue;
        }
        let installed = match owned {
            Owned::Steam(app) => state.installed.get(&app),
            Owned::Jast(_) | Owned::Game(_) => None,
        };
        entries.push(Entry {
            owned,
            title: game.name.clone(),
            image_url: game.cover().map(str::to_owned),
            image_explicit: game.cover_explicit(),
            icon_url: game.icon_url.clone(),
            // Extra content has no icon of its own, so it goes by the game it is for.
            icon_title: match owned {
                Owned::Jast(_) => game.alternative_titles.first().unwrap_or(&game.name),
                Owned::Steam(_) | Owned::Game(_) => &game.name,
            }
            .clone(),
            steam_app: match owned {
                Owned::Steam(app) => Some(app),
                Owned::Jast(_) | Owned::Game(_) => None,
            },
            is_installed: installed.is_some() || is_downloaded(game, state),
            sources: vec![match owned {
                Owned::Jast(_) => Source::Jast,
                Owned::Steam(_) | Owned::Game(_) => Source::Steam,
            }],
            system: Some(PC),
            last_played: installed
                .and_then(|installed| installed.last_played)
                .or(game.last_played_at),
            is_hidden: state.is_hidden_from_library(owned),
        });
    }
    entries
}

/// What `systems` calls this computer.
const PC: &str = "PC";

/// How a game of the catalogue comes here: what it was told to open with, and the accounts that
/// install it.
fn sources_of(game_id: i64, steam_app: Option<i64>, state: &AppState) -> Vec<Source> {
    let mut sources = Vec::new();
    if let Some(path) = state.launch_path(game_id) {
        if launcher::is_program(path) {
            sources.push(Source::Program);
        } else if state.emulator_of(game_id).is_some() {
            sources.push(Source::Emulator);
        }
    }
    let on_steam = state.installed_of(game_id).is_some()
        || steam_app.is_some_and(|app| state.can_install(app));
    if on_steam {
        sources.push(Source::Steam);
    }
    if state.jast_game_of(game_id).is_some() || !state.additions_of(game_id).is_empty() {
        sources.push(Source::Jast);
    }
    sources
}

/// Whether a catalogue game is in the library: this computer starts it, or an account installs it or
/// something of it, such as a DLC of a game bought elsewhere.
pub fn is_in_library(game_id: i64, state: &AppState) -> bool {
    state.can_play(game_id)
        || (state.steam_app_of(game_id)).is_some_and(|app| state.can_install(app))
        || state.jast_game_of(game_id).is_some()
        || !state.additions_of(game_id).is_empty()
}

/// The page of a catalogue game as seen from where the user is: the library shows its own games
/// beside their list, and the wishes open what is clicked in them.
pub fn game_route(game_id: i64, state: &AppState) -> Route {
    match state.route.tab() {
        Some(Tab::Library) if is_in_library(game_id, state) => Route::Owned(Owned::Game(game_id)),
        Some(Tab::Wishes) => Route::Wished(game_id),
        _ => page_of(game_id, state),
    }
}

/// The page of a catalogue game where the game belongs: the wishes, for one on no shelf of the
/// diary.
pub fn page_of(game_id: i64, state: &AppState) -> Route {
    let is_finished = || (state.library.finished.iter()).any(|entry| entry.data.game_id == game_id);
    let is_only_wished = (state.game(game_id))
        .is_some_and(|game| game.data.status == Some(GameStatus::Wishlist) && !is_finished());
    match is_only_wished {
        true => Route::Wished(game_id),
        false => Route::Game(game_id),
    }
}

/// Where an account game is in the library, if it is a PC game the account owns.
pub fn owned_of(game: &PlatformGame) -> Option<Owned> {
    if game.list == AccountList::Wishlist {
        return None;
    }
    let id = game.external_id.parse().ok()?;
    match game.platform {
        Platform::Steam => Some(Owned::Steam(id)),
        Platform::Jast => Some(Owned::Jast(id)),
        Platform::Playstation | Platform::Vndb => None,
    }
}

/// The same game in the other PC account, when neither is in the catalogue to say so. By the whole
/// title; with more than one candidate there is none. A DLC is never the game it is for: see
/// [`additions_for`].
pub fn twin_of<'a>(game: &PlatformGame, games: &'a [PlatformGame]) -> Option<&'a PlatformGame> {
    owned_of(game).filter(|_| !game.is_addition)?;
    let wanted = titles(game);
    let mut twins = games.iter().filter(|other| {
        other.platform != game.platform
            && !other.is_addition
            && is_loose(other)
            && !titles(other).is_disjoint(&wanted)
    });
    let twin = twins.next()?;
    twins.next().is_none().then_some(twin)
}

/// The DLCs and patches of another account for `game`, when neither is in the catalogue to say so:
/// those that name it as the game they are for.
pub fn additions_for<'a>(game: &PlatformGame, games: &'a [PlatformGame]) -> Vec<&'a PlatformGame> {
    if game.is_addition || owned_of(game).is_none() {
        return vec![];
    }
    let wanted = titles(game);
    (games.iter())
        .filter(|other| {
            other.is_addition
                && is_loose(other)
                && other
                    .alternative_titles
                    .iter()
                    .any(|title| wanted.contains(&title_key(title)))
        })
        .collect()
}

/// An addition that is listed with the game it is for, and not on its own: that game is in the
/// library through an account.
fn is_beside_its_game(addition: &PlatformGame, games: &[PlatformGame]) -> bool {
    addition.is_addition
        && (games.iter()).any(|game| {
            !game.is_addition && !game.hidden && additions_for(game, games).contains(&addition)
        })
}

/// What an account game is known by, in the form titles are compared in.
fn titles(game: &PlatformGame) -> HashSet<String> {
    std::iter::once(&game.name)
        .chain(&game.alternative_titles)
        .map(|title| title_key(title))
        .filter(|title| !title.is_empty())
        .collect()
}

/// An account game of the library that the catalogue does not know.
fn is_loose(game: &PlatformGame) -> bool {
    !game.hidden && game.game_id.is_none() && owned_of(game).is_some()
}

/// A title without what stores write in their own way: case, accents, "™" and punctuation.
pub fn title_key(title: &str) -> String {
    format::fold(title)
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

/// What to show for a game of the library: its page in the catalogue, once it has one.
pub fn resolve(owned: Owned, state: &AppState) -> Option<Resolved<'_>> {
    let (platform, id) = match owned {
        Owned::Game(id) => return state.game(id).map(|_| Resolved::Game(id)),
        Owned::Steam(id) => (Platform::Steam, id),
        Owned::Jast(id) => (Platform::Jast, id),
    };
    let external_id = id.to_string();
    let game = (state.library.platform_games.iter()).find(|game| {
        game.platform == platform && game.external_id == external_id && owned_of(game).is_some()
    })?;
    match game.game_id.filter(|id| state.game(*id).is_some()) {
        Some(id) => Some(Resolved::Game(id)),
        None => Some(Resolved::Account(game)),
    }
}

/// A game of JAST Store whose program came down and can be started.
fn is_downloaded(game: &PlatformGame, state: &AppState) -> bool {
    downloads::can_download(game)
        && state
            .downloads
            .game_of(&game.external_id)
            .is_some_and(|item| {
                matches!(
                    item.stage,
                    Stage::Done {
                        outcome: Outcome::Program(_),
                        ..
                    }
                )
            })
}

#[cfg(test)]
mod tests {
    use uroboros_shared::{AccountList, Platform, PlatformGame};

    use super::{additions_for, is_beside_its_game, owned_of, twin_of};
    use crate::nav::Owned;

    fn account(platform: Platform, list: AccountList) -> PlatformGame {
        PlatformGame {
            list,
            ..PlatformGame::new(platform, "42".into(), "Game".into())
        }
    }

    #[test]
    fn owns_only_the_pc_games_an_account_has() {
        let owned = |platform, list| owned_of(&account(platform, list));
        assert_eq!(
            owned(Platform::Steam, AccountList::Library),
            Some(Owned::Steam(42))
        );
        assert_eq!(
            owned(Platform::Jast, AccountList::Library),
            Some(Owned::Jast(42))
        );
        assert_eq!(owned(Platform::Steam, AccountList::Wishlist), None);
        assert_eq!(owned(Platform::Playstation, AccountList::Library), None);
        assert_eq!(owned(Platform::Vndb, AccountList::Playing), None);
    }

    #[test]
    fn finds_the_same_game_in_the_other_store() {
        let game =
            |platform, id: &str, name: &str| PlatformGame::new(platform, id.into(), name.into());
        let dlc = PlatformGame {
            alternative_titles: vec!["Tokyo Necro".into()],
            is_addition: true,
            ..game(Platform::Jast, "1", "Tokyo Necro - 18+ Content DLC")
        };
        let games = vec![
            dlc.clone(),
            game(Platform::Steam, "2", "TOKYO NECRO™"),
            game(Platform::Steam, "3", "Tokyo Necro 2"),
            game(Platform::Playstation, "4", "Tokyo Necro"),
            game(Platform::Steam, "5", "Prey"),
            game(Platform::Steam, "6", "PREY"),
            game(Platform::Jast, "8", "Tokyo Necro 2"),
        ];
        let twin =
            |game: &PlatformGame| twin_of(game, &games).map(|twin| twin.external_id.as_str());
        // A DLC is beside the game it is for, and is never that game.
        assert_eq!(twin(&dlc), None);
        assert_eq!(twin(&games[1]), None);
        let additions: Vec<_> = (additions_for(&games[1], &games).iter())
            .map(|addition| addition.external_id.as_str())
            .collect();
        assert_eq!(additions, ["1"]);
        assert!(is_beside_its_game(&dlc, &games), "not listed on its own");
        assert!(additions_for(&games[2], &games).is_empty());
        assert_eq!(twin(&games[2]), Some("8"));
        assert_eq!(
            twin(&game(Platform::Jast, "7", "Prey")),
            None,
            "in doubt, none"
        );
    }
}
