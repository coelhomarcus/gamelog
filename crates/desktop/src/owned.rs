//! The library: the games this computer starts, and those an account lets it install. It is not
//! the catalogue, which the diary shows: a game bought and never logged is in the library only,
//! and a console game in the backlog is in the diary only.

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use uroboros_shared::{AccountList, Platform, PlatformGame};

use crate::{
    downloads::{self, Outcome, Stage},
    nav::{Owned, Route, Tab},
    state::AppState,
};

/// A game of the library, as its list shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct Entry {
    pub owned: Owned,
    pub title: String,
    pub image_url: Option<String>,
    pub image_explicit: bool,
    /// This computer starts it now.
    pub is_installed: bool,
    pub last_played: Option<DateTime<Utc>>,
}

/// What a game of the library is now: the catalogue may have taken it since it was listed.
pub enum Resolved<'a> {
    Game(i64),
    Account(&'a PlatformGame),
}

/// Every game of the library, in no order.
pub fn entries(state: &AppState) -> Vec<Entry> {
    let mut entries = Vec::new();
    // The Steam apps of the catalogue's games, which an account game must not list twice.
    let mut catalogued_apps = HashSet::new();
    for game in &state.library.games {
        if !is_in_library(game.id, state) {
            continue;
        }
        let is_installed = state.can_play(game.id);
        catalogued_apps.extend(state.steam_app_of(game.id));
        entries.push(Entry {
            owned: Owned::Game(game.id),
            title: game.data.title.clone(),
            image_url: game.data.cover_url.clone(),
            image_explicit: game.data.cover_explicit,
            is_installed,
            last_played: state.last_played(game.id),
        });
    }
    let mut seen = HashSet::new();
    for game in &state.library.platform_games {
        if game.hidden || game.game_id.is_some_and(|id| state.game(id).is_some()) {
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
            image_explicit: game.image_explicit,
            is_installed: installed.is_some() || is_downloaded(game, state),
            last_played: installed
                .and_then(|installed| installed.last_played)
                .or(game.last_played_at),
        });
    }
    entries
}

/// Whether a catalogue game is in the library: this computer starts it, or an account installs it.
pub fn is_in_library(game_id: i64, state: &AppState) -> bool {
    state.can_play(game_id)
        || (state.steam_app_of(game_id)).is_some_and(|app| state.can_install(app))
        || state.jast_game_of(game_id).is_some()
}

/// The page of a catalogue game as seen from where the user is: the library shows its own games
/// beside their list, and everything else is the diary's.
pub fn game_route(game_id: i64, state: &AppState) -> Route {
    if state.route.tab() == Some(Tab::Library) && is_in_library(game_id, state) {
        Route::Owned(Owned::Game(game_id))
    } else {
        Route::Game(game_id)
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

    use super::owned_of;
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
}
