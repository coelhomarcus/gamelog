//! What the pages of the stores show: what they sell, without what the user already has.

use std::collections::HashSet;

use uroboros_shared::{Platform, PlatformGame, Store, StoreSearch, StoreShelf, TrendingGame};

use crate::{error::Result, matching::normalize, routes::AppState};

/// Games of a shelf. The stores list more, for some are taken out.
const SHOWN: usize = 20;
/// Fewer than this left of a shelf, after the others took theirs, are not worth a title.
const WORTH_A_SHELF: usize = 3;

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

/// Leaves each game on one shelf only. The lists of a store overlap: what is on sale sells best, so
/// its page would show the same games again and again. The first one, with which the store opens, is
/// left whole. Then the shortest chooses first, for a long one has others to show in the place of
/// what it gives up.
fn without_repeats(shelves: &mut [StoreShelf]) {
    let mut order: Vec<usize> = (0..shelves.len()).collect();
    order.sort_by_key(|index| (*index != 0, shelves[*index].items.len()));
    let mut shown = HashSet::new();
    for index in order {
        let items = &mut shelves[index].items;
        let listed = items.len();
        items.retain(|item| !shown.contains(&item.id));
        if items.len() < listed && items.len() < WORTH_A_SHELF {
            // What is left may still be on a longer one.
            items.clear();
        }
        items.truncate(SHOWN);
        shown.extend(items.iter().map(|item| item.id.clone()));
    }
}

/// The shelves of a store. One with nothing left to show is not among them.
pub async fn shelves(state: &AppState, store: Store) -> Result<Vec<StoreShelf>> {
    let mut shelves = state.integrations().store_shelves(store).await?;
    let owned = Owned::read(state, store).await?;
    for shelf in &mut shelves {
        shelf.items.retain(|item| !owned.has(&item.id, &item.name));
    }
    without_repeats(&mut shelves);
    shelves.retain(|shelf| !shelf.items.is_empty());
    Ok(shelves)
}

/// What JAST Store sells by that name. Nothing is asked of the store for an empty one.
pub async fn search_jast(state: &AppState, phrase: &str) -> Result<StoreSearch> {
    if phrase.is_empty() {
        return Ok(StoreSearch::default());
    }
    let integrations = state.integrations();
    let items = integrations.jast_search(phrase).await?;
    let mut bought = integrations.jast_bought().await;
    let bought = (items.iter())
        .filter_map(|item| Some((item.id.clone(), bought.remove(&item.id)?.to_string())))
        .collect();
    Ok(StoreSearch { items, bought })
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
    use uroboros_shared::{ShelfKind, StoreItem};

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
    fn a_game_is_on_one_shelf_only() {
        let shelf = |kind, ids: &[&str]| StoreShelf {
            kind,
            items: (ids.iter())
                .map(|id| StoreItem {
                    store: Store::Steam,
                    id: id.to_string(),
                    name: String::new(),
                    image_url: None,
                    image_explicit: false,
                    offer: None,
                    is_free: false,
                    upcoming: None,
                    url: String::new(),
                })
                .collect(),
        };
        let mut shelves = [
            shelf(ShelfKind::TopSellers, &["1", "2", "3"]),
            shelf(ShelfKind::Deals, &["1", "4", "5", "6", "7", "8"]),
            shelf(ShelfKind::Hot, &["2", "4"]),
            shelf(ShelfKind::NewReleases, &["3", "5", "9", "10"]),
            shelf(ShelfKind::Upcoming, &["11"]),
        ];
        without_repeats(&mut shelves);
        let ids: Vec<Vec<&str>> = (shelves.iter())
            .map(|shelf| shelf.items.iter().map(|item| item.id.as_str()).collect())
            .collect();
        let expected: [&[&str]; 5] = [
            &["1", "2", "3"],
            &["4", "6", "7", "8"],
            &[],
            &["5", "9", "10"],
            &["11"],
        ];
        assert_eq!(ids, expected, "the order of the page is kept");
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
