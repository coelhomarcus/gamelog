//! Unofficial PlayStation Network client.
//!
//! Sony has no public API for this data, so we sign in the way the mobile app does, using the
//! `npsso` cookie the owner copies from their browser. It can break whenever Sony changes it.

use std::{
    collections::HashMap,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use chrono::{DateTime, Utc};
use futures_util::future::join_all;
use gamelog_shared::{
    AccountList, Achievement, Friend, FriendGame, Platform, PlatformGame, Presence, Screenshot,
    Showcase, TrophyGrade,
};
use reqwest::{Client, Url, header};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use tokio::sync::Mutex;

use super::{AccountGames, Profile, fetch_json};
use crate::{
    config::PlayStationCredentials,
    error::{Error, Result},
};

const NAME: &str = "PlayStation";
/// Public identifiers of the PlayStation mobile app, the same for every user.
const CLIENT_ID: &str = "09515159-7237-4370-9b40-3806e67c0891";
const CLIENT_SECRET: &str = "ucPjka5tntB2KqsP";
const REDIRECT_URI: &str = "com.scee.psxandroid.scecompcall://redirect";
const SCOPE: &str = "psn:mobile.v2.core psn:clientapp";
const PAGE_SIZE: usize = 200;
/// Store lookups running at the same time.
const STORE_REQUESTS: usize = 8;
/// Less than the hour a token is good for.
const SESSION_LIFETIME: Duration = Duration::from_secs(45 * 60);
const FRIEND_LIST_LIFETIME: Duration = Duration::from_secs(60 * 60);
/// Names and pictures hardly change, and each one costs a request.
const FRIEND_PROFILE_LIFETIME: Duration = Duration::from_secs(24 * 60 * 60);
/// Ids per request for presences. They travel in the URL.
const PRESENCES_CHUNK: usize = 100;
/// A profile that could not be read is not asked for again every minute.
const FRIEND_PROFILE_RETRY: Duration = Duration::from_secs(60 * 60);
/// Profiles read the first time, and then in each call. Sony blocks who makes more than some 300
/// requests in 15 minutes, so a long list of friends gets its names a few at a time.
const FIRST_PROFILES: usize = 80;
const MORE_PROFILES: usize = 12;
const PROFILE_REQUESTS: usize = 8;

// Queries of the PlayStation Store site. The store only answers queries it knows, by the hash of
// their text, so these must stay byte for byte as the site prints them: fields in alphabetical
// order, `__typename` everywhere and a newline at the end.
const WISHLIST_QUERY: &str = "query wcaRetrieveWishlist {
  storeWishlist {
    __typename
    id
  }
}
";
const MEDIA_FRAGMENTS: &str = "fragment ConceptMedia on Concept {
  __typename
  id
  media {
    __typename
    role
    type
    url
  }
  name
  personalizedMeta {
    __typename
    media {
      __typename
      role
      type
      url
    }
  }
}

fragment ProductMedia on Product {
  __typename
  id
  media {
    __typename
    role
    type
    url
  }
  name
  personalizedMeta {
    __typename
    media {
      __typename
      role
      type
      url
    }
  }
}

";
const PRODUCT_QUERY: &str = "query productRetrieveForMedia($productId: String!) {
  productRetrieve(productId: $productId) {
    __typename
    concept {
      __typename
      ...ConceptMedia
    }
    ...ProductMedia
  }
}
";
const CONCEPT_QUERY: &str = "query conceptRetrieveForMedia($conceptId: String!) {
  conceptRetrieve(conceptId: $conceptId) {
    __typename
    defaultProduct {
      __typename
      ...ProductMedia
    }
    ...ConceptMedia
  }
}
";

pub struct PlayStation {
    http: Client,
    auth: String,
    api: String,
    account: String,
    store: String,
    credentials: Option<PlayStationCredentials>,
    /// Sony refused the last sign-in.
    refused: AtomicBool,
    /// For the friends, who are asked about all the time. The rest signs in each time.
    social: Mutex<Social>,
}

#[derive(Default)]
struct Social {
    token: Option<(Instant, String)>,
    /// Account ids.
    friends: Option<(Instant, Vec<String>)>,
    /// `None` for one that could not be read.
    profiles: HashMap<String, (Instant, Option<Profile>)>,
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
}

#[derive(Deserialize)]
struct TitlePage {
    #[serde(default)]
    titles: Vec<Title>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Title {
    title_id: String,
    name: String,
    localized_name: Option<String>,
    image_url: Option<String>,
    category: Option<String>,
    play_duration: Option<String>,
    last_played_date_time: Option<DateTime<Utc>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TrophyPage {
    #[serde(default)]
    trophy_titles: Vec<TrophyTitle>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TrophyTitle {
    trophy_title_name: String,
    trophy_title_platform: String,
    trophy_title_icon_url: Option<String>,
    np_communication_id: String,
    progress: u8,
    last_updated_date_time: Option<DateTime<Utc>>,
}

#[derive(Deserialize)]
struct StoreReply {
    #[serde(default)]
    data: Value,
    #[serde(default)]
    errors: Vec<StoreError>,
}

#[derive(Deserialize)]
struct StoreError {
    message: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Wishlist {
    store_wishlist: Vec<WishlistItem>,
}

#[derive(Deserialize)]
struct WishlistItem {
    id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProductReply {
    product_retrieve: StoreItem,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ConceptReply {
    concept_retrieve: StoreItem,
}

#[derive(Deserialize)]
struct StoreItem {
    name: String,
    media: Option<Vec<Media>>,
}

#[derive(Deserialize)]
struct Media {
    role: Option<String>,
    #[serde(rename = "type")]
    kind: Option<String>,
    url: Option<String>,
}

impl StoreItem {
    fn into_showcase(self) -> Showcase {
        let media = self.media.unwrap_or_default().into_iter();
        Showcase {
            screenshots: media
                .filter(|media| media.role.as_deref() == Some("SCREENSHOT"))
                .filter_map(|media| media.url)
                .map(|url| Screenshot {
                    thumb_url: url.clone(),
                    url,
                    explicit: false,
                })
                .collect(),
            ..Showcase::default()
        }
    }

    fn into_game(self, id: String) -> PlatformGame {
        let mut images: Vec<Media> = self
            .media
            .unwrap_or_default()
            .into_iter()
            .filter(|media| media.kind.as_deref() == Some("IMAGE"))
            .collect();
        // `MASTER` is the square art, the same shape as the one of played games.
        images.sort_by_key(|media| media.role.as_deref() != Some("MASTER"));
        PlatformGame {
            list: AccountList::Wishlist,
            image_url: images.into_iter().find_map(|media| media.url),
            ..PlatformGame::new(Platform::Playstation, id, self.name)
        }
    }
}

impl PlayStation {
    /// `http` must not follow redirects.
    pub fn new(
        http: Client,
        auth: String,
        api: String,
        account: String,
        store: String,
        credentials: Option<PlayStationCredentials>,
    ) -> Self {
        Self {
            http,
            auth,
            api,
            account,
            store,
            credentials,
            refused: AtomicBool::new(false),
            social: Mutex::default(),
        }
    }

    pub fn is_configured(&self) -> bool {
        self.credentials.is_some()
    }

    /// Whether Sony refused the last sign-in. Only the owner can fix that, with a new `npsso`.
    pub fn is_refused(&self) -> bool {
        self.refused.load(Ordering::Relaxed)
    }

    /// Played games, then the wishlist, which comes from a more fragile source.
    pub async fn account_games(&self) -> Result<AccountGames> {
        let credentials = self
            .credentials
            .as_ref()
            .ok_or(Error::NotConfigured(NAME))?;
        let token = self.sign_in(&credentials.npsso).await?;
        let mut games = self.played_games(&token).await?;
        let mut unread_wishes = Vec::new();
        let wishlist_error = match self.wishlist(&token, &credentials.locale).await {
            Ok((wishlist, unread)) => {
                games.extend(wishlist);
                unread_wishes = unread;
                None
            }
            Err(error) => Some(error.to_string()),
        };
        Ok(AccountGames {
            games,
            unread_wishes,
            wishlist_error,
            family_error: None,
        })
    }

    /// The pictures the store has of a wished game. It says nothing else about it.
    pub async fn showcase(&self, store_id: &str) -> Result<Showcase> {
        let credentials = self
            .credentials
            .as_ref()
            .ok_or(Error::NotConfigured(NAME))?;
        let token = self.sign_in(&credentials.npsso).await?;
        let item = self
            .store_item(store_id, &token, &credentials.locale)
            .await?;
        Ok(item.into_showcase())
    }

    /// The games of the wishlist, and the ids of the ones the store did not describe.
    async fn wishlist(
        &self,
        token: &str,
        locale: &str,
    ) -> Result<(Vec<PlatformGame>, Vec<String>)> {
        let list: Wishlist = self
            .store_query(
                "wcaRetrieveWishlist",
                WISHLIST_QUERY,
                json!({}),
                token,
                locale,
            )
            .await?;
        let mut games = Vec::new();
        let mut unread = Vec::new();
        let mut failure = None;
        for chunk in list.store_wishlist.chunks(STORE_REQUESTS) {
            let lookups: Vec<_> = chunk
                .iter()
                .map(|item| self.store_item(&item.id, token, locale))
                .collect();
            for (item, found) in chunk.iter().zip(join_all(lookups).await) {
                match found {
                    Ok(found) => games.push(found.into_game(item.id.clone())),
                    // The store forgets products it no longer sells.
                    Err(error) => {
                        unread.push(item.id.clone());
                        failure = Some(error);
                    }
                }
            }
        }
        match failure {
            Some(error) if games.is_empty() => Err(error),
            _ => Ok((games, unread)),
        }
    }

    /// The wishlist mixes products, such as `UP9000-PPSA08338_00-ABC`, with numeric concepts,
    /// which are games not for sale yet.
    async fn store_item(&self, id: &str, token: &str, locale: &str) -> Result<StoreItem> {
        if id.bytes().all(|b| b.is_ascii_digit()) {
            let reply: ConceptReply = self
                .store_query(
                    "conceptRetrieveForMedia",
                    &format!("{MEDIA_FRAGMENTS}{CONCEPT_QUERY}"),
                    json!({ "conceptId": id }),
                    token,
                    locale,
                )
                .await?;
            Ok(reply.concept_retrieve)
        } else {
            let reply: ProductReply = self
                .store_query(
                    "productRetrieveForMedia",
                    &format!("{MEDIA_FRAGMENTS}{PRODUCT_QUERY}"),
                    json!({ "productId": id }),
                    token,
                    locale,
                )
                .await?;
            Ok(reply.product_retrieve)
        }
    }

    async fn store_query<T: DeserializeOwned>(
        &self,
        operation: &str,
        query: &str,
        variables: Value,
        token: &str,
        locale: &str,
    ) -> Result<T> {
        let extensions = json!({
            "persistedQuery": { "version": 1, "sha256Hash": query_hash(query) }
        });
        let reply: StoreReply = fetch_json(
            NAME,
            self.http
                .get(format!("{}/op", self.store))
                .query(&[
                    ("operationName", operation),
                    ("variables", &variables.to_string()),
                    ("extensions", &extensions.to_string()),
                ])
                // The store refuses requests a plain browser form could make.
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-psn-store-locale-override", locale)
                .bearer_auth(token),
        )
        .await?;
        // A refused field comes back as `null` next to the error that explains it.
        serde_json::from_value(reply.data).map_err(|_| {
            let reason = reply.errors.into_iter().next().map(|error| error.message);
            let reason = reason.unwrap_or_else(|| "unexpected reply".into());
            Error::upstream(NAME, format!("store: {reason}"))
        })
    }

    /// PS4 and PS5 games with play time, plus older games known only by their trophies.
    async fn played_games(&self, token: &str) -> Result<Vec<PlatformGame>> {
        let mut titles = Vec::new();
        loop {
            let page: TitlePage = fetch_json(
                NAME,
                self.http
                    .get(format!("{}/gamelist/v2/users/me/titles", self.api))
                    .query(&[
                        ("categories", "ps4_game,ps5_native_game"),
                        ("limit", &PAGE_SIZE.to_string()),
                        ("offset", &titles.len().to_string()),
                    ])
                    .bearer_auth(token),
            )
            .await?;
            let last = page.titles.len() < PAGE_SIZE;
            titles.extend(page.titles);
            if last {
                break;
            }
        }
        let trophies: TrophyPage = fetch_json(
            NAME,
            self.http
                .get(format!("{}/trophy/v1/users/me/trophyTitles", self.api))
                .query(&[("limit", "800")])
                .bearer_auth(token),
        )
        .await?;
        Ok(merge(titles, trophies.trophy_titles))
    }

    async fn sign_in(&self, npsso: &str) -> Result<String> {
        let response = self
            .http
            .get(format!("{}/authorize", self.auth))
            .query(&[
                ("access_type", "offline"),
                ("client_id", CLIENT_ID),
                ("redirect_uri", REDIRECT_URI),
                ("response_type", "code"),
                ("scope", SCOPE),
            ])
            .header(header::COOKIE, format!("npsso={npsso}"))
            .send()
            .await
            .map_err(|e| Error::http(NAME, e))?;
        // Sony answers a good and a bad cookie alike with a redirect. Anything else is an outage,
        // which says nothing about the cookie.
        let location = response
            .headers()
            .get(header::LOCATION)
            .and_then(|location| location.to_str().ok())
            .ok_or_else(|| {
                Error::upstream(NAME, format!("sign-in answered {}", response.status()))
            })?;
        let code = authorization_code(location);
        self.refused.store(code.is_none(), Ordering::Relaxed);
        let code = code.ok_or_else(|| {
            Error::upstream(NAME, "sign-in refused; PSN_NPSSO is wrong or has expired")
        })?;
        let token: TokenResponse = fetch_json(
            NAME,
            self.http
                .post(format!("{}/token", self.auth))
                .basic_auth(CLIENT_ID, Some(CLIENT_SECRET))
                .form(&[
                    ("code", code.as_str()),
                    ("redirect_uri", REDIRECT_URI),
                    ("grant_type", "authorization_code"),
                    ("token_format", "jwt"),
                ]),
        )
        .await?;
        Ok(token.access_token)
    }
}

fn query_hash(query: &str) -> String {
    let digest = Sha256::digest(query.as_bytes());
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn authorization_code(location: &str) -> Option<String> {
    Url::parse(location)
        .ok()?
        .query_pairs()
        .find(|(key, _)| key == "code")
        .map(|(_, value)| value.into_owned())
}

/// The two lists have no common id, so trophies are joined by name and system.
fn merge(titles: Vec<Title>, trophies: Vec<TrophyTitle>) -> Vec<PlatformGame> {
    let key = |name: &str| -> String {
        name.chars()
            .filter(|c| c.is_alphanumeric())
            .flat_map(char::to_lowercase)
            .collect()
    };
    let mut trophies: HashMap<String, Vec<TrophyTitle>> =
        trophies
            .into_iter()
            .fold(HashMap::new(), |mut map, trophy| {
                map.entry(key(&trophy.trophy_title_name))
                    .or_default()
                    .push(trophy);
                map
            });

    let mut games: Vec<PlatformGame> = titles
        .into_iter()
        .map(|title| {
            let system = match title.category.as_deref() {
                Some("ps5_native_game") => "PS5",
                _ => "PS4",
            };
            let name = title.localized_name.unwrap_or(title.name);
            let trophy = trophies.get_mut(&key(&name)).and_then(|list| {
                let index = list
                    .iter()
                    .position(|trophy| trophy.trophy_title_platform.contains(system))?;
                Some(list.remove(index))
            });
            PlatformGame {
                image_url: title.image_url,
                playtime_minutes: title.play_duration.as_deref().map_or(0, duration_minutes),
                last_played_at: title.last_played_date_time,
                trophy_progress: trophy.as_ref().map(|trophy| trophy.progress),
                trophy_id: trophy.map(|trophy| trophy.np_communication_id),
                system: Some(system.into()),
                ..PlatformGame::new(Platform::Playstation, title.title_id, name)
            }
        })
        .collect();

    // PS3 and PS Vita games never appear in the play time list.
    games.extend(trophies.into_values().flatten().filter_map(|trophy| {
        let is_listed = ["PS4", "PS5"]
            .iter()
            .any(|system| trophy.trophy_title_platform.contains(system));
        (!is_listed).then_some(PlatformGame {
            image_url: trophy.trophy_title_icon_url,
            last_played_at: trophy.last_updated_date_time,
            trophy_progress: Some(trophy.progress),
            system: Some(trophy.trophy_title_platform),
            trophy_id: Some(trophy.np_communication_id.clone()),
            ..PlatformGame::new(
                Platform::Playstation,
                trophy.np_communication_id,
                trophy.trophy_title_name,
            )
        })
    }));
    games
}

/// Parses the ISO 8601 subset Sony uses: `PT228H56M33S`.
fn duration_minutes(value: &str) -> i64 {
    let (mut minutes, mut number) = (0, 0);
    for c in value.chars() {
        match c {
            '0'..='9' => number = number * 10 + i64::from(c as u8 - b'0'),
            'D' => minutes += std::mem::take(&mut number) * 24 * 60,
            'H' => minutes += std::mem::take(&mut number) * 60,
            'M' => minutes += std::mem::take(&mut number),
            _ => number = 0,
        }
    }
    minutes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_durations() {
        assert_eq!(duration_minutes("PT228H56M33S"), 228 * 60 + 56);
        assert_eq!(duration_minutes("PT45S"), 0);
        assert_eq!(duration_minutes("PT3H"), 180);
    }

    /// The store confirmed it knows this hash. An edit to the query text would break it.
    #[test]
    fn hashes_queries_like_the_store_site() {
        assert_eq!(
            query_hash(WISHLIST_QUERY),
            "d1100cceb7df0c4699cbcdb83a35003e06729e6578a526d51f694d24e923e6f7"
        );
    }

    #[test]
    fn reads_the_code_from_the_app_redirect() {
        assert_eq!(
            authorization_code("com.scee.psxandroid.scecompcall://redirect/?code=v3.abc&cid=1"),
            Some("v3.abc".into())
        );
        assert_eq!(authorization_code("https://sony.com/?error=login"), None);
    }
}

#[derive(Deserialize)]
struct TrophyList<T> {
    #[serde(default = "Vec::new")]
    trophies: Vec<T>,
}

#[derive(Deserialize)]
struct TitleTrophies {
    #[serde(default)]
    titles: Vec<TitleTrophyLists>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TitleTrophyLists {
    #[serde(default)]
    trophy_titles: Vec<TitleTrophyList>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TitleTrophyList {
    np_communication_id: String,
    np_service_name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TrophyDefinition {
    trophy_id: i64,
    #[serde(default)]
    trophy_hidden: bool,
    trophy_type: String,
    trophy_name: Option<String>,
    trophy_detail: Option<String>,
    trophy_icon_url: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EarnedTrophy {
    trophy_id: i64,
    #[serde(default)]
    earned: bool,
    earned_date_time: Option<DateTime<Utc>>,
    /// A percentage, as a string.
    trophy_earned_rate: Option<String>,
}

impl PlayStation {
    /// The trophy list (`npCommunicationId`) and its service for a title id like `PPSA01234_00`.
    async fn trophy_list_of(
        &self,
        title_id: &str,
        token: &str,
    ) -> Result<Option<(String, String)>> {
        let reply: TitleTrophies = fetch_json(
            NAME,
            self.http
                .get(format!(
                    "{}/trophy/v1/users/me/titles/trophyTitles",
                    self.api
                ))
                .query(&[("npTitleIds", title_id)])
                .bearer_auth(token),
        )
        .await?;
        Ok(reply
            .titles
            .into_iter()
            .flat_map(|title| title.trophy_titles)
            .next()
            .map(|list| (list.np_communication_id, list.np_service_name)))
    }

    /// The trophies of an account game), with what the user earned. Empty when it has none.
    ///
    /// The sync knows the trophy list only when the names of the two PSN lists agree, so a played
    /// game without one asks PSN which list belongs to its title id.
    pub async fn trophies(&self, game: &PlatformGame) -> Result<Vec<Achievement>> {
        let credentials = self
            .credentials
            .as_ref()
            .ok_or(Error::NotConfigured(NAME))?;
        let token = self.sign_in(&credentials.npsso).await?;
        let (trophy_id, service) = match &game.trophy_id {
            // PS5 lists live in another service than the older ones.
            Some(id) if game.system.as_deref() == Some("PS5") => (id.clone(), "trophy2".to_owned()),
            Some(id) => (id.clone(), "trophy".to_owned()),
            None => match self.trophy_list_of(&game.external_id, &token).await? {
                Some(list) => list,
                None => return Ok(vec![]),
            },
        };
        let service = service.as_str();
        let request = |path: String| {
            self.http
                .get(format!("{}/trophy/v1/{path}", self.api))
                .query(&[("npServiceName", service)])
                .header(header::ACCEPT_LANGUAGE, credentials.locale.as_str())
                .bearer_auth(&token)
        };
        let definitions: TrophyList<TrophyDefinition> = fetch_json(
            NAME,
            request(format!(
                "npCommunicationIds/{trophy_id}/trophyGroups/all/trophies"
            )),
        )
        .await?;
        let earned: TrophyList<EarnedTrophy> = fetch_json(
            NAME,
            request(format!(
                "users/me/npCommunicationIds/{trophy_id}/trophyGroups/all/trophies"
            )),
        )
        .await?;
        let earned: HashMap<i64, EarnedTrophy> = earned
            .trophies
            .into_iter()
            .map(|trophy| (trophy.trophy_id, trophy))
            .collect();
        Ok(definitions
            .trophies
            .into_iter()
            .map(|definition| {
                let progress = earned.get(&definition.trophy_id);
                let unlocked = progress.is_some_and(|trophy| trophy.earned);
                Achievement {
                    name: definition
                        .trophy_name
                        .unwrap_or_else(|| format!("Troféu {}", definition.trophy_id)),
                    description: definition
                        .trophy_detail
                        .filter(|text| !text.trim().is_empty()),
                    icon_url: definition.trophy_icon_url,
                    unlocked,
                    unlocked_at: progress
                        .filter(|_| unlocked)
                        .and_then(|trophy| trophy.earned_date_time),
                    hidden: definition.trophy_hidden,
                    grade: match definition.trophy_type.as_str() {
                        "bronze" => Some(TrophyGrade::Bronze),
                        "silver" => Some(TrophyGrade::Silver),
                        "gold" => Some(TrophyGrade::Gold),
                        "platinum" => Some(TrophyGrade::Platinum),
                        _ => None,
                    },
                    rarity: progress
                        .and_then(|trophy| trophy.trophy_earned_rate.as_deref())
                        .and_then(|rate| rate.parse().ok()),
                }
            })
            .collect())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MyAccount {
    account_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct UserProfile {
    online_id: String,
    #[serde(default)]
    avatars: Vec<Avatar>,
}

impl From<UserProfile> for Profile {
    fn from(profile: UserProfile) -> Self {
        // The largest picture: the app shows it small, but on screens of any density.
        let rank = |size: &str| ["xl", "l", "m", "s"].iter().position(|s| *s == size);
        let avatar = profile
            .avatars
            .into_iter()
            .min_by_key(|avatar| rank(&avatar.size).unwrap_or(usize::MAX));
        Self {
            name: profile.online_id,
            avatar_url: avatar.map(|avatar| avatar.url),
        }
    }
}

#[derive(Deserialize)]
struct Avatar {
    size: String,
    url: String,
}

impl PlayStation {
    /// The online id and avatar of the signed-in account. The profile service wants the account
    /// id, which only the device service knows.
    pub async fn profile(&self) -> Result<Profile> {
        let credentials = self
            .credentials
            .as_ref()
            .ok_or(Error::NotConfigured(NAME))?;
        let token = self.sign_in(&credentials.npsso).await?;
        let account: MyAccount = fetch_json(
            NAME,
            self.http
                .get(format!("{}/v1/devices/accounts/me", self.account))
                .bearer_auth(&token),
        )
        .await?;
        self.profile_of(&account.account_id, &token).await
    }

    async fn profile_of(&self, account_id: &str, token: &str) -> Result<Profile> {
        let profile: UserProfile = fetch_json(
            NAME,
            self.http
                .get(format!(
                    "{}/userProfile/v1/internal/users/{account_id}/profiles",
                    self.api
                ))
                .bearer_auth(token),
        )
        .await?;
        Ok(profile.into())
    }
}

#[derive(Deserialize)]
struct FriendIds {
    #[serde(default)]
    friends: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Presences {
    #[serde(default)]
    basic_presences: Vec<BasicPresence>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BasicPresence {
    account_id: String,
    last_available_date: Option<DateTime<Utc>>,
    /// Absent when the friend shows it to nobody.
    primary_platform_info: Option<PlatformInfo>,
    #[serde(default)]
    game_title_info_list: Vec<TitleInfo>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PlatformInfo {
    #[serde(default)]
    online_status: String,
    platform: Option<String>,
    last_online_date: Option<DateTime<Utc>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TitleInfo {
    title_name: String,
}

impl BasicPresence {
    fn is_online(&self) -> bool {
        let info = self.primary_platform_info.as_ref();
        info.is_some_and(|info| info.online_status == "online")
    }

    fn into_friend(self, profile: Profile) -> Friend {
        let online = self.is_online();
        let info = self.primary_platform_info;
        Friend {
            id: self.account_id,
            name: profile.name,
            avatar_url: profile.avatar_url,
            presence: if online {
                Presence::Online
            } else {
                Presence::Offline
            },
            game: self
                .game_title_info_list
                .into_iter()
                .next()
                .filter(|_| online)
                .map(|title| FriendGame {
                    name: title.title_name,
                    steam_app_id: None,
                }),
            last_seen: info
                .as_ref()
                .and_then(|info| info.last_online_date)
                .or(self.last_available_date),
            // The store writes "ps4" here and there.
            system: info
                .and_then(|info| info.platform)
                .filter(|_| online)
                .map(|platform| platform.to_uppercase()),
        }
    }
}

impl PlayStation {
    /// The friends of the account and what they are doing. Those whose name is not known yet are
    /// left out, and come in one of the next calls.
    pub async fn friends(&self) -> Result<Vec<Friend>> {
        let credentials = self
            .credentials
            .as_ref()
            .ok_or(Error::NotConfigured(NAME))?;
        let mut social = self.social.lock().await;
        let result = self.read_friends(&credentials.npsso, &mut social).await;
        if result.is_err() {
            // Sony may have ended the session before its time.
            social.token = None;
        }
        result
    }

    async fn read_friends(&self, npsso: &str, social: &mut Social) -> Result<Vec<Friend>> {
        let token = match &social.token {
            Some((since, token)) if since.elapsed() < SESSION_LIFETIME => token.clone(),
            _ => {
                let token = self.sign_in(npsso).await?;
                social.token = Some((Instant::now(), token.clone()));
                token
            }
        };
        let ids = match &social.friends {
            Some((since, ids)) if since.elapsed() < FRIEND_LIST_LIFETIME => ids.clone(),
            _ => {
                let reply: FriendIds = fetch_json(
                    NAME,
                    self.http
                        .get(format!(
                            "{}/userProfile/v1/internal/users/me/friends",
                            self.api
                        ))
                        .query(&[("limit", "1000")])
                        .bearer_auth(&token),
                )
                .await?;
                social.friends = Some((Instant::now(), reply.friends.clone()));
                reply.friends
            }
        };
        let mut presences = Vec::with_capacity(ids.len());
        for chunk in ids.chunks(PRESENCES_CHUNK) {
            let reply: Presences = fetch_json(
                NAME,
                self.http
                    .get(format!(
                        "{}/userProfile/v2/internal/users/basicPresences",
                        self.api
                    ))
                    .query(&[
                        ("type", "primary"),
                        ("accountIds", &chunk.join(",")),
                        ("platforms", "PS4,PS5,MOBILE_APP,PSPC"),
                        ("withOwnGameTitleInfo", "true"),
                    ])
                    .bearer_auth(&token),
            )
            .await?;
            presences.extend(reply.basic_presences);
        }
        // Who is online gets a name first.
        presences.sort_by_key(|presence| !presence.is_online());
        let unnamed: Vec<&str> = presences
            .iter()
            .map(|presence| presence.account_id.as_str())
            .filter(|id| {
                let known = social.profiles.get(*id);
                known.is_none_or(|(since, profile)| {
                    let lifetime = match profile {
                        Some(_) => FRIEND_PROFILE_LIFETIME,
                        None => FRIEND_PROFILE_RETRY,
                    };
                    since.elapsed() >= lifetime
                })
            })
            .take(if social.profiles.is_empty() {
                FIRST_PROFILES
            } else {
                MORE_PROFILES
            })
            .collect();
        for chunk in unnamed.chunks(PROFILE_REQUESTS) {
            let profiles = join_all(chunk.iter().map(|id| self.profile_of(id, &token))).await;
            for (id, profile) in chunk.iter().zip(profiles) {
                let profile = match profile {
                    Ok(profile) => Some(profile),
                    Err(error) => {
                        tracing::warn!(%error, "could not read the profile of a friend");
                        // An old name is better than none.
                        social.profiles.remove(*id).and_then(|(_, old)| old)
                    }
                };
                let entry = (Instant::now(), profile);
                social.profiles.insert((*id).to_owned(), entry);
            }
        }
        Ok(presences
            .into_iter()
            .filter_map(|presence| {
                let profile = social.profiles.get(&presence.account_id)?.1.clone()?;
                Some(presence.into_friend(profile))
            })
            .collect())
    }
}
