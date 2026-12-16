//! Where everything in the library is, by the ids it is looked up with.
//!
//! The screens ask about every game each time they are drawn: which account has it, how it was
//! finished. Looking through the whole library for each answer takes a time that grows with the
//! square of its size.

use std::collections::HashMap;

use uroboros_shared::{FinishedEntry, Game, Library, PlatformGame};

/// Positions in the lists of one library. Worked out again whenever that library changes.
#[derive(Debug, Default)]
pub struct Index {
    games: HashMap<i64, usize>,
    /// The others by the game of the catalogue they are of, in the order of the library.
    accounts: HashMap<i64, Vec<usize>>,
    finished: HashMap<i64, Vec<usize>>,
}

impl Index {
    pub fn of(library: &Library) -> Self {
        let games = library.games.iter().enumerate();
        let accounts = library.platform_games.iter().map(|game| game.game_id);
        let finished = (library.finished.iter()).map(|entry| Some(entry.data.game_id));
        Self {
            games: games.map(|(position, game)| (game.id, position)).collect(),
            accounts: by_game(accounts),
            finished: by_game(finished),
        }
    }

    pub fn game<'a>(&self, library: &'a Library, id: i64) -> Option<&'a Game> {
        library.games.get(*self.games.get(&id)?)
    }

    pub fn accounts_of<'a>(
        &self,
        library: &'a Library,
        game_id: i64,
    ) -> impl Iterator<Item = &'a PlatformGame> + use<'a, '_> {
        pick(&self.accounts, &library.platform_games, game_id)
    }

    pub fn finished_of<'a>(
        &self,
        library: &'a Library,
        game_id: i64,
    ) -> impl Iterator<Item = &'a FinishedEntry> + use<'a, '_> {
        pick(&self.finished, &library.finished, game_id)
    }
}

fn by_game(games: impl Iterator<Item = Option<i64>>) -> HashMap<i64, Vec<usize>> {
    let mut positions: HashMap<i64, Vec<usize>> = HashMap::new();
    for (position, game) in games.enumerate() {
        if let Some(game) = game {
            positions.entry(game).or_default().push(position);
        }
    }
    positions
}

fn pick<'a, 'i, T>(
    positions: &'i HashMap<i64, Vec<usize>>,
    items: &'a [T],
    game_id: i64,
) -> impl Iterator<Item = &'a T> + use<'a, 'i, T> {
    (positions.get(&game_id).into_iter().flatten()).filter_map(|position| items.get(*position))
}

#[cfg(test)]
mod tests {
    use chrono::DateTime;
    use uroboros_shared::{AccountList, Game, GameInput, Library, Platform, PlatformGame};

    use super::Index;

    #[test]
    fn finds_what_belongs_to_a_game() {
        let game = |id| Game {
            id,
            data: GameInput::default(),
            time_to_beat: None,
            created_at: DateTime::UNIX_EPOCH,
            updated_at: DateTime::UNIX_EPOCH,
        };
        let account = |platform, id: &str, game_id, list| PlatformGame {
            game_id,
            list,
            ..PlatformGame::new(platform, id.into(), id.into())
        };
        let library = Library {
            games: vec![game(7), game(3)],
            platform_games: vec![
                account(Platform::Steam, "10", Some(3), AccountList::Library),
                account(Platform::Steam, "20", None, AccountList::Wishlist),
                account(Platform::Vndb, "30", Some(3), AccountList::Library),
            ],
            ..Library::default()
        };
        let index = Index::of(&library);
        assert_eq!(index.game(&library, 3).map(|game| game.id), Some(3));
        assert!(index.game(&library, 4).is_none());
        let accounts = |id| -> Vec<&str> {
            (index
                .accounts_of(&library, id)
                .map(|game| game.external_id.as_str()))
            .collect()
        };
        assert_eq!(accounts(3), ["10", "30"]);
        assert!(accounts(7).is_empty());
    }
}
