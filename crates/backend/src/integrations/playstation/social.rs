//! The friends: who they are and what they are playing.

use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use futures_util::future::join_all;
use serde::Deserialize;
use uroboros_shared::{Friend, FriendGame, Presence};

use super::{NAME, PlayStation, SESSION_LIFETIME, Social};
use crate::{
    error::{Error, Result},
    integrations::{Profile, fetch_json},
};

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
