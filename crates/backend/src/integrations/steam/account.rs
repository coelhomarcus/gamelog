//! The account: its games, the family's, the wishlist and the achievements.

use std::collections::{HashMap, HashSet};

use chrono::DateTime;
use serde::Deserialize;
use uroboros_shared::{AccountList, Achievement, Platform, PlatformGame};

use super::{ASSET_BASE, DETAILS_CHUNK, Envelope, ICON_BASE, NAME, Steam, store::StoreItem};
use crate::{
    config::SteamCredentials,
    error::{Error, Result},
    integrations::{AccountGames, fetch_json},
};

/// How errors of the family library are signed, apart from the rest of Steam.
const FAMILY: &str = "Steam family";

#[derive(Deserialize)]
pub(super) struct OwnedGames {
    /// Absent when the profile hides its game details.
    pub(super) games: Option<Vec<OwnedGame>>,
}

#[derive(Deserialize)]
pub(super) struct OwnedGame {
    pub(super) appid: i64,
    /// Only with `include_appinfo`.
    #[serde(default)]
    pub(super) name: String,
    /// The hash its icon is kept under. Empty when it has none.
    #[serde(default)]
    pub(super) img_icon_url: String,
    #[serde(default)]
    pub(super) playtime_forever: i64,
    #[serde(default)]
    pub(super) rtime_last_played: i64,
}

#[derive(Deserialize)]
struct Wishlist {
    /// Absent when the wishlist is empty or private; Steam does not say which.
    items: Option<Vec<WishlistItem>>,
}

#[derive(Deserialize)]
struct WishlistItem {
    pub(super) appid: i64,
    #[serde(default)]
    pub(super) date_added: i64,
}

impl Steam {
    /// Owned games, the games the Steam family lends, then the wishlist. The family part may fail
    /// on its own.
    pub async fn account_games(&self) -> Result<AccountGames> {
        let credentials = self
            .credentials
            .as_ref()
            .ok_or(Error::NotConfigured(NAME))?;
        // Steam only answers "Bad Request" to a profile name or address.
        let is_id = |c: char| c.is_ascii_digit();
        if credentials.steam_id.len() != 17 || !credentials.steam_id.chars().all(is_id) {
            return Err(Error::upstream(
                NAME,
                "STEAM_ID must be the 17-digit SteamID64",
            ));
        }
        let mut games = self.owned_games(credentials, false).await?;
        let mut known: HashSet<String> =
            games.iter().map(|game| game.external_id.clone()).collect();
        // Asked with the family licences, Steam adds the games the family lends. What the plain
        // list does not have is lent.
        let family_error = match self.owned_games(credentials, true).await {
            Ok(all) => {
                games.extend(
                    all.into_iter()
                        .filter(|game| known.insert(game.external_id.clone()))
                        .map(|game| PlatformGame {
                            shared: true,
                            ..game
                        }),
                );
                None
            }
            Err(error) => Some(error.to_string()),
        };
        // A game the user owns or plays already is not also wished for.
        let (unread_wishes, wishlist_error) = match self.wishlist(credentials).await? {
            Some((wishlist, unread)) => {
                games.extend(
                    wishlist
                        .into_iter()
                        .filter(|game| !known.contains(&game.external_id)),
                );
                (unread, None)
            }
            // An omitted list could be private and must not clear the saved wishlist.
            None => (
                Vec::new(),
                Some("Steam did not return a wishlist; check your profile privacy settings".into()),
            ),
        };
        self.use_store(&mut games).await;
        Ok(AccountGames {
            games,
            unread_wishes,
            wishlist_error,
            family_error,
        })
    }

    /// The games of the wishlist, and the ids of the ones the store says nothing about.
    async fn wishlist(
        &self,
        credentials: &SteamCredentials,
    ) -> Result<Option<(Vec<PlatformGame>, Vec<String>)>> {
        let reply: Envelope<Wishlist> = fetch_json(
            NAME,
            self.http
                .get(format!("{}/IWishlistService/GetWishlist/v1/", self.api))
                .query(&[
                    ("key", credentials.api_key.as_str()),
                    ("steamid", credentials.steam_id.as_str()),
                ]),
        )
        .await?;
        let Some(items) = reply.response.items else {
            return Ok(None);
        };
        let added: HashMap<i64, i64> = items
            .into_iter()
            .map(|item| (item.appid, item.date_added))
            .collect();
        let ids: Vec<i64> = added.keys().copied().collect();
        // The wishlist has only ids. Names and images come from the store, which leaves out
        // games it no longer lists.
        let mut items = Vec::new();
        for chunk in ids.chunks(DETAILS_CHUNK) {
            items.extend(self.store_items(chunk).await?);
        }
        // Software can be wished for too. Known for what it is, it is read, not missing.
        let software: HashSet<String> = (items.iter())
            .filter(|item| !item.is_game())
            .filter_map(|item| Some(item.appid?.to_string()))
            .collect();
        let games: Vec<PlatformGame> = items
            .into_iter()
            .filter(StoreItem::is_game)
            .filter_map(|item| {
                let id = item.appid?;
                Some(PlatformGame {
                    list: AccountList::Wishlist,
                    image_url: item.banner(),
                    cover_url: item.cover(),
                    release: item.release(),
                    added_at: added
                        .get(&id)
                        .filter(|seconds| **seconds > 0)
                        .and_then(|seconds| DateTime::from_timestamp(*seconds, 0)),
                    system: Some("PC".into()),
                    ..PlatformGame::new(Platform::Steam, id.to_string(), item.name.clone()?)
                })
            })
            .collect();
        let read: HashSet<&str> = games.iter().map(|game| game.external_id.as_str()).collect();
        let unread = ids
            .iter()
            .map(i64::to_string)
            .filter(|id| !read.contains(id.as_str()) && !software.contains(id))
            .collect();
        Ok(Some((games, unread)))
    }

    /// The games of the account. With `family`, also the ones the Steam family lends.
    async fn owned_games(
        &self,
        credentials: &SteamCredentials,
        family: bool,
    ) -> Result<Vec<PlatformGame>> {
        let source = if family { FAMILY } else { NAME };
        let reply: Envelope<OwnedGames> = fetch_json(
            source,
            self.http
                .get(format!("{}/IPlayerService/GetOwnedGames/v1/", self.api))
                .query(&[("include_family_licenses", if family { "1" } else { "0" })])
                .query(&[
                    ("key", credentials.api_key.as_str()),
                    ("steamid", credentials.steam_id.as_str()),
                    ("include_appinfo", "1"),
                    ("include_played_free_games", "1"),
                    // Free licences the user claimed, even if never played.
                    ("include_free_sub", "1"),
                    // Steam skips "unvetted" apps by default, which leaves out some new releases
                    // and games whose store setup is unusual, though the user owns them.
                    ("skip_unvetted_apps", "0"),
                ]),
        )
        .await?;
        let games = reply.response.games.ok_or_else(|| {
            Error::upstream(
                source,
                "no games returned; set your Steam profile and game details to public",
            )
        })?;
        Ok(games
            .into_iter()
            .map(|game| PlatformGame {
                image_url: Some(format!("{ASSET_BASE}/steam/apps/{}/header.jpg", game.appid)),
                cover_url: Some(format!(
                    "{ASSET_BASE}/steam/apps/{}/library_600x900_2x.jpg",
                    game.appid
                )),
                icon_url: Some(&game.img_icon_url)
                    .filter(|hash| !hash.is_empty())
                    .map(|hash| format!("{ICON_BASE}/{}/{hash}.jpg", game.appid)),
                playtime_minutes: game.playtime_forever,
                last_played_at: (game.rtime_last_played > 0)
                    .then(|| DateTime::from_timestamp(game.rtime_last_played, 0))
                    .flatten(),
                system: Some("PC".into()),
                ..PlatformGame::new(Platform::Steam, game.appid.to_string(), game.name)
            })
            .collect())
    }
}

#[derive(Deserialize)]
struct SchemaReply {
    #[serde(default)]
    pub(super) game: Schema,
}

#[derive(Default, Deserialize)]
struct Schema {
    #[serde(rename = "availableGameStats", default)]
    pub(super) stats: SchemaStats,
}

#[derive(Default, Deserialize)]
struct SchemaStats {
    #[serde(default)]
    pub(super) achievements: Vec<SchemaAchievement>,
}

#[derive(Deserialize)]
struct SchemaAchievement {
    pub(super) name: String,
    #[serde(rename = "displayName")]
    pub(super) display_name: Option<String>,
    pub(super) description: Option<String>,
    pub(super) icon: Option<String>,
    pub(super) icongray: Option<String>,
    #[serde(default)]
    pub(super) hidden: u8,
}

#[derive(Deserialize)]
struct PlayerReply {
    pub(super) playerstats: PlayerStats,
}

#[derive(Deserialize)]
struct PlayerStats {
    #[serde(default)]
    pub(super) achievements: Vec<PlayerAchievement>,
}

#[derive(Deserialize)]
struct PlayerAchievement {
    pub(super) apiname: String,
    pub(super) achieved: u8,
    #[serde(default)]
    pub(super) unlocktime: i64,
}

#[derive(Deserialize)]
struct GlobalReply {
    pub(super) achievementpercentages: GlobalPercentages,
}

#[derive(Deserialize)]
struct GlobalPercentages {
    #[serde(default)]
    pub(super) achievements: Vec<GlobalAchievement>,
}

#[derive(Deserialize)]
struct GlobalAchievement {
    pub(super) name: String,
    /// A number in older replies and a string in newer ones.
    pub(super) percent: serde_json::Value,
}

impl Steam {
    /// The achievements of an app, with what the user unlocked. Empty when it has none.
    pub async fn achievements(&self, app_id: i64) -> Result<Vec<Achievement>> {
        let credentials = self
            .credentials
            .as_ref()
            .ok_or(Error::NotConfigured(NAME))?;
        let app = app_id.to_string();
        let schema: SchemaReply = fetch_json(
            NAME,
            self.http
                .get(format!("{}/ISteamUserStats/GetSchemaForGame/v2/", self.api))
                .query(&[
                    ("key", credentials.api_key.as_str()),
                    ("appid", app.as_str()),
                    ("l", "brazilian"),
                ]),
        )
        .await?;
        let schema = schema.game.stats.achievements;
        if schema.is_empty() {
            return Ok(vec![]);
        }
        let response = self
            .http
            .get(format!(
                "{}/ISteamUserStats/GetPlayerAchievements/v1/",
                self.api
            ))
            .query(&[
                ("key", credentials.api_key.as_str()),
                ("steamid", credentials.steam_id.as_str()),
                ("appid", app.as_str()),
            ])
            .send()
            .await
            .map_err(|e| Error::http(NAME, e))?;
        let unlocked: HashMap<String, i64> = match response.status().as_u16() {
            // The user never played it, so nothing is unlocked.
            400 => HashMap::new(),
            403 => {
                return Err(Error::upstream(
                    NAME,
                    "achievements are private; set \"Game details\" to public",
                ));
            }
            status if !(200..300).contains(&status) => {
                return Err(Error::upstream(NAME, format!("HTTP {status}")));
            }
            _ => {
                let reply: PlayerReply = response.json().await.map_err(|e| Error::http(NAME, e))?;
                reply
                    .playerstats
                    .achievements
                    .into_iter()
                    .filter(|achievement| achievement.achieved == 1)
                    .map(|achievement| (achievement.apiname, achievement.unlocktime))
                    .collect()
            }
        };
        // Rarity is a bonus: without it the list is still right.
        let rarity: HashMap<String, f32> = fetch_json::<GlobalReply>(
            NAME,
            self.http
                .get(format!(
                    "{}/ISteamUserStats/GetGlobalAchievementPercentagesForApp/v2/",
                    self.api
                ))
                .query(&[("gameid", app.as_str())]),
        )
        .await
        .map(|reply| {
            reply
                .achievementpercentages
                .achievements
                .into_iter()
                .filter_map(|global| {
                    let percent = match &global.percent {
                        serde_json::Value::Number(value) => value.as_f64()? as f32,
                        serde_json::Value::String(value) => value.parse().ok()?,
                        _ => return None,
                    };
                    Some((global.name, percent))
                })
                .collect()
        })
        .unwrap_or_default();
        Ok(schema
            .into_iter()
            .map(|entry| {
                let time = unlocked.get(&entry.name).copied();
                let icon = if time.is_some() {
                    entry.icon
                } else {
                    entry.icongray.or(entry.icon)
                };
                Achievement {
                    name: entry.display_name.unwrap_or_else(|| entry.name.clone()),
                    description: entry.description.filter(|text| !text.trim().is_empty()),
                    icon_url: icon,
                    unlocked: time.is_some(),
                    unlocked_at: time
                        .filter(|seconds| *seconds > 0)
                        .and_then(|seconds| DateTime::from_timestamp(seconds, 0)),
                    hidden: entry.hidden == 1,
                    grade: None,
                    rarity: rarity.get(&entry.name).copied(),
                }
            })
            .collect())
    }
}
