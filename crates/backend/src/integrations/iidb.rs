//! iiDB, the game database of iiSU. <https://iisu.network/wiki/iidb-developers/introduction>

use reqwest::{Client, RequestBuilder};
use serde::{Deserialize, de::DeserializeOwned};
use uroboros_shared::{Artwork, ArtworkGame, ArtworkKind};

use super::fetch_json;
use crate::error::{Error, Result};

const NAME: &str = "iiDB";

pub struct Iidb {
    http: Client,
    api: String,
    key: Option<String>,
}

#[derive(Deserialize)]
struct Found {
    results: Vec<FoundParent>,
}

/// iiDB calls "parent" what groups the releases of one game. Images belong to it.
#[derive(Deserialize)]
struct FoundParent {
    parent_id: i64,
    name: String,
    initial_release_year: Option<i32>,
}

#[derive(Deserialize)]
struct Gallery {
    #[serde(default)]
    items: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    url: String,
    thumbnail_url: Option<String>,
}

impl Iidb {
    pub fn new(http: Client, api: String, key: Option<String>) -> Self {
        Self { http, api, key }
    }

    pub fn is_configured(&self) -> bool {
        self.key.is_some()
    }

    pub async fn games(&self, title: &str) -> Result<Vec<ArtworkGame>> {
        let found: Found = self
            .get(
                self.http
                    .get(format!("{}/search/parents", self.api))
                    .query(&[("q", title), ("limit", "10")]),
            )
            .await?;
        Ok(found
            .results
            .into_iter()
            .map(|parent| ArtworkGame {
                id: parent.parent_id,
                name: parent.name,
                year: parent.initial_release_year,
            })
            .collect())
    }

    pub async fn artwork(&self, kind: ArtworkKind, game: i64) -> Result<Vec<Artwork>> {
        match kind {
            ArtworkKind::Cover => self.gallery(game, "boxart").await,
            // Both are wide. Heroes come first: they have the proportions the app shows.
            ArtworkKind::Hero => {
                let (mut images, banners) =
                    tokio::try_join!(self.gallery(game, "hero"), self.gallery(game, "banner"))?;
                images.extend(banners);
                Ok(images)
            }
            // iiDB keeps no icons.
            ArtworkKind::Icon => Ok(vec![]),
        }
    }

    async fn gallery(&self, game: i64, asset_type: &str) -> Result<Vec<Artwork>> {
        let gallery: Gallery = self
            .get(
                self.http
                    .get(format!("{}/assets/parents/{game}/gallery", self.api))
                    .query(&[
                        ("asset_type", asset_type),
                        ("limit", "50"),
                        ("animated", "false"),
                    ]),
            )
            .await?;
        Ok(gallery
            .items
            .into_iter()
            .map(|asset| Artwork {
                thumb_url: asset.thumbnail_url.unwrap_or_else(|| asset.url.clone()),
                url: asset.url,
                // iiDB does not say.
                explicit: false,
            })
            .collect())
    }

    async fn get<T: DeserializeOwned>(&self, request: RequestBuilder) -> Result<T> {
        let key = self.key.as_ref().ok_or(Error::NotConfigured(NAME))?;
        fetch_json(NAME, request.header("X-API-Key", key)).await
    }
}
