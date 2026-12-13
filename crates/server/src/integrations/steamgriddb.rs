use gamelog_shared::{Artwork, ArtworkKind};
use reqwest::{Client, RequestBuilder, Url};
use serde::{Deserialize, de::DeserializeOwned};

use super::fetch_json;
use crate::error::{Error, Result};

const NAME: &str = "SteamGridDB";

pub struct SteamGridDb {
    http: Client,
    api: String,
    key: Option<String>,
}

#[derive(Deserialize)]
struct Reply<T> {
    data: T,
}

#[derive(Deserialize)]
struct FoundGame {
    id: i64,
}

#[derive(Deserialize)]
struct Image {
    url: String,
    thumb: String,
    #[serde(default)]
    nsfw: bool,
}

impl SteamGridDb {
    pub fn new(http: Client, api: String, key: Option<String>) -> Self {
        Self { http, api, key }
    }

    pub fn is_configured(&self) -> bool {
        self.key.is_some()
    }

    /// Looks the game up by Steam app id when there is one, otherwise by title.
    pub async fn artwork(
        &self,
        kind: ArtworkKind,
        title: &str,
        steam_app_id: Option<i64>,
    ) -> Result<Vec<Artwork>> {
        let key = self.key.as_ref().ok_or(Error::NotConfigured(NAME))?;
        let target = match steam_app_id {
            Some(id) => format!("steam/{id}"),
            None => match self.find(key, title).await? {
                Some(id) => format!("game/{id}"),
                None => return Ok(vec![]),
            },
        };
        let (collection, dimensions) = match kind {
            ArtworkKind::Cover => ("grids", "600x900,342x482,660x930"),
            ArtworkKind::Hero => ("heroes", "1920x620,3840x1240,1600x650"),
        };
        let images: Vec<Image> = self
            .get(
                key,
                self.http
                    .get(format!("{}/{collection}/{target}", self.api))
                    .query(&[("dimensions", dimensions), ("types", "static")]),
            )
            .await?;
        Ok(images
            .into_iter()
            .map(|image| Artwork {
                url: image.url,
                thumb_url: image.thumb,
                explicit: image.nsfw,
            })
            .collect())
    }

    async fn find(&self, key: &str, title: &str) -> Result<Option<i64>> {
        let mut url = Url::parse(&format!("{}/search/autocomplete", self.api))
            .map_err(|e| Error::upstream(NAME, e.to_string()))?;
        // The title is a path segment here, so it needs path escaping.
        if let Ok(mut segments) = url.path_segments_mut() {
            segments.push(title);
        }
        let games: Vec<FoundGame> = self.get(key, self.http.get(url)).await?;
        Ok(games.first().map(|game| game.id))
    }

    async fn get<T: DeserializeOwned>(&self, key: &str, request: RequestBuilder) -> Result<T> {
        let reply: Reply<T> = fetch_json(NAME, request.bearer_auth(key)).await?;
        Ok(reply.data)
    }
}
