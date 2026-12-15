//! JAST Store (once JAST USA) through the API its own site uses, which is not documented. It has no
//! keys for programs, so the app signs in as the user.

use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::NaiveDate;
use futures_util::future::join_all;
use reqwest::{Client, RequestBuilder, StatusCode};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use tokio::sync::Mutex;
use uroboros_shared::{
    AccountList, DownloadLink, Platform, PlatformGame, Release, Screenshot, ShelfKind, Showcase,
    Store, StoreFile, StoreFileId, StoreFileKind, StoreItem, StoreOffer, StoreShelf,
};

use super::{
    AccountGames, fetch_json, fetch_known, read_known,
    shelves::{Shelves, gather},
};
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
/// The kinds of picture the store keeps of a product, best cover first. The library capsule is the
/// 600×900 box art; the vertical capsule is smaller, and the main one is wide.
const COVERS: [&str; 3] = [
    "PRODUCT_LIBRARY_CAPSULE",
    "PRODUCT_VERTICAL_CAPSULE",
    "PRODUCT_MAIN_CAPSULE",
];
/// The same for a place that takes a wide picture.
const WIDE: [&str; 2] = ["PRODUCT_MAIN_CAPSULE", "PRODUCT_BACKGROUND"];
/// The lists of the first page of the store, by how its catalogue is asked for them, in the order
/// they are shown.
const SHELVES: [(ShelfKind, &[(&str, &str)]); 7] = [
    (ShelfKind::Featured, &[("catalogCode", "featured")]),
    (ShelfKind::Deals, &[("sale", "true"), ("sort", "featured")]),
    (ShelfKind::Hot, &[("catalogCode", "hot-this-week")]),
    (ShelfKind::TopSellers, &[("catalogCode", "bestsellers")]),
    (ShelfKind::NewReleases, &[("catalogCode", "newly-released")]),
    (ShelfKind::Upcoming, &[("catalogCode", "upcoming")]),
    (ShelfKind::HighlyRated, &[("catalogCode", "highly-rated")]),
];
/// Products asked of each list. More than are shown, for the user may have many of them.
const LISTED: &str = "40";
/// Wishes asked at once, as many as the site asks.
const WISHES_PAGE: usize = 100;
/// The site of the store, for the pages of its products.
const SITE: &str = "https://jaststore.com/en/games";
/// Where the pictures of a product page are, by their path. Their cuts in `media/cache` are WebP
/// sent as JPEG, and smaller than the screen.
const IMAGES: &str = "https://miyuki.jast.moe/media/image/";

pub struct Jast {
    http: Client,
    base: String,
    account: Option<JastAccount>,
    token: Mutex<Option<String>>,
    /// What only the list of games tells of each, by game id.
    owned: Mutex<HashMap<i64, Owned>>,
    shelves: Shelves,
}

#[derive(Debug, Clone, Default)]
struct Owned {
    /// The files are listed by the id of the game in one language.
    translation: Option<i64>,
    /// The page of the product in the store.
    product_code: Option<String>,
}

impl Jast {
    pub fn new(http: Client, base: String, account: Option<JastAccount>) -> Self {
        Self {
            http,
            base,
            account,
            token: Mutex::default(),
            owned: Mutex::default(),
            shelves: Shelves::default(),
        }
    }

    pub fn is_configured(&self) -> bool {
        self.account.is_some()
    }

    /// Every game bought and every one wished for. The games bought matter more: when only the
    /// wishlist fails, they still come, and the wishes kept from before stay.
    pub async fn account_games(&self) -> Result<AccountGames> {
        let mut games = self.library().await?;
        let wishlist_error = match self.wishlist().await {
            Ok(wishes) => {
                games.extend(wishes);
                None
            }
            Err(error) => Some(error.to_string()),
        };
        Ok(AccountGames {
            wishlist_error,
            ..AccountGames::from(games)
        })
    }

    /// The wishlist, by the code of each product: a wish was never bought, so it has no game id.
    /// The codes have letters and the ids of games do not, so the two never meet.
    async fn wishlist(&self) -> Result<Vec<PlatformGame>> {
        let mut wishes = Vec::new();
        for page in 1..=MAX_PAGES {
            let request = || {
                self.http
                    .get(format!("{}/shop/wishlists", self.base))
                    .query(&[
                        ("localeCode", "en_US"),
                        ("limit", &WISHES_PAGE.to_string()),
                        ("page", &page.to_string()),
                        ("sort", "product_name_asc"),
                    ])
            };
            // An account that never wished for anything has no wishlist at all.
            let Some(found) = self.read::<Wishes>(request).await? else {
                break;
            };
            let listed = found.products.len();
            wishes.extend(found.products.into_iter().filter_map(Wished::into_game));
            if listed < WISHES_PAGE || page as usize * WISHES_PAGE >= found.total {
                break;
            }
        }
        Ok(wishes)
    }

    /// Every game bought. Merchandise is left out: it has no game to download.
    async fn library(&self) -> Result<Vec<PlatformGame>> {
        let mut games: BTreeMap<i64, PlatformGame> = BTreeMap::new();
        let mut owned: HashMap<i64, Owned> = HashMap::new();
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
                let known = owned.entry(id).or_default();
                if known.translation.is_none() {
                    known.translation = product.game.and_then(|game| game.translation());
                }
                if known.product_code.is_none() {
                    known.product_code = product.variant.product_code.clone();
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
        *self.owned.lock().await = owned;
        Ok(games.into_values().collect())
    }

    /// The page of the store of a game bought there: what it says, when it came out, who made it
    /// and its pictures. Public, so it needs no sign-in, but only the list of games tells the
    /// product of a game.
    pub async fn showcase(&self, game_id: i64) -> Result<Option<Showcase>> {
        let Some(code) = self
            .owned(game_id)
            .await?
            .and_then(|owned| owned.product_code)
        else {
            return Ok(None);
        };
        self.product_showcase(&code).await
    }

    /// The same, of any product by its code.
    pub async fn product_showcase(&self, code: &str) -> Result<Option<Showcase>> {
        let request = self
            .http
            .get(format!("{}/shop/products/{code}", self.base))
            .query(&[("localeCode", "en_US")]);
        let product: Option<StoreProduct> = fetch_known(PROVIDER, request).await?;
        Ok(product.map(StoreProduct::into_showcase))
    }

    /// The codes of the products bought, as far as the list of games was read.
    pub async fn owned_products(&self) -> HashSet<String> {
        self.bought().await.into_keys().collect()
    }

    /// The game of each product bought, by its code, as far as the list of games was read.
    pub async fn bought(&self) -> HashMap<String, i64> {
        let owned = self.owned.lock().await;
        (owned.iter())
            .filter_map(|(id, game)| Some((game.product_code.clone()?, *id)))
            .collect()
    }

    /// The products whose name has `phrase`, most relevant first, in reais. Public, as the shelves
    /// are, and never kept: each search asks the store.
    pub async fn search(&self, phrase: &str) -> Result<Vec<StoreItem>> {
        self.catalogue(&[("phrase", phrase)]).await
    }

    /// The shelves of the store, in reais. Read again after a while, and public: they need no
    /// sign-in.
    pub async fn shelves(&self) -> Result<Vec<StoreShelf>> {
        let read = || async {
            let lists = SHELVES.map(|(kind, filters)| self.shelf(kind, filters));
            gather(PROVIDER, join_all(lists).await)
        };
        self.shelves.get_or_read(read).await
    }

    async fn shelf(&self, kind: ShelfKind, filters: &[(&str, &str)]) -> Result<StoreShelf> {
        let items = self.catalogue(filters).await?;
        Ok(StoreShelf { kind, items })
    }

    /// The first products of the catalogue of the store that pass `filters`.
    async fn catalogue(&self, filters: &[(&str, &str)]) -> Result<Vec<StoreItem>> {
        let found: Catalogue = fetch_json(
            PROVIDER,
            self.http
                .get(format!("{}/shop/es", self.base))
                .query(&[
                    ("page", "1"),
                    ("limit", LISTED),
                    ("locale", "en_US"),
                    ("localeCode", "en_US"),
                    ("zone", "BRA"),
                    ("channelCode", "JASTUSA"),
                    ("currency", "BRL"),
                ])
                .query(filters),
        )
        .await?;
        Ok((found.products.into_iter())
            .filter_map(Listed::into_item)
            .collect())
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
        Ok(self
            .owned(game_id)
            .await?
            .and_then(|owned| owned.translation))
    }

    /// What the list of games says of one, read again when it does not know the game: the app
    /// opened after the last sync, or the game was bought since.
    async fn owned(&self, game_id: i64) -> Result<Option<Owned>> {
        if let Some(known) = self.owned.lock().await.get(&game_id) {
            return Ok(Some(known.clone()));
        }
        self.library().await?;
        Ok(self.owned.lock().await.get(&game_id).cloned())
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
    product_code: Option<String>,
    /// By kind and language, as `PRODUCT_LIBRARY_CAPSULE_en_US`, or an empty list.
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
        game.alternative_titles = base_title(&self.product_name).into_iter().collect();
        game.is_addition = !game.alternative_titles.is_empty();
        if let Some((url, is_explicit)) = image {
            game.image_url = Some(url);
            game.image_explicit = is_explicit;
        }
        game
    }

    /// The box art, and whether it was flagged.
    fn image(&self) -> Option<(String, bool)> {
        best_image(&self.product_images, &COVERS)
    }
}

/// A page of the wishlist. Read as the site reads it, which is all that tells its shape.
#[derive(Deserialize)]
struct Wishes {
    #[serde(default)]
    products: Vec<Wished>,
    #[serde(default)]
    total: usize,
}

/// A variant wished for, with the product it is of.
#[derive(Deserialize)]
struct Wished {
    product: Option<WishedProduct>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WishedProduct {
    code: Option<String>,
    name: Option<String>,
    /// By language, with the name in each, where `name` is missing.
    #[serde(default)]
    translations: Value,
    /// `released`, `pre_order`, or `preview` when it is only announced.
    state: Option<String>,
    /// As `2011-05-13 12:00:00`.
    release_date: Option<String>,
    /// As a product page has them, or by kind as the catalogue has them.
    #[serde(default)]
    images: Value,
}

impl WishedProduct {
    fn name(&self) -> Option<String> {
        let translated = |translation: &Value| translation["name"].as_str().map(str::to_owned);
        let translations = &self.translations;
        let first = match translations {
            Value::Object(by_language) => by_language.values().next(),
            Value::Array(all) => (all.iter())
                .find(|translation| translation["locale"] == "en_US")
                .or(all.first()),
            _ => None,
        };
        (self.name.clone())
            .or_else(|| translated(&translations["en_US"]))
            .or_else(|| translated(first?))
            .filter(|name| !name.trim().is_empty())
    }

    fn release(&self) -> Option<Release> {
        let date = (self.release_date.as_deref())
            .and_then(|date| NaiveDate::parse_from_str(date.get(..10)?, "%Y-%m-%d").ok());
        match (self.state.as_deref(), date) {
            // What is only announced has no date yet, whatever it says.
            (Some("preview"), _) | (Some("pre_order"), None) => Some(Release::coming()),
            (_, date) => date.map(Release::on),
        }
    }
}

impl Wished {
    fn into_game(self) -> Option<PlatformGame> {
        let product = self.product?;
        let name = product.name()?;
        let mut game = PlatformGame::new(Platform::Jast, product.code.clone()?, clean_title(&name));
        game.list = AccountList::Wishlist;
        game.system = Some("PC".into());
        game.alternative_titles = base_title(&name).into_iter().collect();
        game.is_addition = !game.alternative_titles.is_empty();
        game.release = product.release();
        let cover = picture(&product.images, &COVERS[..2]);
        let wide = picture(&product.images, &WIDE);
        game.image_explicit = cover
            .as_ref()
            .or(wide.as_ref())
            .is_some_and(|(_, flag)| *flag);
        game.cover_url = cover.map(|(url, _)| url);
        game.image_url = wide.map(|(url, _)| url);
        Some(game)
    }
}

/// The best picture of a product of the first of `kinds` it has, and whether it was flagged. A
/// product page lists them with a path; the catalogue keeps them by kind and language.
fn picture(images: &Value, kinds: &[&str]) -> Option<(String, bool)> {
    let Value::Array(images) = images else {
        // Only of these kinds: a wide picture would be a poor box art.
        let wanted: serde_json::Map<String, Value> = (images.as_object()?.iter())
            .filter(|(key, _)| kinds.iter().any(|kind| key.starts_with(kind)))
            .map(|(key, image)| (key.clone(), image.clone()))
            .collect();
        return best_image(&Value::Object(wanted), kinds);
    };
    let rank = |image: &&Value| {
        let kind = image["type"].as_str()?;
        kinds.iter().position(|wanted| kind.starts_with(wanted))
    };
    let image = (images.iter())
        .filter(|image| rank(image).is_some())
        .min_by_key(rank)?;
    let url = match image["path"].as_str() {
        Some(path) => format!("{IMAGES}{path}"),
        None => whole_image(image)?.to_owned(),
    };
    Some((url, image["matureContent"].as_bool().unwrap_or(false)))
}

/// The best picture of a product, and whether it was flagged: of the first of `kinds` it has, in
/// English when there is more than one language, whole rather than in one of the cuts the store also
/// keeps.
fn best_image(images: &Value, kinds: &[&str]) -> Option<(String, bool)> {
    let rank = |key: &str| {
        let kind = kinds
            .iter()
            .position(|kind| key.starts_with(kind))
            .unwrap_or(kinds.len());
        (kind, !key.ends_with("_en_US"))
    };
    let (_, image, url) = images
        .as_object()?
        .iter()
        .filter_map(|(key, image)| Some((key, image, whole_image(image)?)))
        .min_by_key(|(key, _, _)| rank(key))?;
    let is_explicit = image["matureContent"].as_bool().unwrap_or(false);
    Some((url.to_owned(), is_explicit))
}

/// The picture as it was sent to the store, or the largest cut when it is missing.
fn whole_image(image: &Value) -> Option<&str> {
    [
        &image["url"],
        &image["thumbnails"]["tall"],
        &image["thumbnails"]["main"],
    ]
    .into_iter()
    .find_map(|url| url.as_str().filter(|url| url.starts_with("https://")))
}

/// A list of the store.
#[derive(Deserialize)]
struct Catalogue {
    #[serde(default)]
    products: Vec<Listed>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Listed {
    code: Option<String>,
    name: Option<String>,
    /// `released`, `pre_order`, or `preview` when it is only announced.
    state: Option<String>,
    /// In cents, like the original one.
    price: Option<i64>,
    original_price: Option<i64>,
    /// In percent, with decimals.
    discount: Option<f64>,
    is_free: Option<bool>,
    app_id: Option<i64>,
    /// By language. An empty one comes as a list, so it is read by hand, as are the images.
    #[serde(default)]
    url_slugs: Value,
    #[serde(default)]
    product_images: Value,
}

impl Listed {
    /// `None` for a product the store does not say enough of to have a page.
    fn into_item(self) -> Option<StoreItem> {
        let app = self.app_id?;
        let url = match self.url_slugs["en_US"].as_str() {
            Some(slug) => format!("{SITE}/{app}/{slug}"),
            None => format!("{SITE}/{app}"),
        };
        let is_free = self.is_free.unwrap_or(false);
        // What is only announced has a price that stands in for the real one, and no date.
        let is_announced = self.state.as_deref() == Some("preview");
        let is_coming = is_announced || self.state.as_deref() == Some("pre_order");
        let price = self.price.filter(|_| !is_free && !is_announced);
        let offer = price.map(|price| StoreOffer {
            discount_percent: self.discount.unwrap_or(0.).round().clamp(0., 100.) as u8,
            initial_formatted: in_reais(self.original_price.unwrap_or(price)),
            current_formatted: in_reais(price),
        });
        let (image_url, image_explicit) = match best_image(&self.product_images, &WIDE) {
            Some((url, is_explicit)) => (Some(url), is_explicit),
            None => (None, false),
        };
        Some(StoreItem {
            store: Store::Jast,
            id: self.code?,
            name: clean_title(&self.name?),
            image_url,
            image_explicit,
            offer,
            is_free,
            upcoming: is_coming.then(Release::coming),
            url,
        })
    }
}

/// The store gives only the number, and the other prices of the app come written.
fn in_reais(cents: i64) -> String {
    format!("R$ {},{:02}", cents / 100, cents % 100)
}

/// The public page of a product.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoreProduct {
    short_description: Option<String>,
    description: Option<String>,
    /// As `2011-05-13 12:00:00`.
    release_date: Option<String>,
    studios: Option<Vec<Named>>,
    publishers: Option<Vec<Named>>,
    images: Option<Vec<StoreImage>>,
}

#[derive(Deserialize)]
struct Named {
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StoreImage {
    /// Empty for a screenshot; one of [`COVERS`] or `PRODUCT_BACKGROUND` otherwise.
    #[serde(rename = "type")]
    kind: Option<String>,
    path: String,
    #[serde(default)]
    mature_content: bool,
}

impl StoreProduct {
    fn into_showcase(self) -> Showcase {
        let names = |people: Option<Vec<Named>>| {
            people
                .unwrap_or_default()
                .into_iter()
                .map(|person| person.name.trim().to_owned())
                .filter(|name| !name.is_empty())
                .collect()
        };
        let summary = [self.short_description, self.description]
            .into_iter()
            .flatten()
            .map(|html| plain_text(&html))
            .find(|text| !text.is_empty());
        let images = self.images.unwrap_or_default();
        let hero_url = (images.iter())
            .find(|image| image.kind.as_deref() == Some("PRODUCT_BACKGROUND"))
            .map(|image| format!("{IMAGES}{}", image.path));
        let screenshots = images
            .into_iter()
            .filter(|image| image.kind.as_deref().is_none_or(str::is_empty))
            .map(|image| {
                let url = format!("{IMAGES}{}", image.path);
                Screenshot {
                    thumb_url: url.clone(),
                    url,
                    explicit: image.mature_content,
                }
            })
            .collect();
        Showcase {
            summary,
            release_date: self
                .release_date
                .as_deref()
                .and_then(|date| NaiveDate::parse_from_str(date.get(..10)?, "%Y-%m-%d").ok()),
            developers: names(self.studios),
            publishers: names(self.publishers),
            tags: Vec::new(),
            reviews: None,
            screenshots,
            hero_url,
        }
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

/// The game a DLC is for, as its name says: "Tokyo Necro - 18+ Content DLC" is for "Tokyo Necro".
/// The account keeps the name of the product, and the catalogue recognises the game by this one.
fn base_title(name: &str) -> Option<String> {
    let (at, separator) = [" - ", " – ", " — "]
        .into_iter()
        .filter_map(|separator| Some((name.rfind(separator)?, separator)))
        .max_by_key(|(at, _)| *at)?;
    let part = name[at + separator.len()..].to_ascii_uppercase();
    let is_addition = ["DLC", "PATCH"].iter().any(|word| part.contains(word));
    let base = clean_title(&name[..at]);
    (is_addition && !base.is_empty()).then_some(base)
}

/// The text of the store's HTML: paragraphs and breaks become lines, tags go, and the entities it
/// writes are read.
fn plain_text(html: &str) -> String {
    let mut text = String::with_capacity(html.len());
    let mut rest = html;
    while let Some(open) = rest.find('<') {
        text.push_str(&rest[..open]);
        let Some(close) = rest[open..].find('>') else {
            rest = "";
            break;
        };
        let tag = rest[open + 1..open + close].trim().to_ascii_lowercase();
        if tag.starts_with("br")
            || ["/p", "/h", "/li", "/div"]
                .iter()
                .any(|end| tag.starts_with(end))
        {
            text.push('\n');
        }
        rest = &rest[open + close + 1..];
    }
    text.push_str(rest);
    let text = decode_entities(&text);
    let mut paragraphs: Vec<String> = Vec::new();
    for line in text.lines() {
        let line = line.split_whitespace().collect::<Vec<_>>().join(" ");
        if !line.is_empty() {
            paragraphs.push(line);
        }
    }
    paragraphs.join("\n\n")
}

fn decode_entities(text: &str) -> String {
    let mut decoded = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('&') {
        decoded.push_str(&rest[..start]);
        rest = &rest[start..];
        let entity = rest
            .find(';')
            .filter(|end| *end <= 10)
            .and_then(|end| Some((entity_char(&rest[1..end])?, end)));
        match entity {
            Some((character, end)) => {
                decoded.push(character);
                rest = &rest[end + 1..];
            }
            None => {
                decoded.push('&');
                rest = &rest[1..];
            }
        }
    }
    decoded.push_str(rest);
    decoded
}

fn entity_char(name: &str) -> Option<char> {
    match name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "nbsp" => Some(' '),
        _ => {
            let number = name.strip_prefix('#')?;
            let code = match number.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => number.parse().ok()?,
            };
            char::from_u32(code)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_in_the_order_the_desktop_lays_out() {
        let kinds: Vec<_> = SHELVES.iter().map(|(kind, _)| *kind).collect();
        assert_eq!(kinds, uroboros_shared::Store::Jast.shelves());
    }

    #[test]
    fn drops_what_the_store_adds_to_the_title() {
        assert_eq!(clean_title("(Pre-Order) Yumi™ no Uta"), "Yumi no Uta");
        assert_eq!(clean_title("静寂 [PRE-ORDER]"), "静寂");
        assert_eq!(clean_title("Order of  the Moon"), "Order of the Moon");
    }

    #[test]
    fn takes_the_whole_box_art_over_other_pictures() {
        let variant = |images: Value| Variant {
            product_name: "Yumi".into(),
            game_id: Some(1),
            product_code: None,
            product_images: images,
        };
        let picture = |name: &str, mature: bool| {
            json!({
                "url": format!("https://cdn/media/image/{name}.jpg"),
                "thumbnails": { "tall": format!("https://cdn/media/cache/tall/{name}.jpg") },
                "matureContent": mature,
            })
        };
        // In the order the store sends them: the small vertical capsule comes first.
        let found = variant(json!({
            "PRODUCT_VERTICAL_CAPSULE_en_US": picture("vertical", false),
            "PRODUCT_MAIN_CAPSULE_en_US": picture("main", false),
            "PRODUCT_LIBRARY_CAPSULE_ja": picture("library-ja", false),
            "PRODUCT_LIBRARY_CAPSULE_en_US": picture("library", true),
        }));
        assert_eq!(
            found.image(),
            Some(("https://cdn/media/image/library.jpg".into(), true))
        );
        let wide_only = variant(json!({ "PRODUCT_MAIN_CAPSULE_en_US": picture("main", false) }));
        assert_eq!(
            wide_only.image(),
            Some(("https://cdn/media/image/main.jpg".into(), false))
        );
        let cut_only = variant(json!({
            "x": { "thumbnails": { "tall": "https://cdn/tall.jpg" }, "matureContent": false },
        }));
        assert_eq!(
            cut_only.image(),
            Some(("https://cdn/tall.jpg".into(), false))
        );
        assert_eq!(variant(json!([])).image(), None);
    }

    #[test]
    fn names_the_game_of_a_dlc() {
        assert_eq!(
            base_title("Tokyo Necro - 18+ Content DLC").as_deref(),
            Some("Tokyo Necro")
        );
        assert_eq!(
            base_title("Togainu no Chi –Lost Blood – DLC [Steam]").as_deref(),
            Some("Togainu no Chi –Lost Blood")
        );
        assert_eq!(
            base_title("Majikoi! Love Me Seriously! - DLC [Steam]").as_deref(),
            Some("Majikoi! Love Me Seriously!")
        );
        assert_eq!(base_title("X-Change – Complete Collection"), None);
        assert_eq!(base_title("Deus Machina Demonbane"), None);
        let dlc = Variant {
            product_name: "Majikoi! Love Me Seriously! - DLC [Steam]".into(),
            game_id: Some(1),
            product_code: None,
            product_images: Value::Null,
        };
        let dlc = dlc.into_game(2);
        assert!(dlc.is_addition, "it is never the game it is for");
        assert_eq!(dlc.alternative_titles, ["Majikoi! Love Me Seriously!"]);
    }

    #[test]
    fn reads_the_text_of_the_store_html() {
        assert_eq!(
            plain_text(
                "<p>Demonbane is an <strong>epic</strong> visual novel.&nbsp;It&#39;s long.</p>\
                 \n<h3>BEWARE</h3><p>Ages 18&amp;up<br/>only</p>"
            ),
            "Demonbane is an epic visual novel. It's long.\n\nBEWARE\n\nAges 18&up\n\nonly"
        );
        assert_eq!(plain_text("Plain & simple"), "Plain & simple");
    }
}
