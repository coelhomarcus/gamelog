//! Clients for third-party game services.

mod hltb;
mod igdb;
mod playstation;
mod steam;
mod steamgriddb;
mod vndb;

use std::time::Duration;

use gamelog_shared::{
    AchievementReport, AchievementSet, Artwork, ArtworkKind, IntegrationStatus, Platform,
    PlatformGame, Provider, SearchResult, StorePrice, TimeToBeat,
};
use reqwest::{Client, RequestBuilder, redirect};
use serde::de::DeserializeOwned;

use crate::{
    config::Credentials,
    error::{Error, Result},
};

pub use hltb::HltbGame;

/// A duration in whole seconds. Providers report a missing one as zero or less.
fn seconds<T: TryInto<u32>>(value: Option<T>) -> Option<u32> {
    value
        .and_then(|value| value.try_into().ok())
        .filter(|seconds| *seconds > 0)
}

/// Base URLs, replaced by a mock server in tests.
#[derive(Clone)]
pub struct Endpoints {
    pub igdb: String,
    pub twitch: String,
    pub vndb: String,
    pub steam_store: String,
    pub steam_api: String,
    pub psn_auth: String,
    pub psn_api: String,
    pub psn_store: String,
    pub steamgriddb: String,
    pub hltb: String,
}

impl Default for Endpoints {
    fn default() -> Self {
        Self {
            igdb: "https://api.igdb.com/v4".into(),
            twitch: "https://id.twitch.tv/oauth2".into(),
            vndb: "https://api.vndb.org/kana".into(),
            steam_store: "https://store.steampowered.com/api".into(),
            steam_api: "https://api.steampowered.com".into(),
            psn_auth: "https://ca.account.sony.com/api/authz/v3/oauth".into(),
            psn_api: "https://m.np.playstation.com/api".into(),
            psn_store: "https://web.np.playstation.com/api/graphql/v1".into(),
            steamgriddb: "https://www.steamgriddb.com/api/v2".into(),
            hltb: "https://howlongtobeat.com".into(),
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
            steam_api: format!("{base}/steam_api"),
            psn_auth: format!("{base}/psn_auth"),
            psn_api: format!("{base}/psn_api"),
            psn_store: format!("{base}/psn_store"),
            steamgriddb: format!("{base}/steamgriddb"),
            hltb: format!("{base}/hltb"),
        }
    }
}

/// What a sync found.
pub struct AccountGames {
    pub games: Vec<PlatformGame>,
    /// Set when only the wishlist failed, which is no reason to lose the rest.
    pub wishlist_error: Option<String>,
    /// Set when only the games lent by the Steam family failed.
    pub family_error: Option<String>,
}

impl From<Vec<PlatformGame>> for AccountGames {
    fn from(games: Vec<PlatformGame>) -> Self {
        Self {
            games,
            wishlist_error: None,
            family_error: None,
        }
    }
}

pub struct Integrations {
    igdb: igdb::Igdb,
    vndb: vndb::Vndb,
    steam: steam::Steam,
    playstation: playstation::PlayStation,
    steamgriddb: steamgriddb::SteamGridDb,
    hltb: hltb::Hltb,
}

impl Integrations {
    pub fn new(credentials: Credentials, endpoints: Endpoints) -> Result<Self> {
        let builder = || {
            Client::builder()
                .timeout(Duration::from_secs(20))
                .user_agent(concat!("gamelog-server/", env!("CARGO_PKG_VERSION")))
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
                endpoints.steam_api,
                credentials.steam,
                credentials.steam_country.unwrap_or_else(|| "br".into()),
            ),
            playstation: playstation::PlayStation::new(
                no_redirect,
                endpoints.psn_auth,
                endpoints.psn_api,
                endpoints.psn_store,
                credentials.playstation,
            ),
            steamgriddb: steamgriddb::SteamGridDb::new(
                http.clone(),
                endpoints.steamgriddb,
                credentials.steamgriddb_key,
            ),
            hltb: hltb::Hltb::new(http, endpoints.hltb),
        })
    }

    pub fn status(&self) -> IntegrationStatus {
        IntegrationStatus {
            igdb: self.igdb.is_configured(),
            vndb: self.vndb.has_account(),
            steam: self.steam.is_configured(),
            playstation: self.playstation.is_configured(),
            steamgriddb: self.steamgriddb.is_configured(),
        }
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
        }
    }

    pub async fn artwork(
        &self,
        kind: ArtworkKind,
        title: &str,
        steam_app_id: Option<i64>,
    ) -> Result<Vec<Artwork>> {
        self.steamgriddb.artwork(kind, title, steam_app_id).await
    }

    /// Metadata for a known Steam app.
    pub async fn steam_app(&self, app_id: i64) -> Result<Option<SearchResult>> {
        Ok(self.steam.details(&[app_id]).await?.into_iter().next())
    }

    /// What IGDB players report for a game, or `None` when nobody did.
    pub async fn igdb_time_to_beat(&self, igdb_id: i64) -> Result<Option<TimeToBeat>> {
        self.igdb.time_to_beat(igdb_id).await
    }

    /// Games of HowLongToBeat that may be the one searched for, with their times.
    pub async fn search_hltb(&self, query: &str) -> Result<Vec<HltbGame>> {
        self.hltb.search(query).await
    }

    /// Achievements and trophies of the account games linked to one catalogue game. An account
    /// that fails is reported and the others are still read.
    pub async fn achievements(&self, linked: &[PlatformGame]) -> AchievementReport {
        let mut report = AchievementReport::default();
        for game in linked {
            let result = match game.platform {
                Platform::Steam => match game.external_id.parse() {
                    Ok(app_id) => self.steam.achievements(app_id).await,
                    Err(_) => continue,
                },
                Platform::Playstation => match &game.trophy_id {
                    Some(trophy_id) => {
                        let ps5 = game.system.as_deref() == Some("PS5");
                        self.playstation.trophies(trophy_id, ps5).await
                    }
                    None => continue,
                },
                Platform::Vndb => continue,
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
    let response = request.send().await.map_err(|e| Error::http(provider, e))?;
    let status = response.status();
    if !status.is_success() {
        let hint = match status.as_u16() {
            401 | 403 => " (check the credentials on the server)",
            429 => " (rate limited, try again in a minute)",
            _ => "",
        };
        return Err(Error::upstream(provider, format!("HTTP {status}{hint}")));
    }
    response.json().await.map_err(|e| Error::http(provider, e))
}
