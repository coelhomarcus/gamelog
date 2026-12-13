use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

use chrono::{DateTime, NaiveDate};
use futures_util::future::join_all;
use gamelog_shared::{
    AccountList, Achievement, Friend, FriendGame, FriendOwner, Platform, PlatformGame, Presence,
    Provider, Reviews, Screenshot, SearchResult, Showcase, StorePrice, TrendingGame,
};
use reqwest::{Client, StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::Mutex;

use super::{AccountGames, Profile, fetch_json};
use crate::{
    config::SteamCredentials,
    error::{Error, Result},
};

const NAME: &str = "Steam";
/// What the user reads is in Portuguese, as Steam calls it.
const STORE_LANGUAGE: &str = "brazilian";
const SHOWN_TAGS: usize = 8;
/// People rarely make friends, and what they are doing is asked apart.
const FRIEND_LIST_LIFETIME: Duration = Duration::from_secs(60 * 60);
/// Ids per request for player summaries, the most Steam takes.
const PLAYERS_CHUNK: usize = 100;
/// How errors of the family library are signed, apart from the rest of Steam.
const FAMILY: &str = "Steam family";
const ASSET_BASE: &str = "https://shared.akamai.steamstatic.com/store_item_assets";
/// Ids per store request. They travel in the URL, which must stay short.
const DETAILS_CHUNK: usize = 50;
/// Ids per price request. The store answers for this many at once.
const PRICE_CHUNK: usize = 100;
/// Prices change with sales, which start and end on the hour at the earliest.
const PRICE_LIFETIME: Duration = Duration::from_secs(60 * 60);

/// Store search and app details are public; only the account needs credentials.
pub struct Steam {
    http: Client,
    store: String,
    api: String,
    credentials: Option<SteamCredentials>,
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
}

/// Minutes played by Steam app.
type Library = HashMap<i64, i64>;

/// The games a friend played in the last two weeks.
type Recent = Vec<RecentGame>;
/// The name of a game, and the friends who played it with their minutes.
type Played = (String, Vec<(String, i64)>);

/// Two weeks of play change by the hour at most.
const RECENT_LIFETIME: Duration = Duration::from_secs(60 * 60);
/// Games shown as played by the friends.
const MAX_TRENDING: usize = 20;

#[derive(Debug, Clone, Deserialize)]
struct RecentGame {
    appid: i64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    playtime_2weeks: i64,
}

#[derive(Deserialize)]
struct RecentGames {
    /// Absent when the profile hides its games, and when nothing was played.
    games: Option<Recent>,
}

/// Libraries grow slowly, and reading every friend's costs a request each.
const LIBRARY_LIFETIME: Duration = Duration::from_secs(6 * 60 * 60);
/// Requests for the libraries of friends at once. Steam limits a key to some per second.
const LIBRARY_REQUESTS: usize = 6;

#[derive(Deserialize)]
struct StoreSearch {
    #[serde(default)]
    items: Vec<StoreSearchItem>,
}

#[derive(Deserialize)]
struct StoreSearchItem {
    id: i64,
}

#[derive(Deserialize)]
struct Envelope<T> {
    response: T,
}

#[derive(Deserialize)]
struct StoreItems {
    #[serde(default)]
    store_items: Vec<StoreItem>,
}

#[derive(Deserialize)]
struct StoreItem {
    appid: Option<i64>,
    name: Option<String>,
    basic_info: Option<BasicInfo>,
    assets: Option<Assets>,
    release: Option<Release>,
    screenshots: Option<Screenshots>,
    reviews: Option<ReviewSummaries>,
    #[serde(default)]
    tags: Vec<TagWeight>,
}

#[derive(Deserialize)]
struct Screenshots {
    #[serde(default)]
    all_ages_screenshots: Vec<StoreScreenshot>,
    #[serde(default)]
    mature_content_screenshots: Vec<StoreScreenshot>,
}

#[derive(Deserialize)]
struct StoreScreenshot {
    filename: String,
    /// Its place among all of them, mature ones included.
    #[serde(default)]
    ordinal: i64,
}

#[derive(Deserialize)]
struct ReviewSummaries {
    summary_filtered: Option<ReviewSummary>,
}

#[derive(Deserialize)]
struct ReviewSummary {
    #[serde(default)]
    review_count: u32,
    #[serde(default)]
    percent_positive: u8,
    review_score_label: Option<String>,
}

#[derive(Deserialize)]
struct TagWeight {
    tagid: i64,
}

#[derive(Deserialize)]
struct TagList {
    #[serde(default)]
    tags: Vec<Tag>,
}

#[derive(Deserialize)]
struct Tag {
    tagid: i64,
    name: String,
}

#[derive(Deserialize)]
struct BasicInfo {
    short_description: Option<String>,
    #[serde(default)]
    developers: Vec<Company>,
    #[serde(default)]
    publishers: Vec<Company>,
}

#[derive(Deserialize)]
struct Company {
    name: String,
}

#[derive(Deserialize)]
struct Assets {
    asset_url_format: Option<String>,
    header: Option<String>,
    library_capsule: Option<String>,
    library_capsule_2x: Option<String>,
    library_hero: Option<String>,
}

#[derive(Deserialize)]
struct Release {
    steam_release_date: Option<i64>,
    /// Set (non-zero) when the game came out elsewhere before Steam.
    original_release_date: Option<i64>,
    #[serde(default)]
    is_coming_soon: bool,
    /// How much of `steam_release_date` the store shows for a game not out yet: `date_full`,
    /// `date_month`, `date_quarter`, `date_year`, or `text_comingsoon` and `text_tba` when the
    /// date means nothing yet.
    coming_soon_display: Option<String>,
}

#[derive(Deserialize)]
struct AppDetails {
    #[serde(default)]
    success: bool,
    /// An object, or an empty array when the filtered fields are all missing.
    #[serde(default)]
    data: Value,
}

#[derive(Deserialize)]
struct PriceOverview {
    currency: String,
    initial: i64,
    #[serde(rename = "final")]
    current: i64,
    #[serde(default)]
    discount_percent: u8,
    /// Empty when there is no discount.
    #[serde(default)]
    initial_formatted: String,
    final_formatted: String,
}

impl PriceOverview {
    fn into_price(self, steam_app_id: i64) -> StorePrice {
        let initial_formatted = if self.initial_formatted.is_empty() {
            self.final_formatted.clone()
        } else {
            self.initial_formatted
        };
        StorePrice {
            steam_app_id,
            currency: self.currency,
            initial: self.initial,
            current: self.current,
            discount_percent: self.discount_percent,
            initial_formatted,
            current_formatted: self.final_formatted,
        }
    }
}

#[derive(Deserialize)]
struct OwnedGames {
    /// Absent when the profile hides its game details.
    games: Option<Vec<OwnedGame>>,
}

#[derive(Deserialize)]
struct OwnedGame {
    appid: i64,
    /// Only with `include_appinfo`.
    #[serde(default)]
    name: String,
    #[serde(default)]
    playtime_forever: i64,
    #[serde(default)]
    rtime_last_played: i64,
}

#[derive(Deserialize)]
struct Wishlist {
    /// Absent when the wishlist is empty or private; Steam does not say which.
    #[serde(default)]
    items: Vec<WishlistItem>,
}

#[derive(Deserialize)]
struct WishlistItem {
    appid: i64,
    #[serde(default)]
    date_added: i64,
}

impl Steam {
    pub fn new(
        http: Client,
        store: String,
        api: String,
        credentials: Option<SteamCredentials>,
        country: String,
    ) -> Self {
        Self {
            http,
            store,
            api,
            credentials,
            country,
            prices: Mutex::new(HashMap::new()),
            tags: Mutex::new(HashMap::new()),
            friends: Mutex::new(None),
            libraries: Mutex::new(HashMap::new()),
            recent: Mutex::new(HashMap::new()),
        }
    }

    pub fn is_configured(&self) -> bool {
        self.credentials.is_some()
    }

    pub async fn search(&self, query: &str) -> Result<Vec<SearchResult>> {
        let found: StoreSearch = fetch_json(
            NAME,
            self.http
                .get(format!("{}/storesearch/", self.store))
                .query(&[("term", query), ("l", "english"), ("cc", "US")]),
        )
        .await?;
        let ids: Vec<i64> = found.items.into_iter().map(|item| item.id).collect();
        self.details(&ids).await
    }

    /// Details in the order of `app_ids`. Apps the store no longer lists are left out.
    pub async fn details(&self, app_ids: &[i64]) -> Result<Vec<SearchResult>> {
        let items = self.store_items(app_ids).await?;
        let mut by_id: HashMap<i64, SearchResult> = items
            .into_iter()
            .filter_map(|item| Some((item.appid?, item.into_result()?)))
            .collect();
        Ok(app_ids.iter().filter_map(|id| by_id.remove(id)).collect())
    }

    /// Newer games keep their art under a hashed path, so the plain address is a 404 for them.
    /// The store says where each one is. A game the store does not answer for keeps the plain
    /// address, which is right for most older games.
    async fn use_store_headers(&self, games: &mut [PlatformGame]) {
        let ids: Vec<i64> = games
            .iter()
            .filter(|game| game.list != AccountList::Wishlist)
            .filter_map(|game| game.external_id.parse().ok())
            .collect();
        let mut headers: HashMap<String, String> = HashMap::new();
        for chunk in ids.chunks(DETAILS_CHUNK) {
            let Ok(items) = self.store_items(chunk).await else {
                continue;
            };
            headers.extend(items.into_iter().filter_map(|item| {
                let header = item.assets.as_ref().and_then(|a| a.header.as_ref());
                Some((item.appid?.to_string(), item.asset(header)?))
            }));
        }
        for game in games {
            if let Some(url) = headers.remove(&game.external_id) {
                game.image_url = Some(url);
            }
        }
    }

    async fn store_items(&self, app_ids: &[i64]) -> Result<Vec<StoreItem>> {
        if app_ids.is_empty() {
            return Ok(vec![]);
        }
        self.browse(json!({
            "ids": app_ids.iter().map(|id| json!({ "appid": id })).collect::<Vec<_>>(),
            "context": { "language": "english", "country_code": "US" },
            "data_request": {
                "include_assets": true,
                "include_release": true,
                "include_basic_info": true,
            },
        }))
        .await
    }

    async fn browse(&self, input: Value) -> Result<Vec<StoreItem>> {
        let reply: Envelope<StoreItems> = fetch_json(
            NAME,
            self.http
                .get(format!("{}/IStoreBrowseService/GetItems/v1", self.api))
                .query(&[("input_json", input.to_string())]),
        )
        .await?;
        Ok(reply.response.store_items)
    }

    /// The page of an app, in Portuguese where the store has it. `None` when it is not listed.
    pub async fn showcase(&self, app_id: i64) -> Result<Option<Showcase>> {
        let items = self
            .browse(json!({
                "ids": [{ "appid": app_id }],
                "context": {
                    "language": STORE_LANGUAGE,
                    "country_code": self.country.to_uppercase(),
                },
                "data_request": {
                    "include_release": true,
                    "include_basic_info": true,
                    "include_screenshots": true,
                    "include_reviews": true,
                    "include_tag_count": SHOWN_TAGS,
                },
            }))
            .await?;
        let Some(item) = items.into_iter().find(|item| item.name.is_some()) else {
            return Ok(None);
        };
        let tags = self.tag_names(&item.tags).await;
        Ok(Some(item.into_showcase(tags)))
    }

    /// A page without tags is better than no page, so a failure only leaves them out.
    async fn tag_names(&self, tags: &[TagWeight]) -> Vec<String> {
        if tags.is_empty() {
            return vec![];
        }
        let mut names = self.tags.lock().await;
        if names.is_empty() {
            let reply: Result<Envelope<TagList>> = fetch_json(
                NAME,
                self.http
                    .get(format!("{}/IStoreService/GetTagList/v1/", self.api))
                    .query(&[("language", STORE_LANGUAGE)]),
            )
            .await;
            match reply {
                Ok(reply) => {
                    let tags = reply.response.tags.into_iter();
                    names.extend(tags.map(|tag| (tag.tagid, tag.name)));
                }
                Err(error) => tracing::warn!(%error, "could not read the names of the Steam tags"),
            }
        }
        let known = tags.iter().filter_map(|tag| names.get(&tag.tagid));
        known.cloned().collect()
    }

    /// Current prices in the store of `STEAM_COUNTRY`. Free games, and games the store does not
    /// sell, are left out. Answers are kept for a while, since the store limits how often it
    /// may be asked. A part of the list the store refuses only goes without prices.
    pub async fn prices(&self, app_ids: &[i64]) -> Result<Vec<StorePrice>> {
        let missing: Vec<i64> = {
            let mut cached = self.prices.lock().await;
            cached.retain(|_, (fetched, _)| fetched.elapsed() < PRICE_LIFETIME);
            let mut seen = HashSet::new();
            app_ids
                .iter()
                .copied()
                .filter(|id| !cached.contains_key(id) && seen.insert(*id))
                .collect()
        };
        // The cache is not held while the store answers, which for a long wishlist takes a
        // while: the price of a single game asked meanwhile would wait for all of it.
        let mut failure = None;
        let mut answered = false;
        for chunk in missing.chunks(PRICE_CHUNK) {
            match self.price_chunk(chunk).await {
                Ok(found) => {
                    answered = true;
                    let now = Instant::now();
                    let mut cached = self.prices.lock().await;
                    cached.extend(found.into_iter().map(|(id, price)| (id, (now, price))));
                }
                Err(error) => {
                    tracing::warn!(%error, ids = chunk.len(), "Steam prices not read");
                    failure = Some(error);
                }
            }
        }
        let cached = self.prices.lock().await;
        let found: Vec<StorePrice> = app_ids
            .iter()
            .filter_map(|id| cached.get(id).and_then(|(_, price)| price.clone()))
            .collect();
        // With no answer at all, an empty list would claim that nothing has a price.
        match failure {
            Some(error) if !answered && found.is_empty() => Err(error),
            _ => Ok(found),
        }
    }

    /// The prices of up to [`PRICE_CHUNK`] apps, `None` for those the store does not sell.
    async fn price_chunk(&self, chunk: &[i64]) -> Result<Vec<(i64, Option<StorePrice>)>> {
        let ids: Vec<String> = chunk.iter().map(i64::to_string).collect();
        let reply: HashMap<String, AppDetails> = fetch_json(
            NAME,
            self.http.get(format!("{}/appdetails", self.store)).query(&[
                ("appids", ids.join(",").as_str()),
                ("cc", self.country.as_str()),
                ("filters", "price_overview"),
            ]),
        )
        .await?;
        Ok(chunk
            .iter()
            .map(|id| {
                let price = reply
                    .get(&id.to_string())
                    .filter(|details| details.success)
                    .and_then(|details| details.data.get("price_overview"))
                    .and_then(|overview| serde_json::from_value(overview.clone()).ok())
                    .map(|overview: PriceOverview| overview.into_price(*id));
                (*id, price)
            })
            .collect())
    }

    /// Owned games, the games the Steam family lends, then the wishlist. The family part may fail
    /// on its own.
    pub async fn account_games(&self) -> Result<AccountGames> {
        let credentials = self
            .credentials
            .as_ref()
            .ok_or(Error::NotConfigured(NAME))?;
        // Steam only answers "Bad Request" to a profile name or address.
        let is_id = |c: char| c.is_ascii_digit();
        if credentials.steam_id.len() != 17 || !credentials.steam_id.chars().all(is_id) {
            return Err(Error::upstream(
                NAME,
                "STEAM_ID must be the 17-digit SteamID64",
            ));
        }
        let mut games = self.owned_games(credentials, false).await?;
        let mut known: HashSet<String> =
            games.iter().map(|game| game.external_id.clone()).collect();
        // Asked with the family licences, Steam adds the games the family lends. What the plain
        // list does not have is lent. The family service itself needs a login session, which a
        // server cannot keep; this needs only the API key.
        let family_error = match self.owned_games(credentials, true).await {
            Ok(all) => {
                games.extend(
                    all.into_iter()
                        .filter(|game| known.insert(game.external_id.clone()))
                        .map(|game| PlatformGame {
                            shared: true,
                            ..game
                        }),
                );
                None
            }
            Err(error) => Some(error.to_string()),
        };
        // A game the user owns or plays already is not also wished for.
        let (wishlist, unread_wishes) = self.wishlist(credentials).await?;
        games.extend(
            wishlist
                .into_iter()
                .filter(|game| !known.contains(&game.external_id)),
        );
        self.use_store_headers(&mut games).await;
        Ok(AccountGames {
            games,
            unread_wishes,
            wishlist_error: None,
            family_error,
        })
    }

    /// The games of the wishlist, and the ids of the ones the store says nothing about.
    async fn wishlist(
        &self,
        credentials: &SteamCredentials,
    ) -> Result<(Vec<PlatformGame>, Vec<String>)> {
        let reply: Envelope<Wishlist> = fetch_json(
            NAME,
            self.http
                .get(format!("{}/IWishlistService/GetWishlist/v1/", self.api))
                .query(&[("steamid", credentials.steam_id.as_str())]),
        )
        .await?;
        let added: HashMap<i64, i64> = reply
            .response
            .items
            .iter()
            .map(|item| (item.appid, item.date_added))
            .collect();
        let ids: Vec<i64> = added.keys().copied().collect();
        // The wishlist has only ids. Names and images come from the store, which leaves out
        // games it no longer lists.
        let mut items = Vec::new();
        for chunk in ids.chunks(DETAILS_CHUNK) {
            items.extend(self.store_items(chunk).await?);
        }
        let games: Vec<PlatformGame> = items
            .into_iter()
            .filter_map(|item| {
                let id = item.appid?;
                let header = item.assets.as_ref().and_then(|a| a.header.as_ref());
                Some(PlatformGame {
                    list: AccountList::Wishlist,
                    image_url: item.asset(header),
                    release: item.release(),
                    added_at: added
                        .get(&id)
                        .filter(|seconds| **seconds > 0)
                        .and_then(|seconds| DateTime::from_timestamp(*seconds, 0)),
                    system: Some("PC".into()),
                    ..PlatformGame::new(Platform::Steam, id.to_string(), item.name.clone()?)
                })
            })
            .collect();
        let read: HashSet<&str> = games.iter().map(|game| game.external_id.as_str()).collect();
        let unread = ids
            .iter()
            .map(i64::to_string)
            .filter(|id| !read.contains(id.as_str()))
            .collect();
        Ok((games, unread))
    }

    /// The games of the account. With `family`, also the ones the Steam family lends.
    async fn owned_games(
        &self,
        credentials: &SteamCredentials,
        family: bool,
    ) -> Result<Vec<PlatformGame>> {
        let source = if family { FAMILY } else { NAME };
        let reply: Envelope<OwnedGames> = fetch_json(
            source,
            self.http
                .get(format!("{}/IPlayerService/GetOwnedGames/v1/", self.api))
                .query(&[("include_family_licenses", if family { "1" } else { "0" })])
                .query(&[
                    ("key", credentials.api_key.as_str()),
                    ("steamid", credentials.steam_id.as_str()),
                    ("include_appinfo", "1"),
                    ("include_played_free_games", "1"),
                    // Free licences the user claimed, even if never played.
                    ("include_free_sub", "1"),
                    // Steam skips "unvetted" apps by default, which leaves out some new releases
                    // and games whose store setup is unusual, though the user owns them.
                    ("skip_unvetted_apps", "0"),
                ]),
        )
        .await?;
        let games = reply.response.games.ok_or_else(|| {
            Error::upstream(
                NAME,
                "no games returned; set \"Game details\" to public in the Steam privacy settings",
            )
        })?;
        Ok(games
            .into_iter()
            .map(|game| PlatformGame {
                image_url: Some(format!("{ASSET_BASE}/steam/apps/{}/header.jpg", game.appid)),
                playtime_minutes: game.playtime_forever,
                last_played_at: (game.rtime_last_played > 0)
                    .then(|| DateTime::from_timestamp(game.rtime_last_played, 0))
                    .flatten(),
                system: Some("PC".into()),
                ..PlatformGame::new(Platform::Steam, game.appid.to_string(), game.name)
            })
            .collect())
    }
}

impl StoreItem {
    fn asset(&self, file: Option<&String>) -> Option<String> {
        let format = self.assets.as_ref()?.asset_url_format.as_ref()?;
        Some(format!(
            "{ASSET_BASE}/{}",
            format.replace("${FILENAME}", file?)
        ))
    }

    fn release_date(&self) -> Option<NaiveDate> {
        let release = self.release.as_ref()?;
        let seconds = release
            .original_release_date
            .filter(|seconds| *seconds > 0)
            .or(release.steam_release_date)?;
        DateTime::from_timestamp(seconds, 0).map(|date| date.date_naive())
    }

    /// When the game comes out, no more precise than the store shows it. A game not out yet keeps
    /// only the part of its date the store displays; one shown as "coming soon" has none.
    fn release(&self) -> Option<gamelog_shared::Release> {
        use gamelog_shared::{DatePrecision, Release};
        let release = self.release.as_ref()?;
        if !release.is_coming_soon {
            return self.release_date().map(Release::on);
        }
        let precision = match release.coming_soon_display.as_deref() {
            Some("date_full") | None => DatePrecision::Day,
            Some("date_month") => DatePrecision::Month,
            Some("date_quarter") => DatePrecision::Quarter,
            Some("date_year") => DatePrecision::Year,
            Some(_) => return Some(Release::coming()),
        };
        let date = release
            .steam_release_date
            .filter(|seconds| *seconds > 0)
            .and_then(|seconds| DateTime::from_timestamp(seconds, 0));
        Some(match date {
            Some(date) => Release::within(date.date_naive(), precision),
            None => Release::coming(),
        })
    }

    fn into_showcase(self, tags: Vec<String>) -> Showcase {
        let release_date = self.release_date();
        let names = |companies: Vec<Company>| companies.into_iter().map(|c| c.name).collect();
        let (summary, developers, publishers) = match self.basic_info {
            Some(info) => (
                info.short_description.filter(|text| !text.is_empty()),
                names(info.developers),
                names(info.publishers),
            ),
            None => Default::default(),
        };
        let mut screenshots: Vec<(i64, Screenshot)> = Vec::new();
        if let Some(found) = self.screenshots {
            for (explicit, list) in [
                (false, found.all_ages_screenshots),
                (true, found.mature_content_screenshots),
            ] {
                screenshots.extend(list.into_iter().map(|shot| {
                    let url = format!("{ASSET_BASE}/{}", shot.filename);
                    let thumb_url = url.replacen(".jpg", ".600x338.jpg", 1);
                    let shown = Screenshot {
                        url,
                        thumb_url,
                        explicit,
                    };
                    (shot.ordinal, shown)
                }));
            }
        }
        screenshots.sort_by_key(|(ordinal, _)| *ordinal);
        Showcase {
            summary,
            release_date,
            developers,
            publishers,
            tags,
            reviews: self
                .reviews
                .and_then(|reviews| reviews.summary_filtered)
                .filter(|summary| summary.review_count > 0)
                .and_then(|summary| {
                    Some(Reviews {
                        label: summary.review_score_label?,
                        percent_positive: summary.percent_positive,
                        count: summary.review_count,
                    })
                }),
            screenshots: screenshots.into_iter().map(|(_, shot)| shot).collect(),
        }
    }

    fn into_result(self) -> Option<SearchResult> {
        let cover = self
            .assets
            .as_ref()
            .and_then(|a| a.library_capsule_2x.as_ref().or(a.library_capsule.as_ref()));
        let hero = self.assets.as_ref().and_then(|a| a.library_hero.as_ref());
        let release_date = self.release_date();
        Some(SearchResult {
            provider: Provider::Steam,
            external_id: self.appid?.to_string(),
            alternative_titles: vec![],
            cover_url: self.asset(cover),
            cover_explicit: false,
            hero_url: self.asset(hero),
            release_date,
            title: self.name.clone()?,
            summary: self
                .basic_info
                .as_ref()
                .and_then(|info| info.short_description.clone()),
            developer: self
                .basic_info
                .as_ref()
                .and_then(|info| info.developers.first())
                .map(|company| company.name.clone()),
            genres: vec![],
            platforms: vec!["PC".into()],
        })
    }
}

#[derive(Deserialize)]
struct SchemaReply {
    #[serde(default)]
    game: Schema,
}

#[derive(Default, Deserialize)]
struct Schema {
    #[serde(rename = "availableGameStats", default)]
    stats: SchemaStats,
}

#[derive(Default, Deserialize)]
struct SchemaStats {
    #[serde(default)]
    achievements: Vec<SchemaAchievement>,
}

#[derive(Deserialize)]
struct SchemaAchievement {
    name: String,
    #[serde(rename = "displayName")]
    display_name: Option<String>,
    description: Option<String>,
    icon: Option<String>,
    icongray: Option<String>,
    #[serde(default)]
    hidden: u8,
}

#[derive(Deserialize)]
struct PlayerReply {
    playerstats: PlayerStats,
}

#[derive(Deserialize)]
struct PlayerStats {
    #[serde(default)]
    achievements: Vec<PlayerAchievement>,
}

#[derive(Deserialize)]
struct PlayerAchievement {
    apiname: String,
    achieved: u8,
    #[serde(default)]
    unlocktime: i64,
}

#[derive(Deserialize)]
struct GlobalReply {
    achievementpercentages: GlobalPercentages,
}

#[derive(Deserialize)]
struct GlobalPercentages {
    #[serde(default)]
    achievements: Vec<GlobalAchievement>,
}

#[derive(Deserialize)]
struct GlobalAchievement {
    name: String,
    /// A number in older replies and a string in newer ones.
    percent: serde_json::Value,
}

impl Steam {
    /// The achievements of an app, with what the user unlocked. Empty when it has none.
    pub async fn achievements(&self, app_id: i64) -> Result<Vec<Achievement>> {
        let credentials = self
            .credentials
            .as_ref()
            .ok_or(Error::NotConfigured(NAME))?;
        let app = app_id.to_string();
        let schema: SchemaReply = fetch_json(
            NAME,
            self.http
                .get(format!("{}/ISteamUserStats/GetSchemaForGame/v2/", self.api))
                .query(&[
                    ("key", credentials.api_key.as_str()),
                    ("appid", app.as_str()),
                    ("l", "brazilian"),
                ]),
        )
        .await?;
        let schema = schema.game.stats.achievements;
        if schema.is_empty() {
            return Ok(vec![]);
        }
        let response = self
            .http
            .get(format!(
                "{}/ISteamUserStats/GetPlayerAchievements/v1/",
                self.api
            ))
            .query(&[
                ("key", credentials.api_key.as_str()),
                ("steamid", credentials.steam_id.as_str()),
                ("appid", app.as_str()),
            ])
            .send()
            .await
            .map_err(|e| Error::http(NAME, e))?;
        let unlocked: HashMap<String, i64> = match response.status().as_u16() {
            // The user never played it, so nothing is unlocked.
            400 => HashMap::new(),
            403 => {
                return Err(Error::upstream(
                    NAME,
                    "achievements are private; set \"Game details\" to public",
                ));
            }
            status if !(200..300).contains(&status) => {
                return Err(Error::upstream(NAME, format!("HTTP {status}")));
            }
            _ => {
                let reply: PlayerReply = response.json().await.map_err(|e| Error::http(NAME, e))?;
                reply
                    .playerstats
                    .achievements
                    .into_iter()
                    .filter(|achievement| achievement.achieved == 1)
                    .map(|achievement| (achievement.apiname, achievement.unlocktime))
                    .collect()
            }
        };
        // Rarity is a bonus: without it the list is still right.
        let rarity: HashMap<String, f32> = fetch_json::<GlobalReply>(
            NAME,
            self.http
                .get(format!(
                    "{}/ISteamUserStats/GetGlobalAchievementPercentagesForApp/v2/",
                    self.api
                ))
                .query(&[("gameid", app.as_str())]),
        )
        .await
        .map(|reply| {
            reply
                .achievementpercentages
                .achievements
                .into_iter()
                .filter_map(|global| {
                    let percent = match &global.percent {
                        serde_json::Value::Number(value) => value.as_f64()? as f32,
                        serde_json::Value::String(value) => value.parse().ok()?,
                        _ => return None,
                    };
                    Some((global.name, percent))
                })
                .collect()
        })
        .unwrap_or_default();
        Ok(schema
            .into_iter()
            .map(|entry| {
                let time = unlocked.get(&entry.name).copied();
                let icon = if time.is_some() {
                    entry.icon
                } else {
                    entry.icongray.or(entry.icon)
                };
                Achievement {
                    name: entry.display_name.unwrap_or_else(|| entry.name.clone()),
                    description: entry.description.filter(|text| !text.trim().is_empty()),
                    icon_url: icon,
                    unlocked: time.is_some(),
                    unlocked_at: time
                        .filter(|seconds| *seconds > 0)
                        .and_then(|seconds| DateTime::from_timestamp(seconds, 0)),
                    hidden: entry.hidden == 1,
                    grade: None,
                    rarity: rarity.get(&entry.name).copied(),
                }
            })
            .collect())
    }
}

#[derive(Deserialize)]
struct PlayerSummaries {
    #[serde(default)]
    players: Vec<PlayerSummary>,
}

#[derive(Deserialize)]
struct PlayerSummary {
    #[serde(default)]
    steamid: String,
    personaname: String,
    avatarfull: Option<String>,
    #[serde(default)]
    personastate: u8,
    /// The name of the game being played. Absent when the player hides it.
    gameextrainfo: Option<String>,
    gameid: Option<String>,
    lastlogoff: Option<i64>,
}

#[derive(Deserialize)]
struct FriendListReply {
    friendslist: FriendList,
}

#[derive(Deserialize)]
struct FriendList {
    #[serde(default)]
    friends: Vec<FriendId>,
}

#[derive(Deserialize)]
struct FriendId {
    steamid: String,
}

impl From<PlayerSummary> for Friend {
    fn from(player: PlayerSummary) -> Self {
        let game = player.gameextrainfo.map(|name| FriendGame {
            name,
            // A program the player added by hand has an id far above those of the store.
            steam_app_id: player
                .gameid
                .and_then(|id| id.parse::<u32>().ok())
                .map(i64::from),
        });
        Self {
            id: player.steamid,
            name: player.personaname,
            avatar_url: player.avatarfull,
            presence: match player.personastate {
                0 if game.is_none() => Presence::Offline,
                3 | 4 => Presence::Away,
                _ => Presence::Online,
            },
            game,
            system: None,
            last_seen: player
                .lastlogoff
                .filter(|seconds| *seconds > 0)
                .and_then(|seconds| DateTime::from_timestamp(seconds, 0)),
        }
    }
}

impl Steam {
    /// The persona name and avatar of `STEAM_ID`.
    pub async fn profile(&self) -> Result<Profile> {
        let credentials = self
            .credentials
            .as_ref()
            .ok_or(Error::NotConfigured(NAME))?;
        let players = self.players(credentials, &credentials.steam_id).await?;
        let player = players
            .into_iter()
            .next()
            .ok_or_else(|| Error::upstream(NAME, "no profile for STEAM_ID"))?;
        Ok(Profile {
            name: player.personaname,
            avatar_url: player.avatarfull,
        })
    }

    /// `ids` are separated by commas.
    async fn players(
        &self,
        credentials: &SteamCredentials,
        ids: &str,
    ) -> Result<Vec<PlayerSummary>> {
        let reply: Envelope<PlayerSummaries> = fetch_json(
            NAME,
            self.http
                .get(format!("{}/ISteamUser/GetPlayerSummaries/v2/", self.api))
                .query(&[("key", credentials.api_key.as_str()), ("steamids", ids)]),
        )
        .await?;
        Ok(reply.response.players)
    }

    /// The friends of `STEAM_ID` and what they are doing, or `None` when the list is private.
    pub async fn friends(&self) -> Result<Option<Vec<Friend>>> {
        let credentials = self
            .credentials
            .as_ref()
            .ok_or(Error::NotConfigured(NAME))?;
        let Some(ids) = self.friend_ids(credentials).await? else {
            return Ok(None);
        };
        let mut friends = Vec::with_capacity(ids.len());
        for chunk in ids.chunks(PLAYERS_CHUNK) {
            let players = self.players(credentials, &chunk.join(",")).await?;
            friends.extend(players.into_iter().map(Friend::from));
        }
        Ok(Some(friends))
    }

    async fn friend_ids(&self, credentials: &SteamCredentials) -> Result<Option<Vec<String>>> {
        let mut cached = self.friends.lock().await;
        if let Some((fetched, ids)) = cached.as_ref()
            && fetched.elapsed() < FRIEND_LIST_LIFETIME
        {
            return Ok(Some(ids.clone()));
        }
        let response = self
            .http
            .get(format!("{}/ISteamUser/GetFriendList/v1/", self.api))
            .query(&[
                ("key", credentials.api_key.as_str()),
                ("steamid", credentials.steam_id.as_str()),
                ("relationship", "friend"),
            ])
            .send()
            .await
            .map_err(|e| Error::http(NAME, e))?;
        match response.status() {
            // A wrong key is 403. This is a list only its owner may see.
            StatusCode::UNAUTHORIZED => return Ok(None),
            status if !status.is_success() => {
                return Err(Error::upstream(NAME, format!("HTTP {status}")));
            }
            _ => {}
        }
        let reply: FriendListReply = response.json().await.map_err(|e| Error::http(NAME, e))?;
        let friends = reply.friendslist.friends.into_iter();
        let ids: Vec<String> = friends.map(|friend| friend.steamid).collect();
        *cached = Some((Instant::now(), ids.clone()));
        Ok(Some(ids))
    }
}

impl Steam {
    /// The friends who own `app_id`, the ones who played it most first. `None` when the friend list
    /// is private. Friends whose game details are private, or whose library could not be read, are
    /// left out without a word: Steam does not let anyone see those.
    pub async fn friends_owning(&self, app_id: i64) -> Result<Option<Vec<FriendOwner>>> {
        let credentials = self
            .credentials
            .as_ref()
            .ok_or(Error::NotConfigured(NAME))?;
        let Some(ids) = self.friend_ids(credentials).await? else {
            return Ok(None);
        };
        let libraries = self.libraries_of(credentials, &ids).await;
        // In the order of the friend list, so that the same friends make the same request.
        let owners: Vec<(String, i64)> = ids
            .into_iter()
            .filter_map(|id| {
                let minutes = *libraries.get(&id)?.as_ref()?.get(&app_id)?;
                Some((id, minutes))
            })
            .collect();
        let mut found = Vec::with_capacity(owners.len());
        let minutes: HashMap<&str, i64> = owners.iter().map(|(id, m)| (id.as_str(), *m)).collect();
        let ids: Vec<&str> = owners.iter().map(|(id, _)| id.as_str()).collect();
        for chunk in ids.chunks(PLAYERS_CHUNK) {
            for player in self.players(credentials, &chunk.join(",")).await? {
                let playtime_minutes = minutes.get(player.steamid.as_str()).copied().unwrap_or(0);
                found.push(FriendOwner {
                    id: player.steamid,
                    name: player.personaname,
                    avatar_url: player.avatarfull,
                    playtime_minutes,
                });
            }
        }
        found.sort_by(|a, b| {
            b.playtime_minutes
                .cmp(&a.playtime_minutes)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        Ok(Some(found))
    }

    /// The library of each of `ids`, from memory when it was read lately. A library that could not
    /// be read is not remembered, so that it is asked again next time.
    async fn libraries_of(
        &self,
        credentials: &SteamCredentials,
        ids: &[String],
    ) -> HashMap<String, Option<Library>> {
        // Held throughout, so that two pages opened together do not both read every library.
        let mut cached = self.libraries.lock().await;
        let missing: Vec<&String> = ids
            .iter()
            .filter(|id| {
                cached
                    .get(*id)
                    .is_none_or(|(since, _)| since.elapsed() >= LIBRARY_LIFETIME)
            })
            .collect();
        let mut read = Vec::with_capacity(missing.len());
        for chunk in missing.chunks(LIBRARY_REQUESTS) {
            let lookups = chunk.iter().map(|id| self.library_of(credentials, id));
            read.extend(chunk.iter().copied().cloned().zip(join_all(lookups).await));
        }
        for (id, library) in read {
            match library {
                Ok(library) => {
                    cached.insert(id, (Instant::now(), library));
                }
                Err(error) => tracing::debug!(%error, "could not read the library of a friend"),
            }
        }
        ids.iter()
            .filter_map(|id| Some((id.clone(), cached.get(id)?.1.clone())))
            .collect()
    }

    /// Minutes played by app, or `None` when the profile hides its games.
    async fn library_of(
        &self,
        credentials: &SteamCredentials,
        steam_id: &str,
    ) -> Result<Option<Library>> {
        let reply: Envelope<OwnedGames> = fetch_json(
            NAME,
            self.http
                .get(format!("{}/IPlayerService/GetOwnedGames/v1/", self.api))
                .query(&[
                    ("key", credentials.api_key.as_str()),
                    ("steamid", steam_id),
                    ("include_played_free_games", "1"),
                ]),
        )
        .await?;
        Ok(reply.response.games.map(|games| {
            games
                .into_iter()
                .map(|game| (game.appid, game.playtime_forever))
                .collect()
        }))
    }
}

impl Steam {
    /// The games the friends played most in the last two weeks: those more friends played first,
    /// then those played longer. Empty when the friend list is private. Friends whose profiles hide
    /// their games are left out.
    pub async fn trending(&self) -> Result<Vec<TrendingGame>> {
        let credentials = self
            .credentials
            .as_ref()
            .ok_or(Error::NotConfigured(NAME))?;
        let Some(ids) = self.friend_ids(credentials).await? else {
            return Ok(vec![]);
        };
        let recent = self.recent_of(credentials, &ids).await;
        // By app: its name and who played it for how long, in the order of the friend list.
        let mut games: HashMap<i64, Played> = HashMap::new();
        for id in &ids {
            let Some(Some(played)) = recent.get(id) else {
                continue;
            };
            for game in played.iter().filter(|game| game.playtime_2weeks > 0) {
                let entry = games
                    .entry(game.appid)
                    .or_insert_with(|| (game.name.clone(), Vec::new()));
                entry.1.push((id.clone(), game.playtime_2weeks));
            }
        }
        let mut ranked: Vec<(i64, Played)> = games.into_iter().collect();
        ranked.sort_by_key(|(app, (_, players))| {
            let minutes: i64 = players.iter().map(|(_, minutes)| minutes).sum();
            (
                std::cmp::Reverse(players.len()),
                std::cmp::Reverse(minutes),
                *app,
            )
        });
        ranked.truncate(MAX_TRENDING);

        let mut who: Vec<&str> = ranked
            .iter()
            .flat_map(|(_, (_, players))| players.iter().map(|(id, _)| id.as_str()))
            .collect();
        who.sort_unstable();
        who.dedup();
        let mut people: HashMap<String, PlayerSummary> = HashMap::new();
        for chunk in who.chunks(PLAYERS_CHUNK) {
            let players = self.players(credentials, &chunk.join(",")).await?;
            people.extend(players.into_iter().map(|p| (p.steamid.clone(), p)));
        }
        let apps: Vec<i64> = ranked.iter().map(|(app, _)| *app).collect();
        // The art is a bonus: without the store, the plain address is right for most games.
        let headers: HashMap<i64, String> = match self.store_items(&apps).await {
            Ok(items) => items
                .into_iter()
                .filter_map(|item| {
                    let header = item.assets.as_ref().and_then(|a| a.header.as_ref());
                    Some((item.appid?, item.asset(header)?))
                })
                .collect(),
            Err(_) => HashMap::new(),
        };
        Ok(ranked
            .into_iter()
            .map(|(app, (name, players))| {
                let mut players: Vec<FriendOwner> = players
                    .into_iter()
                    .filter_map(|(id, minutes)| {
                        let person = people.get(&id)?;
                        Some(FriendOwner {
                            id,
                            name: person.personaname.clone(),
                            avatar_url: person.avatarfull.clone(),
                            playtime_minutes: minutes,
                        })
                    })
                    .collect();
                players.sort_by_key(|player| std::cmp::Reverse(player.playtime_minutes));
                TrendingGame {
                    steam_app_id: app,
                    name,
                    image_url: Some(
                        headers
                            .get(&app)
                            .cloned()
                            .unwrap_or_else(|| format!("{ASSET_BASE}/steam/apps/{app}/header.jpg")),
                    ),
                    players,
                }
            })
            .collect())
    }

    /// What each of `ids` played lately, from memory when it was read in the last hour. What could
    /// not be read is not remembered, so that it is asked again next time.
    async fn recent_of(
        &self,
        credentials: &SteamCredentials,
        ids: &[String],
    ) -> HashMap<String, Option<Recent>> {
        let mut cached = self.recent.lock().await;
        let missing: Vec<&String> = ids
            .iter()
            .filter(|id| {
                cached
                    .get(*id)
                    .is_none_or(|(since, _)| since.elapsed() >= RECENT_LIFETIME)
            })
            .collect();
        for chunk in missing.chunks(LIBRARY_REQUESTS) {
            let lookups = chunk.iter().map(|id| self.recent_games(credentials, id));
            for (id, found) in chunk.iter().zip(join_all(lookups).await) {
                match found {
                    Ok(found) => {
                        cached.insert((*id).clone(), (Instant::now(), found));
                    }
                    Err(error) => tracing::debug!(%error, "could not read what a friend played"),
                }
            }
        }
        ids.iter()
            .filter_map(|id| Some((id.clone(), cached.get(id)?.1.clone())))
            .collect()
    }

    /// The games one player played in the last two weeks, or `None` when the profile hides them.
    /// A profile that played nothing says so the same way, which is the same for this purpose.
    async fn recent_games(
        &self,
        credentials: &SteamCredentials,
        steam_id: &str,
    ) -> Result<Option<Recent>> {
        let reply: Envelope<RecentGames> = fetch_json(
            NAME,
            self.http
                .get(format!(
                    "{}/IPlayerService/GetRecentlyPlayedGames/v1/",
                    self.api
                ))
                .query(&[
                    ("key", credentials.api_key.as_str()),
                    ("steamid", steam_id),
                    ("count", "0"),
                ]),
        )
        .await?;
        Ok(reply.response.games)
    }
}
