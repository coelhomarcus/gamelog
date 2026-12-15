//! Clients for third-party game services.

mod deepl;
mod hltb;
mod igdb;
mod jast;
mod playstation;
mod rawg;
mod shelves;
mod steam;
mod steamgriddb;
mod vndb;

use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

use reqwest::{Client, RequestBuilder, Response, StatusCode, redirect};
use serde::de::DeserializeOwned;
use tokio::sync::Mutex;
use uroboros_shared::{
    AccountFriends, AccountList, AccountProfile, AchievementReport, AchievementSet, Artwork,
    ArtworkGame, ArtworkKind, ArtworkSource, DownloadLink, FriendOwner, FriendsProblem,
    IntegrationStatus, NewsItem, PageArt, Platform, PlatformGame, Provider, SearchResult, Showcase,
    Store, StoreFile, StoreFileId, StoreItem, StorePrice, StoreShelf, TimeToBeat, TrendingGame,
};

use crate::{
    config::Credentials,
    error::{Error, Result},
};

pub use hltb::HltbGame;
pub use igdb::{Kind, Relations, Series};

/// A duration in whole seconds. Providers report a missing one as zero or less.
fn seconds<T: TryInto<u32>>(value: Option<T>) -> Option<u32> {
    value
        .and_then(|value| value.try_into().ok())
        .filter(|seconds| *seconds > 0)
}

/// Who an account is: its name and picture, as the provider shows them.
#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    pub name: String,
    pub avatar_url: Option<String>,
}

/// How long a full set of account profiles is kept.
const PROFILE_LIFETIME: Duration = Duration::from_secs(6 * 60 * 60);

/// How long what the friends are doing is kept. The app asks every minute.
const FRIENDS_LIFETIME: Duration = Duration::from_secs(50);
/// A private list or an expired sign-in does not fix itself in a minute.
const FRIENDS_RETRY: Duration = Duration::from_secs(5 * 60);

/// Base URLs, replaced by a mock server in tests.
#[derive(Clone)]
pub struct Endpoints {
    pub igdb: String,
    pub twitch: String,
    pub vndb: String,
    pub steam_store: String,
    /// The site itself, whose search gives the lists of the store.
    pub steam_site: String,
    /// The files of the store: covers, banners and logos.
    pub steam_files: String,
    pub steam_api: String,
    pub psn_auth: String,
    pub psn_api: String,
    /// Says which account the PlayStation sign-in belongs to.
    pub psn_account: String,
    pub psn_store: String,
    pub jast: String,
    pub steamgriddb: String,
    pub rawg: String,
    pub hltb: String,
    /// `None` lets the DeepL key pick between the free and the paid API.
    pub deepl: Option<String>,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            igdb: "https://api.igdb.com/v4".into(),
            twitch: "https://id.twitch.tv/oauth2".into(),
            vndb: "https://api.vndb.org/kana".into(),
            steam_store: "https://store.steampowered.com/api".into(),
            steam_site: "https://store.steampowered.com".into(),
            steam_files: steam::ASSET_BASE.into(),
            steam_api: "https://api.steampowered.com".into(),
            psn_auth: "https://ca.account.sony.com/api/authz/v3/oauth".into(),
            psn_api: "https://m.np.playstation.com/api".into(),
            psn_account: "https://dms.api.playstation.com/api".into(),
            psn_store: "https://web.np.playstation.com/api/graphql/v1".into(),
            jast: "https://app.jaststore.com/api/v2".into(),
            steamgriddb: "https://www.steamgriddb.com/api/v2".into(),
            rawg: "https://api.rawg.io/api".into(),
            hltb: "https://howlongtobeat.com".into(),
            deepl: None,
        }
    }
}

impl Endpoints {
    /// Points every provider at one server, under a path per provider.
    pub fn all_at(base: &str) -> Self {
        Self {
            igdb: format!("{base}/igdb"),
            twitch: format!("{base}/twitch"),
            vndb: format!("{base}/vndb"),
            steam_store: format!("{base}/steam_store"),
            steam_site: format!("{base}/steam_site"),
            steam_files: format!("{base}/steam_files"),
            steam_api: format!("{base}/steam_api"),
            psn_auth: format!("{base}/psn_auth"),
            psn_api: format!("{base}/psn_api"),
            psn_account: format!("{base}/psn_account"),
            psn_store: format!("{base}/psn_store"),
            jast: format!("{base}/jast"),
            steamgriddb: format!("{base}/steamgriddb"),
            rawg: format!("{base}/rawg"),
            hltb: format!("{base}/hltb"),
            deepl: Some(format!("{base}/deepl")),
        }
    }
}

/// What [`Integrations::page_art`] found, and whether everyone who could have it answered.
pub struct FoundArt {
    pub art: PageArt,
    pub is_whole: bool,
}

/// What a sync found.
pub struct AccountGames {
    pub games: Vec<PlatformGame>,
    /// Ids still on the wishlist whose details the store did not give.
    pub unread_wishes: Vec<String>,
    /// Set when only the wishlist failed, which is no reason to lose the rest.
    pub wishlist_error: Option<String>,
    /// Set when only the games lent by the Steam family failed.
    pub family_error: Option<String>,
}

impl From<Vec<PlatformGame>> for AccountGames {
    fn from(games: Vec<PlatformGame>) -> Self {
        Self {
            games,
            unread_wishes: vec![],
            wishlist_error: None,
            family_error: None,
        }
    }
}

/// A page about a game, by its id at the provider.
pub enum ShowcaseSource {
    Steam(i64),
    Vndb(String),
    Igdb(i64),
    /// By store id, as the wishlist gives it.
    Playstation(String),
    /// By the id of a game bought there.
    Jast(i64),
    /// By the code of a product, bought or not.
    JastProduct(String),
}

pub struct Integrations {
    igdb: igdb::Igdb,
    vndb: vndb::Vndb,
    steam: steam::Steam,
    playstation: playstation::PlayStation,
    jast: jast::Jast,
    steamgriddb: steamgriddb::SteamGridDb,
    rawg: rawg::Rawg,
    hltb: hltb::Hltb,
    deepl: deepl::DeepL,
    /// Profiles change rarely, and the PlayStation one costs a sign-in.
    profiles: Mutex<Option<(Instant, Vec<AccountProfile>)>>,
    friends: Mutex<HashMap<Platform, (Instant, AccountFriends)>>,
}

impl Integrations {
    pub fn new(credentials: Credentials, endpoints: Endpoints) -> Result<Self> {
        let builder = || {
            Client::builder()
                .timeout(Duration::from_secs(20))
                .user_agent(concat!("uroboros/", env!("CARGO_PKG_VERSION")))
        };
        let http = builder().build().map_err(|e| Error::http("HTTP", e))?;
        // The PSN sign-in answers with a redirect to an app URL that must be read, not followed.
        let no_redirect = builder()
            .redirect(redirect::Policy::none())
            .build()
            .map_err(|e| Error::http("HTTP", e))?;
        Ok(Self {
            igdb: igdb::Igdb::new(
                http.clone(),
                endpoints.igdb,
                endpoints.twitch,
                credentials.igdb,
            ),
            vndb: vndb::Vndb::new(http.clone(), endpoints.vndb, credentials.vndb),
            steam: steam::Steam::new(
                http.clone(),
                endpoints.steam_store,
                endpoints.steam_site,
                endpoints.steam_files,
                endpoints.steam_api,
                credentials.steam,
                credentials.steam_country.unwrap_or_else(|| "br".into()),
            ),
            playstation: playstation::PlayStation::new(
                no_redirect,
                endpoints.psn_auth,
                endpoints.psn_api,
                endpoints.psn_account,
                endpoints.psn_store,
                credentials.playstation,
            ),
            jast: jast::Jast::new(http.clone(), endpoints.jast, credentials.jast),
            steamgriddb: steamgriddb::SteamGridDb::new(
                http.clone(),
                endpoints.steamgriddb,
                credentials.steamgriddb_key,
            ),
            rawg: rawg::Rawg::new(http.clone(), endpoints.rawg, credentials.rawg_key),
            hltb: hltb::Hltb::new(http.clone(), endpoints.hltb),
            deepl: deepl::DeepL::new(http, endpoints.deepl, credentials.deepl_key),
            profiles: Mutex::new(None),
            friends: Mutex::default(),
        })
    }

    pub fn status(&self) -> IntegrationStatus {
        IntegrationStatus {
            igdb: self.igdb.is_configured(),
            vndb: self.vndb.has_account(),
            steam: self.steam.is_configured(),
            playstation: self.playstation.is_configured(),
            playstation_expired: self.playstation.is_refused(),
            jast: self.jast.is_configured(),
            steamgriddb: self.steamgriddb.is_configured(),
            rawg: self.rawg.is_configured(),
            deepl: self.deepl.is_configured(),
        }
    }

    /// Into Brazilian Portuguese.
    pub async fn translate(&self, text: &str) -> Result<String> {
        self.deepl.translate(text).await
    }

    pub async fn search(&self, provider: Provider, query: &str) -> Result<Vec<SearchResult>> {
        match provider {
            Provider::Igdb => self.igdb.search(query).await,
            Provider::Vndb => self.vndb.search(query).await,
            Provider::Steam => self.steam.search(query).await,
        }
    }

    /// Everything the account reports, wishlist included.
    pub async fn account_games(&self, platform: Platform) -> Result<AccountGames> {
        match platform {
            Platform::Steam => self.steam.account_games().await,
            Platform::Playstation => self.playstation.account_games().await,
            Platform::Vndb => self.vndb.account_games().await.map(AccountGames::from),
            Platform::Jast => self.jast.account_games().await.map(AccountGames::from),
        }
    }

    /// The files of a game bought on JAST Store that run on Windows.
    pub async fn jast_files(&self, game_id: i64) -> Result<Vec<StoreFile>> {
        self.jast.files(game_id).await
    }

    /// Where to download one of them from, for a while.
    pub async fn jast_link(&self, file: StoreFileId) -> Result<DownloadLink> {
        self.jast.link(file).await
    }

    /// Games of an image source that may be the one searched for.
    pub async fn artwork_games(
        &self,
        source: ArtworkSource,
        title: &str,
    ) -> Result<Vec<ArtworkGame>> {
        match source {
            ArtworkSource::Steamgriddb => self.steamgriddb.games(title).await,
            ArtworkSource::Rawg => self.rawg.games(title).await,
        }
    }

    /// Images of `game`, an id of `source`. Without one, of the first game found.
    pub async fn artwork(
        &self,
        source: ArtworkSource,
        kind: ArtworkKind,
        game: Option<i64>,
        title: &str,
        steam_app_id: Option<i64>,
    ) -> Result<Vec<Artwork>> {
        if source == ArtworkSource::Steamgriddb {
            return self
                .steamgriddb
                .artwork(kind, game, title, steam_app_id)
                .await;
        }
        let game = match game {
            Some(id) => Some(id),
            None => self.rawg.games(title).await?.first().map(|game| game.id),
        };
        match game {
            Some(id) => self.rawg.artwork(kind, id).await,
            None => Ok(vec![]),
        }
    }

    /// The icon of a game no store gives one to.
    pub async fn icon(&self, title: &str, steam_app_id: Option<i64>) -> Result<Option<String>> {
        self.steamgriddb.icon(title, steam_app_id).await
    }

    /// What to draw the top of the page of a game with: what Steam made for its own library, and from
    /// SteamGridDB what is missing.
    pub async fn page_art(&self, title: &str, steam_app_id: Option<i64>) -> FoundArt {
        let mut found = FoundArt {
            art: PageArt::default(),
            is_whole: true,
        };
        if let Some(app_id) = steam_app_id {
            match self.steam.library_art(app_id).await {
                Ok(art) => found.art = art,
                Err(error) => {
                    tracing::warn!(%error, app_id, "no library art from Steam");
                    found.is_whole = false;
                }
            }
        }
        if found.art.logo_url.is_some() && found.art.hero_url.is_some() {
            return found;
        }
        match self.steamgriddb.page_art(title, steam_app_id).await {
            Ok(art) => {
                found.art.logo_url = found.art.logo_url.or(art.logo_url);
                found.art.hero_url = found.art.hero_url.or(art.hero_url);
            }
            Err(error) => {
                // Without its key too: one typed later should count at once.
                if !matches!(error, Error::NotConfigured(_)) {
                    tracing::warn!(%error, title, "no page art from SteamGridDB");
                }
                found.is_whole = false;
            }
        }
        found
    }

    /// What the developer of a Steam game announced lately.
    pub async fn steam_news(&self, app_id: i64) -> Result<Vec<NewsItem>> {
        self.steam.news(app_id).await
    }

    /// Metadata for a known Steam app.
    pub async fn steam_app(&self, app_id: i64) -> Result<Option<SearchResult>> {
        Ok(self.steam.details(&[app_id]).await?.into_iter().next())
    }

    /// What IGDB players report for a game, or `None` when nobody did.
    pub async fn igdb_time_to_beat(&self, igdb_id: i64) -> Result<Option<TimeToBeat>> {
        self.igdb.time_to_beat(igdb_id).await
    }

    /// What IGDB relates each game to: similar games, series, genres and themes.
    pub async fn igdb_relations(&self, ids: &[i64]) -> Result<HashMap<i64, Relations>> {
        self.igdb.relations(ids).await
    }

    /// The IGDB game of each Steam app IGDB knows.
    pub async fn igdb_games_of_steam_apps(&self, app_ids: &[i64]) -> Result<HashMap<i64, i64>> {
        self.igdb.games_of_steam_apps(app_ids).await
    }

    /// Games of IGDB by id.
    pub async fn igdb_games(&self, ids: &[i64]) -> Result<Vec<SearchResult>> {
        self.igdb.details(ids).await
    }

    /// Games of HowLongToBeat that may be the one searched for, with their times.
    pub async fn search_hltb(&self, query: &str) -> Result<Vec<HltbGame>> {
        self.hltb.search(query).await
    }

    /// Name and avatar of each configured account that has them. An account that fails is left
    /// out and asked again next time; a full answer is kept for a while.
    pub async fn profiles(&self) -> Vec<AccountProfile> {
        let mut cached = self.profiles.lock().await;
        if let Some((fetched, profiles)) = cached.as_ref()
            && fetched.elapsed() < PROFILE_LIFETIME
        {
            return profiles.clone();
        }
        let (steam, playstation) = tokio::join!(
            async {
                match self.steam.is_configured() {
                    true => Some(self.steam.profile().await),
                    false => None,
                }
            },
            async {
                match self.playstation.is_configured() {
                    true => Some(self.playstation.profile().await),
                    false => None,
                }
            },
        );
        let mut profiles = Vec::new();
        let mut complete = true;
        for (platform, result) in [
            (Platform::Steam, steam),
            (Platform::Playstation, playstation),
        ] {
            let Some(result) = result else { continue };
            match result {
                Ok(profile) => profiles.push(AccountProfile {
                    platform,
                    name: profile.name,
                    avatar_url: profile.avatar_url,
                }),
                Err(error) => {
                    complete = false;
                    tracing::warn!(%error, "could not read an account profile");
                }
            }
        }
        if complete {
            *cached = Some((Instant::now(), profiles.clone()));
        }
        profiles
    }

    /// What the friends on each configured account are doing. An account that fails says why, and
    /// the other is still read.
    pub async fn friends(&self) -> Vec<AccountFriends> {
        let mut cached = self.friends.lock().await;
        let is_due = |platform| {
            cached.get(&platform).is_none_or(|(since, account)| {
                let lifetime = match account.problem {
                    Some(FriendsProblem::PrivateList | FriendsProblem::Expired) => FRIENDS_RETRY,
                    Some(FriendsProblem::Failed(_)) | None => FRIENDS_LIFETIME,
                };
                since.elapsed() >= lifetime
            })
        };
        let read_steam = self.steam.is_configured() && is_due(Platform::Steam);
        let read_playstation = self.playstation.is_configured() && is_due(Platform::Playstation);
        let (steam, playstation) = tokio::join!(
            async {
                if !read_steam {
                    return None;
                }
                Some(match self.steam.friends().await {
                    Ok(Some(friends)) => Ok(friends),
                    Ok(None) => Err(FriendsProblem::PrivateList),
                    Err(error) => Err(FriendsProblem::Failed(error.to_string())),
                })
            },
            async {
                if !read_playstation {
                    return None;
                }
                Some(self.playstation.friends().await.map_err(|error| {
                    if self.playstation.is_refused() {
                        FriendsProblem::Expired
                    } else {
                        FriendsProblem::Failed(error.to_string())
                    }
                }))
            },
        );
        let found = [
            (Platform::Steam, steam),
            (Platform::Playstation, playstation),
        ];
        for (platform, result) in found {
            let Some(result) = result else { continue };
            let (friends, problem) = match result {
                Ok(friends) => (friends, None),
                Err(problem) => {
                    tracing::warn!(?platform, ?problem, "could not read the friends");
                    (vec![], Some(problem))
                }
            };
            let account = AccountFriends {
                platform,
                friends,
                problem,
            };
            cached.insert(platform, (Instant::now(), account));
        }
        [Platform::Steam, Platform::Playstation]
            .iter()
            .filter_map(|platform| Some(cached.get(platform)?.1.clone()))
            .collect()
    }

    /// The Steam friends who own an app and how long each played it. A private friend list gives
    /// none: the bar of friends already says why.
    pub async fn friends_owning(&self, app_id: i64) -> Result<Vec<FriendOwner>> {
        Ok(self.steam.friends_owning(app_id).await?.unwrap_or_default())
    }

    /// The games the Steam friends played most in the last two weeks, but for those `is_owned`
    /// says the user has.
    pub async fn friends_trending(
        &self,
        is_owned: impl Fn(i64, &str) -> bool,
    ) -> Result<Vec<TrendingGame>> {
        self.steam.trending(is_owned).await
    }

    /// The shelves of a store, with everything it lists, owned or not.
    pub async fn store_shelves(&self, store: Store) -> Result<Vec<StoreShelf>> {
        match store {
            Store::Steam => self.steam.shelves().await,
            Store::Jast => self.jast.shelves().await,
        }
    }

    /// The codes of the products bought on JAST Store. Empty until the account is read, which
    /// happens soon after the app opens.
    pub async fn jast_products(&self) -> HashSet<String> {
        self.jast.owned_products().await
    }

    /// The game in the account of each product bought on JAST Store, by the code of the product.
    /// Empty until the account is read.
    pub async fn jast_bought(&self) -> HashMap<String, i64> {
        self.jast.bought().await
    }

    /// The products of JAST Store whose name has `phrase`.
    pub async fn jast_search(&self, phrase: &str) -> Result<Vec<StoreItem>> {
        self.jast.search(phrase).await
    }

    /// Achievements and trophies of the account games linked to one catalogue game. An account
    /// that fails is reported and the others are still read.
    pub async fn achievements(&self, linked: &[PlatformGame]) -> AchievementReport {
        let mut report = AchievementReport::default();
        for game in linked {
            // A wished-for game has nothing unlocked, and PSN knows it only by its store id.
            if game.list == AccountList::Wishlist {
                continue;
            }
            let result = match game.platform {
                Platform::Steam => match game.external_id.parse() {
                    Ok(app_id) => self.steam.achievements(app_id).await,
                    Err(_) => continue,
                },
                Platform::Playstation => self.playstation.trophies(game).await,
                Platform::Vndb | Platform::Jast => continue,
            };
            match result {
                Ok(achievements) if achievements.is_empty() => {}
                Ok(achievements) => report.sets.push(AchievementSet {
                    platform: game.platform,
                    external_id: game.external_id.clone(),
                    name: game.name.clone(),
                    achievements,
                }),
                Err(error) => report.errors.push(error.to_string()),
            }
        }
        report
    }

    /// What Steam charges now for each app it sells.
    pub async fn steam_prices(&self, app_ids: &[i64]) -> Result<Vec<StorePrice>> {
        self.steam.prices(app_ids).await
    }

    /// How a source presents a game, or `None` when it does not list it.
    pub async fn showcase(&self, source: &ShowcaseSource) -> Result<Option<Showcase>> {
        match source {
            ShowcaseSource::Steam(id) => self.steam.showcase(*id).await,
            ShowcaseSource::Vndb(id) => self.vndb.showcase(id).await,
            ShowcaseSource::Igdb(id) => self.igdb.showcase(*id).await,
            ShowcaseSource::Playstation(id) => self.playstation.showcase(id).await.map(Some),
            ShowcaseSource::Jast(id) => self.jast.showcase(*id).await,
            ShowcaseSource::JastProduct(code) => self.jast.product_showcase(code).await,
        }
    }

    /// Metadata for a known visual novel.
    pub async fn visual_novel(&self, id: &str) -> Result<Option<SearchResult>> {
        self.vndb.details(id).await
    }
}

/// Sends a request and decodes a successful JSON reply.
async fn fetch_json<T: DeserializeOwned>(
    provider: &'static str,
    request: RequestBuilder,
) -> Result<T> {
    fetch_known(provider, request)
        .await?
        .ok_or_else(|| Error::upstream(provider, "HTTP 404 Not Found"))
}

/// Like [`fetch_json`], for what the provider may not know: it answers 404, which is `None`.
async fn fetch_known<T: DeserializeOwned>(
    provider: &'static str,
    request: RequestBuilder,
) -> Result<Option<T>> {
    let response = request.send().await.map_err(|e| Error::http(provider, e))?;
    read_known(provider, response).await
}

async fn read_known<T: DeserializeOwned>(
    provider: &'static str,
    response: Response,
) -> Result<Option<T>> {
    let status = response.status();
    if status == StatusCode::NOT_FOUND {
        return Ok(None);
    }
    if !status.is_success() {
        let hint = match status.as_u16() {
            401 | 403 => " (check the credentials in the settings)",
            429 => " (rate limited, try again in a minute)",
            // DeepL's own code for a monthly quota that is used up.
            456 => " (the quota for the month is used up)",
            _ => "",
        };
        return Err(Error::upstream(provider, format!("HTTP {status}{hint}")));
    }
    response
        .json()
        .await
        .map(Some)
        .map_err(|e| Error::http(provider, e))
}
