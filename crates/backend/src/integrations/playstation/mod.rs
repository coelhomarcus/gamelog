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
use reqwest::{Client, Url, header};
use serde::Deserialize;
use tokio::sync::Mutex;
use uroboros_shared::{Platform, PlatformGame};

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
/// Less than the hour a token is good for.
const SESSION_LIFETIME: Duration = Duration::from_secs(45 * 60);

mod social;
mod store;
mod trophies;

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
    /// How far each friend got in a title, by the friend and the title id. `None` when the
    /// friend never played it or does not show it.
    progress: HashMap<(String, String), (Instant, Option<u8>)>,
    /// When each of the last requests for `progress` was made.
    progress_requests: Vec<Instant>,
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

    #[test]
    fn reads_the_code_from_the_app_redirect() {
        assert_eq!(
            authorization_code("com.scee.psxandroid.scecompcall://redirect/?code=v3.abc&cid=1"),
            Some("v3.abc".into())
        );
        assert_eq!(authorization_code("https://sony.com/?error=login"), None);
    }
}
