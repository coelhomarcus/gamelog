use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use chrono::{DateTime, NaiveDate, Utc};
use reqwest::Client;
use serde::{Deserialize, de::DeserializeOwned};
use tokio::sync::Mutex;
use uroboros_shared::{Provider, Screenshot, SearchResult, Showcase, TimeSource, TimeToBeat};

use super::{fetch_json, seconds};
use crate::{
    config::IgdbCredentials,
    error::{Error, Result},
};

const NAME: &str = "IGDB";
const IMAGE_BASE: &str = "https://images.igdb.com/igdb/image/upload";

pub struct Igdb {
    http: Client,
    api: String,
    auth: String,
    credentials: Option<IgdbCredentials>,
    token: Mutex<Option<CachedToken>>,
    /// What each game is related to, by IGDB id, and when it was read.
    relations: Mutex<HashMap<i64, (Instant, Relations)>>,
    /// The IGDB game of each Steam app, `None` when IGDB has none, and when it was read.
    steam_games: Mutex<HashMap<i64, (Instant, Option<i64>)>>,
}

/// How long what IGDB says about a game is kept. Series and similar games rarely change.
const RELATIONS_LIFETIME: Duration = Duration::from_secs(24 * 60 * 60);
/// The most ids IGDB answers for in one query.
const IDS_PER_QUERY: usize = 500;
/// How IGDB names Steam among the stores it maps games to.
const STEAM_SOURCE: u32 = 1;

/// What IGDB relates a game to, by ids of IGDB.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Relations {
    /// Games IGDB calls similar.
    pub similar: Vec<i64>,
    /// Franchises and collections: the series the game belongs to.
    pub series: Vec<Series>,
    /// Genres and themes.
    pub kinds: Vec<Kind>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Series {
    Franchise(i64),
    Collection(i64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Kind {
    Genre(i64),
    Theme(i64),
}

#[derive(Deserialize)]
struct IgdbRelations {
    id: i64,
    #[serde(default)]
    similar_games: Vec<i64>,
    franchise: Option<i64>,
    #[serde(default)]
    franchises: Vec<i64>,
    #[serde(default)]
    collections: Vec<i64>,
    #[serde(default)]
    genres: Vec<i64>,
    #[serde(default)]
    themes: Vec<i64>,
}

impl From<IgdbRelations> for Relations {
    fn from(game: IgdbRelations) -> Self {
        let mut series: Vec<Series> = game
            .franchise
            .into_iter()
            .chain(game.franchises)
            .map(Series::Franchise)
            .chain(game.collections.into_iter().map(Series::Collection))
            .collect();
        series.dedup();
        Self {
            similar: game.similar_games,
            series,
            kinds: game
                .genres
                .into_iter()
                .map(Kind::Genre)
                .chain(game.themes.into_iter().map(Kind::Theme))
                .collect(),
        }
    }
}

#[derive(Deserialize)]
struct ExternalGame {
    game: Option<i64>,
    uid: Option<String>,
}

struct CachedToken {
    value: String,
    expires_at: Instant,
}

/// What a search result is made of.
const SEARCH_FIELDS: &str = "name, summary, first_release_date, cover.image_id, \
    artworks.image_id, artworks.width, artworks.height, screenshots.image_id, \
    involved_companies.company.name, involved_companies.developer, genres.name, platforms.name, \
    platforms.abbreviation, alternative_names.name";

/// Narrower ones look blurred across a window.
const MIN_BANNER_WIDTH: u32 = 1280;

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    expires_in: u64,
}

#[derive(Deserialize)]
struct IgdbGame {
    id: i64,
    name: String,
    summary: Option<String>,
    first_release_date: Option<i64>,
    cover: Option<Image>,
    #[serde(default)]
    artworks: Vec<Artwork>,
    #[serde(default)]
    screenshots: Vec<Image>,
    #[serde(default)]
    involved_companies: Vec<InvolvedCompany>,
    #[serde(default)]
    genres: Vec<Named>,
    #[serde(default)]
    platforms: Vec<IgdbPlatform>,
    #[serde(default)]
    alternative_names: Vec<Named>,
}

/// Averages in seconds. IGDB calls them by how players play, not by what they finish.
#[derive(Deserialize)]
struct IgdbTimeToBeat {
    hastily: Option<u32>,
    normally: Option<u32>,
    completely: Option<u32>,
    count: Option<u32>,
}

#[derive(Deserialize)]
struct Image {
    image_id: String,
}

/// Fans and publishers upload artworks in any proportion, posters included.
#[derive(Deserialize)]
struct Artwork {
    #[serde(flatten)]
    image: Image,
    width: Option<u32>,
    height: Option<u32>,
}

impl Artwork {
    fn is_banner(&self) -> bool {
        let (Some(width), Some(height)) = (self.width, self.height) else {
            return false;
        };
        width >= MIN_BANNER_WIDTH && width * 2 >= height * 3
    }
}

#[derive(Deserialize)]
struct Named {
    name: String,
}

#[derive(Deserialize)]
struct InvolvedCompany {
    company: Option<Named>,
    #[serde(default)]
    developer: bool,
    #[serde(default)]
    publisher: bool,
}

#[derive(Deserialize)]
struct IgdbPlatform {
    name: String,
    abbreviation: Option<String>,
}

impl Igdb {
    pub fn new(
        http: Client,
        api: String,
        auth: String,
        credentials: Option<IgdbCredentials>,
    ) -> Self {
        Self {
            http,
            api,
            auth,
            credentials,
            token: Mutex::new(None),
            relations: Mutex::new(HashMap::new()),
            steam_games: Mutex::new(HashMap::new()),
        }
    }

    /// What each of `ids` is related to. Games IGDB does not know are left out.
    pub async fn relations(&self, ids: &[i64]) -> Result<HashMap<i64, Relations>> {
        let mut found = HashMap::new();
        let mut missing = Vec::new();
        {
            let cached = self.relations.lock().await;
            for id in ids {
                match cached.get(id) {
                    Some((since, relations)) if since.elapsed() < RELATIONS_LIFETIME => {
                        found.insert(*id, relations.clone());
                    }
                    _ => missing.push(*id),
                }
            }
        }
        missing.sort_unstable();
        missing.dedup();
        for chunk in missing.chunks(IDS_PER_QUERY) {
            let body = format!(
                "fields similar_games, franchise, franchises, collections, genres, themes; \
                 where id = ({}); limit {IDS_PER_QUERY};",
                join(chunk)
            );
            let games: Vec<IgdbRelations> = self.query("games", body).await?;
            let mut cached = self.relations.lock().await;
            for game in games {
                let id = game.id;
                let relations = Relations::from(game);
                cached.insert(id, (Instant::now(), relations.clone()));
                found.insert(id, relations);
            }
        }
        Ok(found)
    }

    /// The IGDB game of each Steam app that IGDB maps to one.
    pub async fn games_of_steam_apps(&self, app_ids: &[i64]) -> Result<HashMap<i64, i64>> {
        let mut found = HashMap::new();
        let mut missing = Vec::new();
        {
            let cached = self.steam_games.lock().await;
            for app in app_ids {
                match cached.get(app) {
                    Some((since, game)) if since.elapsed() < RELATIONS_LIFETIME => {
                        found.extend(game.map(|game| (*app, game)));
                    }
                    _ => missing.push(*app),
                }
            }
        }
        missing.sort_unstable();
        missing.dedup();
        for chunk in missing.chunks(IDS_PER_QUERY) {
            let uids: Vec<String> = chunk.iter().map(|app| format!("\"{app}\"")).collect();
            let body = format!(
                "fields game, uid; where external_game_source = {STEAM_SOURCE} & uid = ({}); \
                 limit {IDS_PER_QUERY};",
                uids.join(",")
            );
            let mapped: Vec<ExternalGame> = self.query("external_games", body).await?;
            let mapped: HashMap<i64, i64> = mapped
                .into_iter()
                .filter_map(|row| Some((row.uid?.parse().ok()?, row.game?)))
                .collect();
            let mut cached = self.steam_games.lock().await;
            for app in chunk {
                let game = mapped.get(app).copied();
                cached.insert(*app, (Instant::now(), game));
                found.extend(game.map(|game| (*app, game)));
            }
        }
        Ok(found)
    }

    /// Games by IGDB id, as search results, in no particular order.
    pub async fn details(&self, ids: &[i64]) -> Result<Vec<SearchResult>> {
        if ids.is_empty() {
            return Ok(vec![]);
        }
        let body = format!(
            "fields {SEARCH_FIELDS}; where id = ({}); limit {IDS_PER_QUERY};",
            join(ids)
        );
        let games = self.games(body).await?;
        Ok(games.into_iter().map(SearchResult::from).collect())
    }

    pub fn is_configured(&self) -> bool {
        self.credentials.is_some()
    }

    pub async fn search(&self, query: &str) -> Result<Vec<SearchResult>> {
        // Quotes and backslashes would end the string literal of the query language.
        let query = query.replace(['"', '\\'], " ");
        let body = format!("search \"{query}\"; fields {SEARCH_FIELDS}; limit 25;");
        let games = self.games(body).await?;
        Ok(games.into_iter().map(SearchResult::from).collect())
    }

    /// What IGDB shows of a game. `None` when it has no such game.
    pub async fn showcase(&self, game_id: i64) -> Result<Option<Showcase>> {
        let body = format!(
            "fields name, summary, first_release_date, screenshots.image_id, genres.name, \
             involved_companies.company.name, involved_companies.developer, \
             involved_companies.publisher; where id = {game_id};"
        );
        Ok(self
            .games(body)
            .await?
            .into_iter()
            .next()
            .map(Showcase::from))
    }

    async fn games(&self, body: String) -> Result<Vec<IgdbGame>> {
        self.query("games", body).await
    }

    async fn query<T: DeserializeOwned>(&self, endpoint: &str, body: String) -> Result<Vec<T>> {
        let credentials = self
            .credentials
            .as_ref()
            .ok_or(Error::NotConfigured(NAME))?;
        let token = self.token(credentials).await?;
        fetch_json(
            NAME,
            self.http
                .post(format!("{}/{endpoint}", self.api))
                .header("Client-ID", &credentials.client_id)
                .bearer_auth(token)
                .body(body),
        )
        .await
    }

    /// What players report for a game, or `None` when nobody did.
    pub async fn time_to_beat(&self, game_id: i64) -> Result<Option<TimeToBeat>> {
        let credentials = self
            .credentials
            .as_ref()
            .ok_or(Error::NotConfigured(NAME))?;
        let token = self.token(credentials).await?;
        let rows: Vec<IgdbTimeToBeat> = fetch_json(
            NAME,
            self.http
                .post(format!("{}/game_time_to_beats", self.api))
                .header("Client-ID", &credentials.client_id)
                .bearer_auth(token)
                .body(format!(
                    "fields hastily, normally, completely, count; where game_id = {game_id};"
                )),
        )
        .await?;
        let Some(row) = rows.into_iter().next() else {
            return Ok(None);
        };
        let times = TimeToBeat {
            source: TimeSource::Igdb,
            external_id: game_id.to_string(),
            main: seconds(row.hastily),
            extra: seconds(row.normally),
            complete: seconds(row.completely),
            submissions: row.count.filter(|count| *count > 0),
            fetched_at: Utc::now(),
        };
        Ok((!times.is_empty()).then_some(times))
    }

    async fn token(&self, credentials: &IgdbCredentials) -> Result<String> {
        let mut cached = self.token.lock().await;
        if let Some(token) = cached.as_ref().filter(|t| t.expires_at > Instant::now()) {
            return Ok(token.value.clone());
        }
        let response: TokenResponse = fetch_json(
            NAME,
            self.http.post(format!("{}/token", self.auth)).form(&[
                ("client_id", credentials.client_id.as_str()),
                ("client_secret", credentials.client_secret.as_str()),
                ("grant_type", "client_credentials"),
            ]),
        )
        .await?;
        // Renew a minute early so a token never expires in flight.
        let lifetime = Duration::from_secs(response.expires_in.saturating_sub(60));
        *cached = Some(CachedToken {
            value: response.access_token.clone(),
            expires_at: Instant::now() + lifetime,
        });
        Ok(response.access_token)
    }
}

fn join(ids: &[i64]) -> String {
    let ids: Vec<String> = ids.iter().map(i64::to_string).collect();
    ids.join(",")
}

fn image(image: &Image, size: &str) -> String {
    format!("{IMAGE_BASE}/{size}/{}.jpg", image.image_id)
}

impl IgdbGame {
    fn release_date(&self) -> Option<NaiveDate> {
        let date = DateTime::from_timestamp(self.first_release_date?, 0)?;
        Some(date.date_naive())
    }
}

impl From<IgdbGame> for Showcase {
    fn from(game: IgdbGame) -> Self {
        let companies = |wanted: fn(&InvolvedCompany) -> bool| {
            let involved = game.involved_companies.iter().filter(|c| wanted(c));
            involved
                .filter_map(|c| Some(c.company.as_ref()?.name.clone()))
                .collect()
        };
        Self {
            release_date: game.release_date(),
            developers: companies(|c| c.developer),
            publishers: companies(|c| c.publisher),
            summary: game.summary,
            tags: game.genres.into_iter().map(|genre| genre.name).collect(),
            reviews: None,
            screenshots: game
                .screenshots
                .iter()
                .map(|shot| Screenshot {
                    url: image(shot, "t_1080p"),
                    thumb_url: image(shot, "t_screenshot_med"),
                    explicit: false,
                })
                .collect(),
            hero_url: None,
        }
    }
}

impl From<IgdbGame> for SearchResult {
    fn from(game: IgdbGame) -> Self {
        let release_date = game.release_date();
        Self {
            provider: Provider::Igdb,
            external_id: game.id.to_string(),
            title: game.name,
            alternative_titles: game.alternative_names.into_iter().map(|n| n.name).collect(),
            cover_url: game.cover.as_ref().map(|c| image(c, "t_cover_big_2x")),
            cover_explicit: false,
            hero_url: game
                .artworks
                .iter()
                .find(|artwork| artwork.is_banner())
                .or(game.artworks.first())
                .map(|artwork| &artwork.image)
                .or(game.screenshots.first())
                .map(|a| image(a, "t_1080p")),
            release_date,
            summary: game.summary,
            developer: game
                .involved_companies
                .into_iter()
                .find(|c| c.developer)
                .and_then(|c| c.company)
                .map(|c| c.name),
            genres: game.genres.into_iter().map(|g| g.name).collect(),
            platforms: game
                .platforms
                .into_iter()
                .map(|p| p.abbreviation.unwrap_or(p.name))
                .collect(),
        }
    }
}
