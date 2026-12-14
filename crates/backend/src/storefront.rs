//! What the pages of the stores show: what they sell, without what the user already has.

use std::collections::HashSet;

use uroboros_shared::{Platform, PlatformGame, Store, StoreShelf, TrendingGame};

use crate::{error::Result, matching::normalize, routes::AppState};

/// Games of a shelf. The stores list more, for some are taken out.
const SHOWN: usize = 20;

/// The games the user has in any account, as a store would recognise them.
struct Owned {
    ids: HashSet<String>,
    titles: HashSet<String>,
}

impl Owned {
    /// `ids` are those of this store already known to be the user's, and `games` what the accounts
    /// have.
    fn new(store: Store, mut ids: HashSet<String>, games: Vec<PlatformGame>) -> Self {
        let mut titles = HashSet::new();
        for game in games {
            // Steam names its games by the same id everywhere, and sells different ones under one
            // title: a game and its remake. Everything else only has its name to go by.
            if store == Store::Steam && game.platform == Platform::Steam {
                ids.insert(game.external_id);
                continue;
            }
            titles.insert(normalize(&game.name));
            // On JAST Store these name the game a DLC belongs to, which is another purchase.
            if game.platform == Platform::Vndb {
                titles.extend(game.alternative_titles.iter().map(|title| normalize(title)));
            }
        }
        // Names with nothing to compare.
        titles.remove("");
        Self { ids, titles }
    }

    async fn read(state: &AppState, store: Store) -> Result<Self> {
        let ids = match store {
            Store::Steam => HashSet::new(),
            Store::Jast => state.integrations().jast_products().await,
        };
        let games = state.db.owned_platform_games().await?;
        Ok(Self::new(store, ids, games))
    }

    fn has(&self, id: &str, title: &str) -> bool {
        self.ids.contains(id) || self.titles.contains(&normalize(title))
    }
}

/// The shelves of a store. One with nothing left to show is not among them.
pub async fn shelves(state: &AppState, store: Store) -> Result<Vec<StoreShelf>> {
    let shelves = state.integrations().store_shelves(store).await?;
    let owned = Owned::read(state, store).await?;
    Ok(shelves
        .into_iter()
        .map(|mut shelf| {
            shelf.items.retain(|item| !owned.has(&item.id, &item.name));
            shelf.items.truncate(SHOWN);
            shelf
        })
        .filter(|shelf| !shelf.items.is_empty())
        .collect())
}

/// What the Steam friends played most in the last two weeks.
pub async fn trending(state: &AppState) -> Result<Vec<TrendingGame>> {
    let owned = Owned::read(state, Store::Steam).await?;
    state
        .integrations()
        .friends_trending(|app, name| owned.has(&app.to_string(), name))
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(platform: Platform, id: &str, name: &str, others: &[&str]) -> PlatformGame {
        PlatformGame {
            alternative_titles: others.iter().map(|title| title.to_string()).collect(),
            ..PlatformGame::new(platform, id.into(), name.into())
        }
    }

    #[test]
    fn steam_goes_by_its_ids_and_the_other_accounts_by_name() {
        let owned = Owned::new(
            Store::Steam,
            HashSet::new(),
            vec![
                game(Platform::Steam, "10", "Harbor Town", &[]),
                game(Platform::Playstation, "PPSA1", "Iron Lighthouse™", &[]),
                game(Platform::Vndb, "v1", "Yuki no Uta", &["Song of Snow"]),
                game(Platform::Vndb, "v2", "???", &[]),
            ],
        );
        assert!(owned.has("10", "Harbor Town"));
        assert!(!owned.has("11", "Harbor Town"), "a remake is another game");
        assert!(owned.has("20", "Iron Lighthouse"));
        assert!(owned.has("21", "Song of Snow"));
        assert!(!owned.has("22", "!!!"), "no name is not a name in common");
    }

    #[test]
    fn jast_store_goes_by_the_product_or_the_name() {
        let owned = Owned::new(
            Store::Jast,
            HashSet::from(["jast001".to_owned()]),
            vec![
                game(Platform::Jast, "79", "Lighthouse of Glass", &[]),
                game(Platform::Jast, "80", "Tokyo Moon - DLC", &["Tokyo Moon"]),
            ],
        );
        assert!(owned.has("jast001", "Renamed since"));
        assert!(owned.has("jast900", "Lighthouse of Glass"));
        assert!(!owned.has("jast002", "Tokyo Moon"), "only its DLC is");
    }
}
