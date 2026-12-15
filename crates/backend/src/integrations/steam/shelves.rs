//! The page of the store: its deals, best sellers, releases and free games, as the site lists them.

use std::collections::{HashMap, HashSet};

use futures_util::future::join_all;
use serde::Deserialize;
use serde_json::json;
use uroboros_shared::{ShelfKind, Store, StoreItem, StoreShelf};

use super::{
    DETAILS_CHUNK, NAME, Steam,
    store::{self, STORE_LANGUAGE},
};
use crate::{
    error::Result,
    integrations::{fetch_json, shelves::gather},
};

/// Games asked of each list. More than are shown, for the user may have many of them.
const LISTED: &str = "50";

/// The lists of the site, by the filters of its search, in the order they are shown.
const SHELVES: [(ShelfKind, &[(&str, &str)]); 6] = [
    (ShelfKind::TopSellers, &[("filter", "topsellers")]),
    (
        ShelfKind::NewReleases,
        // By itself this list goes by sales, and opens with games of ten years ago.
        &[("filter", "popularnew"), ("sort_by", "Released_DESC")],
    ),
    (ShelfKind::Deals, &[("specials", "1")]),
    // Not `popularcomingsoon`: that one goes by date, whoever waits for the game.
    (ShelfKind::Upcoming, &[("filter", "popularwishlist")]),
    (ShelfKind::HighlyRated, &[("sort_by", "Reviews_DESC")]),
    (
        ShelfKind::Free,
        &[("maxprice", "free"), ("filter", "topsellers")],
    ),
];

#[derive(Deserialize)]
struct Listing {
    #[serde(default)]
    items: Vec<Listed>,
}

#[derive(Deserialize)]
struct Listed {
    /// The only place that says which app it is.
    #[serde(default)]
    logo: String,
}

impl Steam {
    /// The shelves of the store in `STEAM_COUNTRY`. Read again after a while, and public: they need
    /// no account.
    pub async fn shelves(&self) -> Result<Vec<StoreShelf>> {
        self.shelves.get_or_read(|| self.read_shelves()).await
    }

    /// Answers also whether nothing is missing.
    async fn read_shelves(&self) -> Result<(Vec<StoreShelf>, bool)> {
        let lists = join_all(SHELVES.map(|(_, filters)| self.listed(filters))).await;
        // A game is often in several lists, and is asked about once.
        let mut seen = HashSet::new();
        let apps: Vec<i64> = lists
            .iter()
            .flatten()
            .flatten()
            .copied()
            .filter(|app| seen.insert(*app))
            .collect();
        let chunks = apps.chunks(DETAILS_CHUNK).map(|chunk| self.sold(chunk));
        let mut items: HashMap<i64, StoreItem> = HashMap::new();
        let mut failure = None;
        for found in join_all(chunks).await {
            match found {
                Ok(found) => items.extend(found),
                Err(error) => {
                    tracing::warn!(%error, "part of the Steam store not read");
                    failure = Some(error);
                }
            }
        }
        // Without one game described, the lists are of no use.
        if let Some(error) = failure.take_if(|_| items.is_empty()) {
            return Err(error);
        }
        let shelves = SHELVES.into_iter().zip(lists).map(|((kind, _), apps)| {
            let apps = apps?;
            let items = apps.iter().filter_map(|app| items.get(app));
            Ok(StoreShelf {
                kind,
                items: items.filter(|item| belongs(kind, item)).cloned().collect(),
            })
        });
        let (shelves, is_whole) = gather(NAME, shelves)?;
        Ok((shelves, is_whole && failure.is_none()))
    }

    /// The apps of a list, in its order.
    async fn listed(&self, filters: &[(&str, &str)]) -> Result<Vec<i64>> {
        let listing: Listing = fetch_json(
            NAME,
            self.http
                .get(format!("{}/search/results/", self.site))
                .query(&[
                    ("json", "1"),
                    ("count", LISTED),
                    ("cc", self.country.as_str()),
                    ("l", STORE_LANGUAGE),
                    // Games only: no DLC, software or soundtracks.
                    ("category1", "998"),
                ])
                .query(filters),
        )
        .await?;
        Ok(listing
            .items
            .iter()
            .filter_map(|item| app_of(&item.logo))
            .collect())
    }

    /// What the store sells each app for, and its art.
    async fn sold(&self, apps: &[i64]) -> Result<Vec<(i64, StoreItem)>> {
        let items = self
            .browse(json!({
                "ids": apps.iter().map(|id| json!({ "appid": id })).collect::<Vec<_>>(),
                "context": {
                    "language": STORE_LANGUAGE,
                    "country_code": self.country.to_uppercase(),
                },
                "data_request": {
                    "include_assets": true,
                    "include_release": true,
                    "include_all_purchase_options": true,
                },
            }))
            .await?;
        Ok(items
            .into_iter()
            .filter(store::StoreItem::is_game)
            .filter_map(|item| Some((item.appid?, item.into_item()?)))
            .collect())
    }
}

/// Whether a game is what the name of the shelf says, whatever list of the site it came in.
fn belongs(kind: ShelfKind, item: &StoreItem) -> bool {
    match kind {
        // The site counts the free ones by what is bought inside them.
        ShelfKind::TopSellers => !item.is_free,
        // Wished as much after it is out.
        ShelfKind::Upcoming => item.upcoming.is_some(),
        _ => true,
    }
}

/// The app in the address of its art: `.../steam/apps/2208920/capsule_sm_120.jpg`. A bundle, which
/// the search lists too, has none.
fn app_of(logo: &str) -> Option<i64> {
    let (_, rest) = logo.split_once("/apps/")?;
    rest.split('/').next()?.parse().ok()
}

/// The page of an app on the site.
pub(super) fn page_of(app: i64) -> String {
    format!("https://store.steampowered.com/app/{app}")
}

impl store::StoreItem {
    fn into_item(self) -> Option<StoreItem> {
        let app = self.appid?;
        let upcoming = self.release().filter(|_| self.is_coming_soon());
        Some(StoreItem {
            store: Store::Steam,
            id: app.to_string(),
            name: self.name.clone().filter(|name| !name.is_empty())?,
            image_url: self.banner(),
            image_explicit: self.is_explicit(),
            offer: self.offer().filter(|_| !self.is_free),
            is_free: self.is_free,
            upcoming,
            url: page_of(app),
        })
    }
}

#[cfg(test)]
mod tests {
    use uroboros_shared::Store;

    use super::{SHELVES, app_of};

    #[test]
    fn answers_in_the_order_the_desktop_lays_out() {
        let kinds: Vec<_> = SHELVES.iter().map(|(kind, _)| *kind).collect();
        assert_eq!(kinds, Store::Steam.shelves());
    }

    #[test]
    fn reads_the_app_in_the_address_of_the_art() {
        let base = "https://shared.akamai.steamstatic.com/store_item_assets/steam";
        assert_eq!(
            app_of(&format!("{base}/apps/2208920/capsule_sm_120.jpg?t=1")),
            Some(2208920)
        );
        assert_eq!(
            app_of(&format!("{base}/apps/32/0a1b/capsule_sm_120.jpg")),
            Some(32)
        );
        assert_eq!(app_of(&format!("{base}/bundles/32470/header.jpg")), None);
        assert_eq!(app_of(""), None);
    }
}
