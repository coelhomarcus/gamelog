//! JAST Store (once JAST USA) through the API its own site uses, which is not documented. It has no
//! keys for programs, so the app signs in as the user.

use std::collections::{BTreeMap, HashMap};

use reqwest::{Client, RequestBuilder, StatusCode};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use tokio::sync::Mutex;
use uroboros_shared::{
    AccountList, DownloadLink, Platform, PlatformGame, StoreFile, StoreFileId, StoreFileKind,
};

use super::read_known;
use crate::{
    config::JastAccount,
    error::{Error, Result},
};

const PROVIDER: &str = "JAST Store";
const PAGE_SIZE: &str = "1000";
/// A stop for an answer that never says it is the last page.
const MAX_PAGES: u32 = 50;
/// Each game has its own files per language. The first of these it was bought in is used.
const LANGUAGES: [&str; 4] = ["en_US", "ja", "zh_Hans", "zh_Hant"];
/// Compared without case: the store has written it both as `Windows` and as `windows`.
const WINDOWS: &str = "windows";

pub struct Jast {
    http: Client,
    base: String,
    account: Option<JastAccount>,
    token: Mutex<Option<String>>,
    /// The files are listed by the id of the game in one language, which only the list of games
    /// tells. By game id.
    translations: Mutex<HashMap<i64, i64>>,
}

impl Jast {
    pub fn new(http: Client, base: String, account: Option<JastAccount>) -> Self {
        Self {
            http,
            base,
            account,
            token: Mutex::default(),
            translations: Mutex::default(),
        }
    }

    pub fn is_configured(&self) -> bool {
        self.account.is_some()
    }

    /// Every game bought. Merchandise is left out: it has no game to download.
    pub async fn account_games(&self) -> Result<Vec<PlatformGame>> {
        let mut games: BTreeMap<i64, PlatformGame> = BTreeMap::new();
        let mut translations = HashMap::new();
        for page in 1..=MAX_PAGES {
            let request = || {
                self.http
                    .get(format!("{}/shop/account/user-games", self.base))
                    .query(&[
                        ("localeCode", "en_US"),
                        ("phrase", ""),
                        ("page", &page.to_string()),
                        ("itemsPerPage", PAGE_SIZE),
                    ])
            };
            // A page past the last one is a 404, and so is the first of an empty account.
            let Some(found) = self.read::<UserGames>(request).await? else {
                break;
            };
            for product in found.products {
                let Some(id) = product.variant.game_id else {
                    continue;
                };
                if let Some(translation) = product.game.and_then(|game| game.translation()) {
                    translations.insert(id, translation);
                }
                // Two editions of a game share its files.
                games
                    .entry(id)
                    .or_insert_with(|| product.variant.into_game(id));
            }
            if page >= found.pages {
                break;
            }
        }
        *self.translations.lock().await = translations;
        Ok(games.into_values().collect())
    }

    /// The files of a game that run on Windows: the game first, then patches and extras.
    pub async fn files(&self, game_id: i64) -> Result<Vec<StoreFile>> {
        let Some(translation) = self.translation(game_id).await? else {
            return Err(Error::NotFound("JAST Store game"));
        };
        let request = || {
            let url = format!("{}/shop/account/game-translations/{translation}", self.base);
            self.http.get(url)
        };
        let found: Links = self
            .read(request)
            .await?
            .ok_or(Error::NotFound("JAST Store game"))?;
        Ok([
            (StoreFileKind::Game, found.game_path_links),
            (StoreFileKind::Patch, found.game_patch_links),
            (StoreFileKind::Extra, found.game_extra_links),
        ]
        .into_iter()
        .flat_map(|(kind, links)| {
            links
                .unwrap_or_default()
                .into_iter()
                .filter(Link::is_for_windows)
                .map(move |link| link.into_file(kind))
        })
        .collect())
    }

    /// The store counts the file as downloaded when asked for this.
    pub async fn link(&self, file: StoreFileId) -> Result<DownloadLink> {
        let request = || {
            self.http
                .post(format!(
                    "{}/shop/account/user-games/generate-link",
                    self.base
                ))
                .json(&json!({
                    "downloaded": true,
                    "gameId": file.game_id,
                    "gameLinkId": file.link_id,
                    "type": "default",
                }))
        };
        self.read(request)
            .await?
            .ok_or(Error::NotFound("JAST Store file"))
    }

    async fn translation(&self, game_id: i64) -> Result<Option<i64>> {
        let known = self.translations.lock().await.get(&game_id).copied();
        if known.is_some() {
            return Ok(known);
        }
        // The server restarted, or the game was bought since the last sync.
        self.account_games().await?;
        Ok(self.translations.lock().await.get(&game_id).copied())
    }

    /// Sends a request as the user, signing in when there is no token or the store no longer
    /// takes it. `None` is what the store does not know.
    async fn read<T: DeserializeOwned>(
        &self,
        request: impl Fn() -> RequestBuilder,
    ) -> Result<Option<T>> {
        let token = self.token(None).await?;
        let mut response = request()
            .bearer_auth(&token)
            .send()
            .await
            .map_err(|e| Error::http(PROVIDER, e))?;
        // It answers 403 rather than 401 to a token it does not take.
        if matches!(
            response.status(),
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN
        ) {
            let token = self.token(Some(&token)).await?;
            response = request()
                .bearer_auth(&token)
                .send()
                .await
                .map_err(|e| Error::http(PROVIDER, e))?;
        }
        read_known(PROVIDER, response).await
    }

    /// The token of the session, or a new one when it is the `refused` one.
    async fn token(&self, refused: Option<&str>) -> Result<String> {
        let account = self
            .account
            .as_ref()
            .ok_or(Error::NotConfigured(PROVIDER))?;
        // Held while signing in, so that two requests do not sign in twice.
        let mut current = self.token.lock().await;
        if let Some(token) = current.as_deref()
            && Some(token) != refused
        {
            return Ok(token.to_owned());
        }
        let response = self
            .http
            .post(format!("{}/shop/customers/token", self.base))
            .json(&json!({
                "email": account.email,
                "password": account.password,
                "remember_me": 1,
            }))
            .send()
            .await
            .map_err(|e| Error::http(PROVIDER, e))?;
        if response.status() == StatusCode::UNAUTHORIZED {
            return Err(Error::upstream(
                PROVIDER,
                "the e-mail or the password was refused (check JAST_EMAIL and JAST_PASSWORD)",
            ));
        }
        let session: Session = read_known(PROVIDER, response)
            .await?
            .ok_or_else(|| Error::upstream(PROVIDER, "HTTP 404 Not Found"))?;
        *current = Some(session.token.clone());
        Ok(session.token)
    }
}

#[derive(Deserialize)]
struct Session {
    token: String,
}

#[derive(Deserialize)]
struct UserGames {
    #[serde(default)]
    products: Vec<Product>,
    #[serde(default)]
    pages: u32,
}

#[derive(Deserialize)]
struct Product {
    game: Option<GameRef>,
    variant: Variant,
}

#[derive(Deserialize)]
struct GameRef {
    /// By language. An empty one comes as a list, so it is read by hand.
    #[serde(default)]
    translations: Value,
}

impl GameRef {
    fn translation(&self) -> Option<i64> {
        LANGUAGES
            .iter()
            .find_map(|language| self.translations.get(language)?.get("id")?.as_i64())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Variant {
    product_name: String,
    game_id: Option<i64>,
    /// By name, or an empty list.
    #[serde(default)]
    product_images: Value,
}

impl Variant {
    fn into_game(self, id: i64) -> PlatformGame {
        let image = self.image();
        let mut game = PlatformGame::new(
            Platform::Jast,
            id.to_string(),
            clean_title(&self.product_name),
        );
        game.list = AccountList::Library;
        game.system = Some("PC".into());
        if let Some((url, is_explicit)) = image {
            game.image_url = Some(url);
            game.image_explicit = is_explicit;
        }
        game
    }

    /// The box art, and whether it was flagged. The store keeps each image in several cuts.
    fn image(&self) -> Option<(String, bool)> {
        let images: Vec<&Value> = self.product_images.as_object()?.values().collect();
        let cuts: [fn(&Value) -> &Value; 4] = [
            |image| &image["thumbnails"]["tall"],
            |image| &image["thumbnails"]["tallCatalog"],
            |image| &image["thumbnails"]["main"],
            |image| &image["url"],
        ];
        cuts.iter().find_map(|cut| {
            images.iter().find_map(|image| {
                let url = cut(image)
                    .as_str()
                    .filter(|url| url.starts_with("https://"))?;
                let is_explicit = image["matureContent"].as_bool().unwrap_or(false);
                Some((url.to_owned(), is_explicit))
            })
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Links {
    game_path_links: Option<Vec<Link>>,
    game_patch_links: Option<Vec<Link>>,
    game_extra_links: Option<Vec<Link>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Link {
    game_id: i64,
    game_link_id: i64,
    label: Option<String>,
    platforms: Option<Vec<String>>,
    version: Option<String>,
}

impl Link {
    /// Extras such as soundtracks may name no system at all.
    fn is_for_windows(&self) -> bool {
        self.platforms.as_ref().is_none_or(|names| {
            names.is_empty()
                || names
                    .iter()
                    .any(|name| name.trim().eq_ignore_ascii_case(WINDOWS))
        })
    }

    fn into_file(self, kind: StoreFileKind) -> StoreFile {
        let text = |value: Option<String>| {
            value
                .map(|text| text.trim().to_owned())
                .filter(|text| !text.is_empty())
        };
        StoreFile {
            kind,
            id: StoreFileId {
                game_id: self.game_id,
                link_id: self.game_link_id,
            },
            label: text(self.label).unwrap_or_default(),
            version: text(self.version),
        }
    }
}

/// Without what the store adds to the name of the game.
fn clean_title(name: &str) -> String {
    let mut title = name.replace(['™', '®'], "");
    for mark in ["[PRE-ORDER]", "( PRE-ORDER)", "(PRE-ORDER)"] {
        // Only ASCII changes case, so the position is the same in both texts.
        while let Some(at) = title.to_ascii_uppercase().find(mark) {
            title.replace_range(at..at + mark.len(), "");
        }
    }
    title.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_what_the_store_adds_to_the_title() {
        assert_eq!(clean_title("(Pre-Order) Yumi™ no Uta"), "Yumi no Uta");
        assert_eq!(clean_title("静寂 [PRE-ORDER]"), "静寂");
        assert_eq!(clean_title("Order of  the Moon"), "Order of the Moon");
    }

    #[test]
    fn takes_the_box_art_over_other_cuts() {
        let variant = |images: Value| Variant {
            product_name: "Yumi".into(),
            game_id: Some(1),
            product_images: images,
        };
        let found = variant(json!({
            "a": { "url": "https://cdn/full.jpg", "matureContent": false },
            "b": { "thumbnails": { "tall": "https://cdn/tall.jpg" }, "matureContent": true },
        }));
        assert_eq!(found.image(), Some(("https://cdn/tall.jpg".into(), true)));
        assert_eq!(variant(json!([])).image(), None);
    }
}
