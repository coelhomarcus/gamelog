use chrono::{DateTime, Datelike};
use reqwest::{Client, RequestBuilder, Url};
use serde::{Deserialize, de::DeserializeOwned};
use tokio::sync::Semaphore;
use uroboros_shared::{Artwork, ArtworkGame, ArtworkKind};

use super::fetch_known;
use crate::{
    error::{Error, Result},
    matching::normalize,
};

const NAME: &str = "SteamGridDB";
const MAX_PARALLEL_ICONS: usize = 4;

pub struct SteamGridDb {
    http: Client,
    api: String,
    key: Option<String>,
    /// A list asks for the icon of every game in sight at once.
    icons: Semaphore,
}

#[derive(Deserialize)]
struct Reply<T> {
    data: T,
}

#[derive(Deserialize)]
struct FoundGame {
    id: i64,
    name: String,
    /// In seconds since 1970.
    release_date: Option<i64>,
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
        Self {
            http,
            api,
            key,
            icons: Semaphore::const_new(MAX_PARALLEL_ICONS),
        }
    }

    pub fn is_configured(&self) -> bool {
        self.key.is_some()
    }

    /// Looks the game up by its id here, by Steam app id, or by title when neither is known.
    pub async fn artwork(
        &self,
        kind: ArtworkKind,
        game: Option<i64>,
        title: &str,
        steam_app_id: Option<i64>,
    ) -> Result<Vec<Artwork>> {
        let by_steam = match (game, steam_app_id) {
            (None, Some(id)) => self.images(kind, &format!("steam/{id}")).await?,
            _ => None,
        };
        if let Some(images) = by_steam {
            return Ok(images);
        }
        let game = match game {
            Some(id) => Some(id),
            None => self.games(title).await?.first().map(|game| game.id),
        };
        match game {
            Some(id) => Ok(self
                .images(kind, &format!("game/{id}"))
                .await?
                .unwrap_or_default()),
            None => Ok(vec![]),
        }
    }

    /// The icon to show a game with, without the user choosing: of the Steam app, or of the one game
    /// with this very title.
    pub async fn icon(&self, title: &str, steam_app_id: Option<i64>) -> Result<Option<String>> {
        let _turn = self.icons.acquire().await;
        let by_steam = match steam_app_id {
            Some(id) => {
                self.images(ArtworkKind::Icon, &format!("steam/{id}"))
                    .await?
            }
            None => None,
        };
        let icons = match by_steam {
            Some(icons) => icons,
            None => {
                let wanted = normalize(title);
                let found = self.games(title).await?;
                let mut same = (found.iter()).filter(|game| normalize(&game.name) == wanted);
                let (Some(game), None) = (same.next(), same.next()) else {
                    return Ok(None);
                };
                (self.images(ArtworkKind::Icon, &format!("game/{}", game.id)))
                    .await?
                    .unwrap_or_default()
            }
        };
        // The small copy is enough for a list, and always a PNG.
        Ok((icons.into_iter())
            .find(|icon| !icon.explicit)
            .map(|icon| icon.thumb_url))
    }

    /// `None` when SteamGridDB does not know the game.
    async fn images(&self, kind: ArtworkKind, target: &str) -> Result<Option<Vec<Artwork>>> {
        let (collection, filter) = match kind {
            ArtworkKind::Cover => ("grids", ("dimensions", "600x900,342x482,660x930")),
            ArtworkKind::Hero => ("heroes", ("dimensions", "1920x620,3840x1240,1600x650")),
            // Icons come in every size; what counts is a format Windows reads.
            ArtworkKind::Icon => ("icons", ("mimes", "image/png,image/vnd.microsoft.icon")),
        };
        let images: Option<Vec<Image>> = self
            .get(
                self.http
                    .get(format!("{}/{collection}/{target}", self.api))
                    .query(&[filter, ("types", "static")]),
            )
            .await?;
        Ok(images.map(|images| {
            images
                .into_iter()
                .map(|image| Artwork {
                    url: image.url,
                    thumb_url: image.thumb,
                    explicit: image.nsfw,
                })
                .collect()
        }))
    }

    pub async fn games(&self, title: &str) -> Result<Vec<ArtworkGame>> {
        let mut url = Url::parse(&format!("{}/search/autocomplete", self.api))
            .map_err(|e| Error::upstream(NAME, e.to_string()))?;
        // The title is a path segment here, so it needs path escaping.
        if let Ok(mut segments) = url.path_segments_mut() {
            segments.push(title);
        }
        let games: Option<Vec<FoundGame>> = self.get(self.http.get(url)).await?;
        Ok(games
            .unwrap_or_default()
            .into_iter()
            .map(|game| ArtworkGame {
                id: game.id,
                name: game.name,
                year: game
                    .release_date
                    .and_then(|seconds| DateTime::from_timestamp(seconds, 0))
                    .map(|date| date.year()),
            })
            .collect())
    }

    async fn get<T: DeserializeOwned>(&self, request: RequestBuilder) -> Result<Option<T>> {
        let key = self.key.as_ref().ok_or(Error::NotConfigured(NAME))?;
        let reply: Option<Reply<T>> = fetch_known(NAME, request.bearer_auth(key)).await?;
        Ok(reply.map(|reply| reply.data))
    }
}
