use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

use chrono::DateTime;
use gamelog_shared::{
    AccountList, Achievement, Platform, PlatformGame, Provider, SearchResult, StorePrice,
};
use reqwest::Client;
use serde::Deserialize;
use serde_json::json;
use tokio::sync::Mutex;

use super::{AccountGames, fetch_json};
use crate::{
    config::SteamCredentials,
    error::{Error, Result},
};

const NAME: &str = "Steam";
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
}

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
}

#[derive(Deserialize)]
struct BasicInfo {
    short_description: Option<String>,
    #[serde(default)]
    developers: Vec<Company>,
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
}

#[derive(Deserialize)]
struct FamilyGroup {
    /// A 64-bit id, sent as a string or as a number.
    family_groupid: Option<serde_json::Value>,
    #[serde(default)]
    is_not_member_of_any_group: bool,
}

#[derive(Deserialize)]
struct SharedLibrary {
    #[serde(default)]
    apps: Vec<SharedApp>,
}

#[derive(Deserialize)]
struct SharedApp {
    appid: i64,
    name: Option<String>,
    #[serde(default)]
    owner_steamids: Vec<serde_json::Value>,
    /// Zero when the game can be played; otherwise why the owner or Steam keeps it.
    exclude_reason: Option<i64>,
}

/// Steam sends 64-bit ids as strings or as numbers, depending on the service.
fn id_string(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(id) => Some(id.clone()),
        serde_json::Value::Number(id) => Some(id.to_string()),
        _ => None,
    }
}

#[derive(Deserialize)]
struct AppDetails {
    #[serde(default)]
    success: bool,
    /// An object, or an empty array when the filtered fields are all missing.
    #[serde(default)]
    data: serde_json::Value,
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
        let input = json!({
            "ids": app_ids.iter().map(|id| json!({ "appid": id })).collect::<Vec<_>>(),
            "context": { "language": "english", "country_code": "US" },
            "data_request": {
                "include_assets": true,
                "include_release": true,
                "include_basic_info": true,
            },
        });
        let reply: Envelope<StoreItems> = fetch_json(
            NAME,
            self.http
                .get(format!("{}/IStoreBrowseService/GetItems/v1", self.api))
                .query(&[("input_json", input.to_string())]),
        )
        .await?;
        Ok(reply.response.store_items)
    }

    /// Current prices in the store of `STEAM_COUNTRY`. Free games, and games the store does not
    /// sell, are left out. Answers are kept for a while, since the store limits how often it
    /// may be asked.
    pub async fn prices(&self, app_ids: &[i64]) -> Result<Vec<StorePrice>> {
        let mut cached = self.prices.lock().await;
        cached.retain(|_, (fetched, _)| fetched.elapsed() < PRICE_LIFETIME);
        let missing: Vec<i64> = app_ids
            .iter()
            .copied()
            .filter(|id| !cached.contains_key(id))
            .collect::<HashSet<_>>()
            .into_iter()
            .collect();
        for chunk in missing.chunks(PRICE_CHUNK) {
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
            let now = Instant::now();
            for id in chunk {
                let price = reply
                    .get(&id.to_string())
                    .filter(|details| details.success)
                    .and_then(|details| details.data.get("price_overview"))
                    .and_then(|overview| serde_json::from_value(overview.clone()).ok())
                    .map(|overview: PriceOverview| overview.into_price(*id));
                cached.insert(*id, (now, price));
            }
        }
        Ok(app_ids
            .iter()
            .filter_map(|id| cached.get(id).and_then(|(_, price)| price.clone()))
            .collect())
    }

    /// Owned games, the wishlist, then the games the Steam family lends, which come from an
    /// undocumented service and may fail on their own.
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
        let mut games = self.owned_games(credentials).await?;
        let wishlist = self.wishlist(credentials).await?;
        let mut known: HashSet<String> =
            games.iter().map(|game| game.external_id.clone()).collect();
        games.extend(
            wishlist
                .into_iter()
                .filter(|game| !known.contains(&game.external_id)),
        );
        let family_error = match self.family_games(credentials).await {
            Ok(lent) => {
                // A lent game the user also wishes for is played, not wished for.
                let lent: Vec<PlatformGame> = lent
                    .into_iter()
                    .filter(|game| known.insert(game.external_id.clone()))
                    .collect();
                games.extend(lent);
                None
            }
            Err(error) => Some(error.to_string()),
        };
        self.use_store_headers(&mut games).await;
        Ok(AccountGames {
            games,
            wishlist_error: None,
            family_error,
        })
    }

    /// Games other members of the family lend, leaving out the ones they keep to themselves.
    async fn family_games(&self, credentials: &SteamCredentials) -> Result<Vec<PlatformGame>> {
        let group: Envelope<FamilyGroup> = fetch_json(
            FAMILY,
            self.http
                .get(format!(
                    "{}/IFamilyGroupsService/GetFamilyGroupForUser/v1/",
                    self.api
                ))
                .query(&[
                    ("key", credentials.api_key.as_str()),
                    ("steamid", credentials.steam_id.as_str()),
                ]),
        )
        .await?;
        let Some(group_id) = group
            .response
            .family_groupid
            .as_ref()
            .and_then(id_string)
            .filter(|_| !group.response.is_not_member_of_any_group)
        else {
            return Ok(vec![]);
        };
        let library: Envelope<SharedLibrary> = fetch_json(
            FAMILY,
            self.http
                .get(format!(
                    "{}/IFamilyGroupsService/GetSharedLibraryApps/v1/",
                    self.api
                ))
                .query(&[
                    ("key", credentials.api_key.as_str()),
                    ("steamid", credentials.steam_id.as_str()),
                    ("family_groupid", group_id.as_str()),
                    ("include_own", "false"),
                    ("include_excluded", "false"),
                    ("include_free", "false"),
                    ("language", "english"),
                ]),
        )
        .await?;
        Ok(library
            .response
            .apps
            .into_iter()
            .filter(|app| app.exclude_reason.unwrap_or(0) == 0)
            .filter(|app| {
                !app.owner_steamids
                    .iter()
                    .filter_map(id_string)
                    .any(|owner| owner == credentials.steam_id)
            })
            .filter_map(|app| {
                let name = app.name.filter(|name| !name.trim().is_empty())?;
                Some(PlatformGame {
                    image_url: Some(format!("{ASSET_BASE}/steam/apps/{}/header.jpg", app.appid)),
                    system: Some("PC".into()),
                    shared: true,
                    ..PlatformGame::new(Platform::Steam, app.appid.to_string(), name)
                })
            })
            .collect())
    }

    async fn wishlist(&self, credentials: &SteamCredentials) -> Result<Vec<PlatformGame>> {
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
        Ok(items
            .into_iter()
            .filter_map(|item| {
                let id = item.appid?;
                let header = item.assets.as_ref().and_then(|a| a.header.as_ref());
                Some(PlatformGame {
                    list: AccountList::Wishlist,
                    image_url: item.asset(header),
                    added_at: added
                        .get(&id)
                        .filter(|seconds| **seconds > 0)
                        .and_then(|seconds| DateTime::from_timestamp(*seconds, 0)),
                    system: Some("PC".into()),
                    ..PlatformGame::new(Platform::Steam, id.to_string(), item.name.clone()?)
                })
            })
            .collect())
    }

    async fn owned_games(&self, credentials: &SteamCredentials) -> Result<Vec<PlatformGame>> {
        let reply: Envelope<OwnedGames> = fetch_json(
            NAME,
            self.http
                .get(format!("{}/IPlayerService/GetOwnedGames/v1/", self.api))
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

    fn into_result(self) -> Option<SearchResult> {
        let cover = self
            .assets
            .as_ref()
            .and_then(|a| a.library_capsule_2x.as_ref().or(a.library_capsule.as_ref()));
        let hero = self.assets.as_ref().and_then(|a| a.library_hero.as_ref());
        let release_date = self.release.as_ref().and_then(|release| {
            release
                .original_release_date
                .filter(|seconds| *seconds > 0)
                .or(release.steam_release_date)
        });
        Some(SearchResult {
            provider: Provider::Steam,
            external_id: self.appid?.to_string(),
            alternative_titles: vec![],
            cover_url: self.asset(cover),
            cover_explicit: false,
            hero_url: self.asset(hero),
            release_date: release_date
                .and_then(|seconds| DateTime::from_timestamp(seconds, 0))
                .map(|date| date.date_naive()),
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
