//! The public store: search, details, prices and the page of a game.

use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

use chrono::{DateTime, NaiveDate};
use serde::Deserialize;
use serde_json::{Value, json};
use uroboros_shared::{
    AccountList, PageArt, PlatformGame, Provider, Reviews, Screenshot, SearchResult, Showcase,
    StoreOffer, StorePrice,
};

use super::{ASSET_BASE, DETAILS_CHUNK, Envelope, NAME, Steam};
use crate::{
    error::{Error, Result},
    integrations::fetch_json,
};

/// What the user reads is in Portuguese, as Steam calls it.
pub(super) const STORE_LANGUAGE: &str = "brazilian";
const SHOWN_TAGS: usize = 8;
/// Ids per price request. The store answers for this many at once.
const PRICE_CHUNK: usize = 100;
/// Prices change with sales, which start and end on the hour at the earliest.
const PRICE_LIFETIME: Duration = Duration::from_secs(60 * 60);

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
struct StoreItems {
    #[serde(default)]
    store_items: Vec<StoreItem>,
}

#[derive(Deserialize)]
pub(super) struct StoreItem {
    pub(super) appid: Option<i64>,
    pub(super) name: Option<String>,
    /// What the store sells it as: a game, a demo, software, a video, a soundtrack...
    #[serde(rename = "type")]
    kind: Option<u8>,
    basic_info: Option<BasicInfo>,
    pub(super) assets: Option<Assets>,
    release: Option<Release>,
    screenshots: Option<Screenshots>,
    reviews: Option<ReviewSummaries>,
    #[serde(default)]
    tags: Vec<TagWeight>,
    #[serde(default)]
    pub(super) is_free: bool,
    /// What the store warns about, as ids of its own.
    #[serde(default)]
    content_descriptorids: Vec<i64>,
    /// The game by itself, without extras. Absent when it is free or has no price yet.
    best_purchase_option: Option<PurchaseOption>,
}

#[derive(Deserialize)]
struct PurchaseOption {
    formatted_final_price: Option<String>,
    /// Only while there is a discount.
    formatted_original_price: Option<String>,
    #[serde(default)]
    discount_pct: u8,
}

#[derive(Deserialize)]
struct Screenshots {
    #[serde(default)]
    all_ages_screenshots: Vec<StoreScreenshot>,
    #[serde(default)]
    mature_content_screenshots: Vec<StoreScreenshot>,
}

#[derive(Deserialize)]
struct StoreScreenshot {
    filename: String,
    /// Its place among all of them, mature ones included.
    #[serde(default)]
    ordinal: i64,
}

#[derive(Deserialize)]
struct ReviewSummaries {
    summary_filtered: Option<ReviewSummary>,
}

#[derive(Deserialize)]
struct ReviewSummary {
    #[serde(default)]
    review_count: u32,
    #[serde(default)]
    percent_positive: u8,
    review_score_label: Option<String>,
}

#[derive(Deserialize)]
struct TagWeight {
    tagid: i64,
}

#[derive(Deserialize)]
struct TagList {
    #[serde(default)]
    tags: Vec<Tag>,
}

#[derive(Deserialize)]
struct Tag {
    tagid: i64,
    name: String,
}

#[derive(Deserialize)]
struct BasicInfo {
    short_description: Option<String>,
    #[serde(default)]
    developers: Vec<Company>,
    #[serde(default)]
    publishers: Vec<Company>,
}

#[derive(Deserialize)]
struct Company {
    name: String,
}

#[derive(Deserialize)]
pub(super) struct Assets {
    pub(super) asset_url_format: Option<String>,
    pub(super) header: Option<String>,
    /// Only of newer games.
    pub(super) header_2x: Option<String>,
    pub(super) library_capsule: Option<String>,
    pub(super) library_capsule_2x: Option<String>,
    pub(super) library_hero: Option<String>,
    pub(super) library_hero_2x: Option<String>,
}

#[derive(Deserialize)]
struct Release {
    steam_release_date: Option<i64>,
    /// Set (non-zero) when the game came out elsewhere before Steam.
    original_release_date: Option<i64>,
    #[serde(default)]
    is_coming_soon: bool,
    /// How much of `steam_release_date` the store shows for a game not out yet: `date_full`,
    /// `date_month`, `date_quarter`, `date_year`, or `text_comingsoon` and `text_tba` when the
    /// date means nothing yet.
    coming_soon_display: Option<String>,
}

#[derive(Deserialize)]
struct AppDetails {
    #[serde(default)]
    success: bool,
    /// An object, or an empty array when the filtered fields are all missing.
    #[serde(default)]
    data: Value,
}

#[derive(Deserialize)]
struct PriceOverview {
    currency: String,
    initial: i64,
    #[serde(rename = "final")]
    current: i64,
    #[serde(default)]
    discount_percent: u8,
    /// Empty when there is no discount.
    #[serde(default)]
    initial_formatted: String,
    final_formatted: String,
}

impl PriceOverview {
    fn into_price(self, steam_app_id: i64) -> StorePrice {
        let initial_formatted = if self.initial_formatted.is_empty() {
            self.final_formatted.clone()
        } else {
            self.initial_formatted
        };
        StorePrice {
            steam_app_id,
            currency: self.currency,
            initial: self.initial,
            current: self.current,
            discount_percent: self.discount_percent,
            initial_formatted,
            current_formatted: self.final_formatted,
        }
    }
}

impl Steam {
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
        let items = self.store_items(app_ids).await?;
        let mut by_id: HashMap<i64, SearchResult> = items
            .into_iter()
            .filter_map(|item| Some((item.appid?, item.into_result()?)))
            .collect();
        Ok(app_ids.iter().filter_map(|id| by_id.remove(id)).collect())
    }

    /// Newer games keep their art under a hashed path, so the plain address is a 404 for them.
    /// The store says where each one is. A game the store does not answer for keeps the plain
    /// address, which is right for most older games.
    ///
    /// The store also says what each app is, and Steam lists software the user owns among the
    /// games: what the store sells as something else is left out.
    pub(super) async fn use_store(&self, games: &mut Vec<PlatformGame>) {
        let ids: Vec<i64> = games
            .iter()
            .filter(|game| game.list != AccountList::Wishlist)
            .filter_map(|game| game.external_id.parse().ok())
            .collect();
        // The banner and the box art of each.
        let mut art: HashMap<String, (String, Option<String>)> = HashMap::new();
        let mut not_games: HashSet<String> = HashSet::new();
        for chunk in ids.chunks(DETAILS_CHUNK) {
            let Ok(items) = self.store_items(chunk).await else {
                continue;
            };
            not_games.extend(
                (items.iter())
                    .filter(|item| !item.is_game())
                    .filter_map(|item| Some(item.appid?.to_string())),
            );
            art.extend(items.into_iter().filter_map(|item| {
                Some((item.appid?.to_string(), (item.banner()?, item.cover())))
            }));
        }
        for game in games.iter_mut() {
            if let Some((banner, cover)) = art.remove(&game.external_id) {
                game.image_url = Some(banner);
                // `None` where the store has no box art: the banner is shown, not a missing image.
                game.cover_url = cover;
            }
        }
        games.retain(|game| !not_games.contains(&game.external_id));
    }

    pub(super) async fn store_items(&self, app_ids: &[i64]) -> Result<Vec<StoreItem>> {
        if app_ids.is_empty() {
            return Ok(vec![]);
        }
        self.browse(json!({
            "ids": app_ids.iter().map(|id| json!({ "appid": id })).collect::<Vec<_>>(),
            "context": { "language": "english", "country_code": "US" },
            "data_request": {
                "include_assets": true,
                "include_release": true,
                "include_basic_info": true,
            },
        }))
        .await
    }

    pub(super) async fn browse(&self, input: Value) -> Result<Vec<StoreItem>> {
        let reply: Envelope<StoreItems> = fetch_json(
            NAME,
            self.http
                .get(format!("{}/IStoreBrowseService/GetItems/v1", self.api))
                .query(&[("input_json", input.to_string())]),
        )
        .await?;
        Ok(reply.response.store_items)
    }

    /// What the library of Steam draws the page of an app with. The store names its banner but not
    /// its logo, which is always at the same address when there is one.
    pub async fn library_art(&self, app_id: i64) -> Result<PageArt> {
        let items = self.store_items(&[app_id]).await?;
        let hero_url = items.first().and_then(|item| {
            let assets = item.assets.as_ref()?;
            item.asset(
                assets
                    .library_hero_2x
                    .as_ref()
                    .or(assets.library_hero.as_ref()),
            )
        });
        let mut logo_url = None;
        for file in ["logo_2x.png", "logo.png"] {
            let path = format!("steam/apps/{app_id}/{file}");
            let answer = (self.http.head(format!("{}/{path}", self.files)).send())
                .await
                .map_err(|error| Error::http(NAME, error))?;
            if answer.status().is_success() {
                logo_url = Some(format!("{ASSET_BASE}/{path}"));
                break;
            }
        }
        Ok(PageArt { logo_url, hero_url })
    }

    /// The page of an app, in Portuguese where the store has it. `None` when it is not listed.
    pub async fn showcase(&self, app_id: i64) -> Result<Option<Showcase>> {
        let items = self
            .browse(json!({
                "ids": [{ "appid": app_id }],
                "context": {
                    "language": STORE_LANGUAGE,
                    "country_code": self.country.to_uppercase(),
                },
                "data_request": {
                    "include_assets": true,
                    "include_release": true,
                    "include_basic_info": true,
                    "include_screenshots": true,
                    "include_reviews": true,
                    "include_tag_count": SHOWN_TAGS,
                },
            }))
            .await?;
        let Some(item) = items.into_iter().find(|item| item.name.is_some()) else {
            return Ok(None);
        };
        let tags = self.tag_names(&item.tags).await;
        Ok(Some(item.into_showcase(tags)))
    }

    /// A page without tags is better than no page, so a failure only leaves them out.
    async fn tag_names(&self, tags: &[TagWeight]) -> Vec<String> {
        if tags.is_empty() {
            return vec![];
        }
        let mut names = self.tags.lock().await;
        if names.is_empty() {
            let reply: Result<Envelope<TagList>> = fetch_json(
                NAME,
                self.http
                    .get(format!("{}/IStoreService/GetTagList/v1/", self.api))
                    .query(&[("language", STORE_LANGUAGE)]),
            )
            .await;
            match reply {
                Ok(reply) => {
                    let tags = reply.response.tags.into_iter();
                    names.extend(tags.map(|tag| (tag.tagid, tag.name)));
                }
                Err(error) => tracing::warn!(%error, "could not read the names of the Steam tags"),
            }
        }
        let known = tags.iter().filter_map(|tag| names.get(&tag.tagid));
        known.cloned().collect()
    }

    /// Current prices in the store of `STEAM_COUNTRY`. Free games, and games the store does not
    /// sell, are left out. Answers are kept for a while, since the store limits how often it
    /// may be asked. A part of the list the store refuses only goes without prices.
    pub async fn prices(&self, app_ids: &[i64]) -> Result<Vec<StorePrice>> {
        let missing: Vec<i64> = {
            let mut cached = self.prices.lock().await;
            cached.retain(|_, (fetched, _)| fetched.elapsed() < PRICE_LIFETIME);
            let mut seen = HashSet::new();
            app_ids
                .iter()
                .copied()
                .filter(|id| !cached.contains_key(id) && seen.insert(*id))
                .collect()
        };
        // The cache is not held while the store answers, which for a long wishlist takes a
        // while: the price of a single game asked meanwhile would wait for all of it.
        let mut failure = None;
        let mut answered = false;
        for chunk in missing.chunks(PRICE_CHUNK) {
            match self.price_chunk(chunk).await {
                Ok(found) => {
                    answered = true;
                    let now = Instant::now();
                    let mut cached = self.prices.lock().await;
                    cached.extend(found.into_iter().map(|(id, price)| (id, (now, price))));
                }
                Err(error) => {
                    tracing::warn!(%error, ids = chunk.len(), "Steam prices not read");
                    failure = Some(error);
                }
            }
        }
        let cached = self.prices.lock().await;
        let found: Vec<StorePrice> = app_ids
            .iter()
            .filter_map(|id| cached.get(id).and_then(|(_, price)| price.clone()))
            .collect();
        // With no answer at all, an empty list would claim that nothing has a price.
        match failure {
            Some(error) if !answered && found.is_empty() => Err(error),
            _ => Ok(found),
        }
    }

    /// The prices of up to [`PRICE_CHUNK`] apps, `None` for those the store does not sell.
    async fn price_chunk(&self, chunk: &[i64]) -> Result<Vec<(i64, Option<StorePrice>)>> {
        let ids: Vec<String> = chunk.iter().map(i64::to_string).collect();
        let reply: HashMap<String, AppDetails> = fetch_json(
            NAME,
            self.http.get(format!("{}/appdetails", self.store)).query(&[
                ("appids", ids.join(",").as_str()),
                ("cc", self.country.as_str()),
                ("filters", "price_overview"),
            ]),
        )
        .await?;
        Ok(chunk
            .iter()
            .map(|id| {
                let price = reply
                    .get(&id.to_string())
                    .filter(|details| details.success)
                    .and_then(|details| details.data.get("price_overview"))
                    .and_then(|overview| serde_json::from_value(overview.clone()).ok())
                    .map(|overview: PriceOverview| overview.into_price(*id));
                (*id, price)
            })
            .collect())
    }
}

impl StoreItem {
    /// A game, or what is played as one: a demo, a mod or a playtest. Without a type, as for an app
    /// the store no longer lists, it is taken for a game, as Steam listed it with the games.
    pub(super) fn is_game(&self) -> bool {
        // Steam's `EStoreAppType`: game, demo, mod, and beta (a playtest).
        const PLAYED: [u8; 4] = [0, 1, 2, 12];
        self.kind.is_none_or(|kind| PLAYED.contains(&kind))
    }

    pub(super) fn asset(&self, file: Option<&String>) -> Option<String> {
        let format = self.assets.as_ref()?.asset_url_format.as_ref()?;
        Some(format!(
            "{ASSET_BASE}/{}",
            format.replace("${FILENAME}", file?)
        ))
    }

    pub(super) fn is_coming_soon(&self) -> bool {
        (self.release.as_ref()).is_some_and(|release| release.is_coming_soon)
    }

    /// Whether the store says its art may be sexual.
    pub(super) fn is_explicit(&self) -> bool {
        // "Adult Only Sexual Content" and "Frequent Nudity or Sexual Content".
        const SEXUAL: [i64; 2] = [3, 4];
        self.content_descriptorids
            .iter()
            .any(|id| SEXUAL.contains(id))
    }

    pub(super) fn offer(&self) -> Option<StoreOffer> {
        let option = self.best_purchase_option.as_ref()?;
        let current = option.formatted_final_price.clone()?;
        Some(StoreOffer {
            discount_percent: option.discount_pct,
            initial_formatted: (option.formatted_original_price.clone())
                .unwrap_or_else(|| current.clone()),
            current_formatted: current,
        })
    }

    fn release_date(&self) -> Option<NaiveDate> {
        let release = self.release.as_ref()?;
        let seconds = release
            .original_release_date
            .filter(|seconds| *seconds > 0)
            .or(release.steam_release_date)?;
        DateTime::from_timestamp(seconds, 0).map(|date| date.date_naive())
    }

    /// When the game comes out, no more precise than the store shows it. A game not out yet keeps
    /// only the part of its date the store displays; one shown as "coming soon" has none.
    pub(super) fn release(&self) -> Option<uroboros_shared::Release> {
        use uroboros_shared::{DatePrecision, Release};
        let release = self.release.as_ref()?;
        if !release.is_coming_soon {
            return self.release_date().map(Release::on);
        }
        let precision = match release.coming_soon_display.as_deref() {
            Some("date_full") | None => DatePrecision::Day,
            Some("date_month") => DatePrecision::Month,
            Some("date_quarter") => DatePrecision::Quarter,
            Some("date_year") => DatePrecision::Year,
            Some(_) => return Some(Release::coming()),
        };
        let date = release
            .steam_release_date
            .filter(|seconds| *seconds > 0)
            .and_then(|seconds| DateTime::from_timestamp(seconds, 0));
        Some(match date {
            Some(date) => Release::within(date.date_naive(), precision),
            None => Release::coming(),
        })
    }

    fn into_showcase(self, tags: Vec<String>) -> Showcase {
        let release_date = self.release_date();
        let hero_url = self.asset(self.assets.as_ref().and_then(|a| a.library_hero.as_ref()));
        let names = |companies: Vec<Company>| companies.into_iter().map(|c| c.name).collect();
        let (summary, developers, publishers) = match self.basic_info {
            Some(info) => (
                info.short_description.filter(|text| !text.is_empty()),
                names(info.developers),
                names(info.publishers),
            ),
            None => Default::default(),
        };
        let mut screenshots: Vec<(i64, Screenshot)> = Vec::new();
        if let Some(found) = self.screenshots {
            for (explicit, list) in [
                (false, found.all_ages_screenshots),
                (true, found.mature_content_screenshots),
            ] {
                screenshots.extend(list.into_iter().map(|shot| {
                    let url = format!("{ASSET_BASE}/{}", shot.filename);
                    let thumb_url = url.replacen(".jpg", ".600x338.jpg", 1);
                    let shown = Screenshot {
                        url,
                        thumb_url,
                        explicit,
                    };
                    (shot.ordinal, shown)
                }));
            }
        }
        screenshots.sort_by_key(|(ordinal, _)| *ordinal);
        Showcase {
            summary,
            release_date,
            developers,
            publishers,
            tags,
            reviews: self
                .reviews
                .and_then(|reviews| reviews.summary_filtered)
                .filter(|summary| summary.review_count > 0)
                .and_then(|summary| {
                    Some(Reviews {
                        label: summary.review_score_label?,
                        percent_positive: summary.percent_positive,
                        count: summary.review_count,
                    })
                }),
            screenshots: screenshots.into_iter().map(|(_, shot)| shot).collect(),
            hero_url,
        }
    }

    /// The wide art, which the store shows the game with.
    pub(super) fn banner(&self) -> Option<String> {
        let assets = self.assets.as_ref()?;
        self.asset(assets.header_2x.as_ref().or(assets.header.as_ref()))
    }

    /// The box art.
    pub(super) fn cover(&self) -> Option<String> {
        let assets = self.assets.as_ref()?;
        self.asset(
            assets
                .library_capsule_2x
                .as_ref()
                .or(assets.library_capsule.as_ref()),
        )
    }

    fn into_result(self) -> Option<SearchResult> {
        let hero = self.assets.as_ref().and_then(|a| a.library_hero.as_ref());
        let release_date = self.release_date();
        Some(SearchResult {
            provider: Provider::Steam,
            external_id: self.appid?.to_string(),
            alternative_titles: vec![],
            cover_url: self.cover(),
            cover_explicit: false,
            hero_url: self.asset(hero),
            release_date,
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
