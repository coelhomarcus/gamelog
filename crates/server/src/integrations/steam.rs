use std::collections::HashMap;

use chrono::DateTime;
use gamelog_shared::{Platform, PlatformGame, Provider, SearchResult};
use reqwest::Client;
use serde::Deserialize;
use serde_json::json;

use super::fetch_json;
use crate::{
    config::SteamCredentials,
    error::{Error, Result},
};

const NAME: &str = "Steam";
const ASSET_BASE: &str = "https://shared.akamai.steamstatic.com/store_item_assets";

/// Store search and app details are public; only the owned games need credentials.
pub struct Steam {
    http: Client,
    store: String,
    api: String,
    credentials: Option<SteamCredentials>,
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

impl Steam {
    pub fn new(
        http: Client,
        store: String,
        api: String,
        credentials: Option<SteamCredentials>,
    ) -> Self {
        Self {
            http,
            store,
            api,
            credentials,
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
        let mut by_id: HashMap<i64, SearchResult> = reply
            .response
            .store_items
            .into_iter()
            .filter_map(|item| Some((item.appid?, item.into_result()?)))
            .collect();
        Ok(app_ids.iter().filter_map(|id| by_id.remove(id)).collect())
    }

    pub async fn owned_games(&self) -> Result<Vec<PlatformGame>> {
        let credentials = self
            .credentials
            .as_ref()
            .ok_or(Error::NotConfigured(NAME))?;
        let reply: Envelope<OwnedGames> = fetch_json(
            NAME,
            self.http
                .get(format!("{}/IPlayerService/GetOwnedGames/v1/", self.api))
                .query(&[
                    ("key", credentials.api_key.as_str()),
                    ("steamid", credentials.steam_id.as_str()),
                    ("include_appinfo", "1"),
                    ("include_played_free_games", "1"),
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
                platform: Platform::Steam,
                external_id: game.appid.to_string(),
                image_url: Some(format!("{ASSET_BASE}/steam/apps/{}/header.jpg", game.appid)),
                name: game.name,
                playtime_minutes: game.playtime_forever,
                last_played_at: (game.rtime_last_played > 0)
                    .then(|| DateTime::from_timestamp(game.rtime_last_played, 0))
                    .flatten(),
                trophy_progress: None,
                system: Some("PC".into()),
                game_id: None,
            })
            .collect())
    }
}

impl StoreItem {
    fn into_result(self) -> Option<SearchResult> {
        let asset = |file: Option<&String>| {
            let format = self.assets.as_ref()?.asset_url_format.as_ref()?;
            Some(format!(
                "{ASSET_BASE}/{}",
                format.replace("${FILENAME}", file?)
            ))
        };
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
            cover_url: asset(cover),
            cover_explicit: false,
            hero_url: asset(hero),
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
