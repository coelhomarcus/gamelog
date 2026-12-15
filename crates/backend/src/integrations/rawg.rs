//! RAWG, a database of games with wide art and screenshots. <https://rawg.io/apidocs>
//!
//! It keeps no box art and no icons: what it offers is for the banner of a game.

use reqwest::{Client, RequestBuilder};
use serde::{Deserialize, de::DeserializeOwned};
use uroboros_shared::{Artwork, ArtworkGame, ArtworkKind};

use super::fetch_json;
use crate::error::{Error, Result};

const NAME: &str = "RAWG";
/// Where RAWG keeps its images, which it also serves smaller under `resize/`.
const MEDIA: &str = "https://media.rawg.io/media/";
/// Screenshots of one game, the most RAWG gives at once.
const SCREENSHOTS: &str = "40";

pub struct Rawg {
    http: Client,
    api: String,
    key: Option<String>,
}

#[derive(Deserialize)]
struct Page<T> {
    // Named, for the plain `default` would ask every `T` to have one too.
    #[serde(default = "Vec::new")]
    results: Vec<T>,
}

#[derive(Deserialize)]
struct Found {
    id: i64,
    name: String,
    /// Such as `2020-09-17`.
    released: Option<String>,
}

#[derive(Deserialize)]
struct Details {
    background_image: Option<String>,
    background_image_additional: Option<String>,
}

#[derive(Deserialize)]
struct Screenshot {
    image: String,
    #[serde(default)]
    is_deleted: bool,
}

impl Rawg {
    pub fn new(http: Client, api: String, key: Option<String>) -> Self {
        Self { http, api, key }
    }

    pub fn is_configured(&self) -> bool {
        self.key.is_some()
    }

    pub async fn games(&self, title: &str) -> Result<Vec<ArtworkGame>> {
        let found: Page<Found> = self
            .get(
                self.http
                    .get(format!("{}/games", self.api))
                    .query(&[("search", title), ("page_size", "10")]),
            )
            .await?;
        Ok(found
            .results
            .into_iter()
            .map(|game| ArtworkGame {
                id: game.id,
                name: game.name,
                year: (game.released.as_deref()).and_then(|date| date.get(..4)?.parse().ok()),
            })
            .collect())
    }

    pub async fn artwork(&self, kind: ArtworkKind, game: i64) -> Result<Vec<Artwork>> {
        if kind != ArtworkKind::Hero {
            return Ok(vec![]);
        }
        let details = self.get(self.http.get(format!("{}/games/{game}", self.api)));
        let screenshots = self.get(
            self.http
                .get(format!("{}/games/{game}/screenshots", self.api))
                .query(&[("page_size", SCREENSHOTS)]),
        );
        let (details, screenshots): (Details, Page<Screenshot>) =
            tokio::try_join!(details, screenshots)?;
        // The art of its page first, made to sit behind text; then what was captured in play.
        let mut urls: Vec<String> = [
            details.background_image,
            details.background_image_additional,
        ]
        .into_iter()
        .flatten()
        .collect();
        for shot in screenshots.results {
            if !shot.is_deleted && !urls.contains(&shot.image) {
                urls.push(shot.image);
            }
        }
        Ok(urls
            .into_iter()
            .map(|url| Artwork {
                thumb_url: thumbnail(&url),
                url,
                // RAWG does not say.
                explicit: false,
            })
            .collect())
    }

    async fn get<T: DeserializeOwned>(&self, request: RequestBuilder) -> Result<T> {
        let key = self.key.as_deref().ok_or(Error::NotConfigured(NAME))?;
        fetch_json(NAME, request.query(&[("key", key)])).await
    }
}

/// The image 640 pixels wide, which is plenty for choosing among many.
fn thumbnail(url: &str) -> String {
    match url.strip_prefix(MEDIA) {
        Some(path) => format!("{MEDIA}resize/640/-/{path}"),
        None => url.to_owned(),
    }
}
