use std::time::{Duration, Instant};

use chrono::{DateTime, NaiveDate, Utc};
use gamelog_shared::{Provider, Screenshot, SearchResult, Showcase, TimeSource, TimeToBeat};
use reqwest::Client;
use serde::Deserialize;
use tokio::sync::Mutex;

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
}

struct CachedToken {
    value: String,
    expires_at: Instant,
}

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
        }
    }

    pub fn is_configured(&self) -> bool {
        self.credentials.is_some()
    }

    pub async fn search(&self, query: &str) -> Result<Vec<SearchResult>> {
        // Quotes and backslashes would end the string literal of the query language.
        let query = query.replace(['"', '\\'], " ");
        let body = format!(
            "search \"{query}\"; \
             fields name, summary, first_release_date, cover.image_id, artworks.image_id, \
             artworks.width, artworks.height, screenshots.image_id, involved_companies.company.name, involved_companies.developer, \
             genres.name, platforms.name, platforms.abbreviation, alternative_names.name; \
             limit 25;"
        );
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
        let credentials = self
            .credentials
            .as_ref()
            .ok_or(Error::NotConfigured(NAME))?;
        let token = self.token(credentials).await?;
        fetch_json(
            NAME,
            self.http
                .post(format!("{}/games", self.api))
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
