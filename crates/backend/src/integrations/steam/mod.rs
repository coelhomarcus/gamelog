use std::{collections::HashMap, time::Instant};

use reqwest::Client;
use serde::Deserialize;
use tokio::sync::Mutex;
use uroboros_shared::StorePrice;

use super::shelves::Shelves;
use crate::config::SteamCredentials;

mod account;
mod session;
mod shelves;
mod social;
mod store;

pub use self::session::steam_id_of;
use self::{session::Session, social::RecentGame};

const NAME: &str = "Steam";
const ASSET_BASE: &str = "https://shared.akamai.steamstatic.com/store_item_assets";
const ICON_BASE: &str = "https://cdn.akamai.steamstatic.com/steamcommunity/public/images/apps";
/// Ids per store request. They travel in the URL, which must stay short.
const DETAILS_CHUNK: usize = 50;

/// Store search and app details are public; only the account needs credentials.
pub struct Steam {
    http: Client,
    /// The API of the store.
    store: String,
    /// The site of the store, for the lists its API does not give.
    site: String,
    api: String,
    credentials: Option<SteamCredentials>,
    /// The QR sign-in, when the user made one.
    session: Option<Session>,
    /// Two letters, such as `br`. Prices come in the currency of that store.
    country: String,
    /// When each app was asked, and its price then.
    prices: Mutex<HashMap<i64, (Instant, Option<StorePrice>)>>,
    /// When the friend list was read, and the ids on it.
    friends: Mutex<Option<(Instant, Vec<String>)>>,
    /// Names of the tags players give to games. Empty until the first one is needed.
    tags: Mutex<HashMap<i64, String>>,
    /// The games of each friend, by Steam id: minutes played by app, or `None` when the profile
    /// hides them. Only ever in memory: nothing about friends is stored.
    libraries: Mutex<HashMap<String, (Instant, Option<Library>)>>,
    /// What each friend played in the last two weeks, by Steam id, or `None` when the profile hides
    /// it. Only in memory, like the libraries.
    recent: Mutex<HashMap<String, (Instant, Option<Recent>)>>,
    shelves: Shelves,
}

/// Minutes played by Steam app.
type Library = HashMap<i64, i64>;

/// The games a friend played in the last two weeks.
type Recent = Vec<RecentGame>;
/// The name of a game, and the friends who played it with their minutes.
type Played = (String, Vec<(String, i64)>);

impl Steam {
    pub fn new(
        http: Client,
        store: String,
        site: String,
        api: String,
        credentials: Option<SteamCredentials>,
        country: String,
    ) -> Self {
        Self {
            http,
            store,
            site,
            api,
            session: (credentials.as_ref())
                .and_then(|credentials| credentials.refresh_token.clone())
                .map(Session::new),
            credentials,
            country,
            prices: Mutex::new(HashMap::new()),
            tags: Mutex::new(HashMap::new()),
            friends: Mutex::new(None),
            libraries: Mutex::new(HashMap::new()),
            recent: Mutex::new(HashMap::new()),
            shelves: Shelves::default(),
        }
    }

    pub fn is_configured(&self) -> bool {
        self.credentials.is_some()
    }
}

#[derive(Deserialize)]
struct Envelope<T> {
    response: T,
}
