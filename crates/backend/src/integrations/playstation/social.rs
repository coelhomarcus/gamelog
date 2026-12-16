//! The friends: who they are and what they are playing.

use std::time::{Duration, Instant};

use chrono::{DateTime, Utc};
use futures_util::future::join_all;
use serde::Deserialize;
use uroboros_shared::{Friend, FriendGame, FriendOwner, Platform, Presence};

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
/// How far friends got in a game changes as they play, but not by the minute.
const PROGRESS_LIFETIME: Duration = Duration::from_secs(60 * 60);
/// Each game opened asks about every friend, so these are limited too: half of what Sony takes in
/// its window, which leaves room for the rest of the app.
const MOST_PROGRESS_REQUESTS: usize = 150;
const REQUESTS_WINDOW: Duration = Duration::from_secs(15 * 60);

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

    /// The session of the friends, signed in again when it is old.
    async fn social_token(&self, npsso: &str, social: &mut Social) -> Result<String> {
        if let Some((since, token)) = &social.token
            && since.elapsed() < SESSION_LIFETIME
        {
            return Ok(token.clone());
        }
        let token = self.sign_in(npsso).await?;
        social.token = Some((Instant::now(), token.clone()));
        Ok(token)
    }

    /// The account ids of the friends, from memory when read lately.
    async fn friend_ids(&self, token: &str, social: &mut Social) -> Result<Vec<String>> {
        if let Some((since, ids)) = &social.friends
            && since.elapsed() < FRIEND_LIST_LIFETIME
        {
            return Ok(ids.clone());
        }
        let reply: FriendIds = fetch_json(
            NAME,
            self.http
                .get(format!(
                    "{}/userProfile/v1/internal/users/me/friends",
                    self.api
                ))
                .query(&[("limit", "1000")])
                .bearer_auth(token),
        )
        .await?;
        social.friends = Some((Instant::now(), reply.friends.clone()));
        Ok(reply.friends)
    }

    async fn read_friends(&self, npsso: &str, social: &mut Social) -> Result<Vec<Friend>> {
        let token = self.social_token(npsso, social).await?;
        let ids = self.friend_ids(&token, social).await?;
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

/// How far a friend got in one title, as `trophyTitles` says it.
#[derive(Deserialize)]
struct FriendTitles {
    #[serde(default)]
    titles: Vec<FriendTitle>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FriendTitle {
    #[serde(default)]
    trophy_titles: Vec<FriendTrophyList>,
}

#[derive(Deserialize)]
struct FriendTrophyList {
    progress: u8,
}

impl PlayStation {
    /// The friends who played `title_id` (such as `PPSA01234_00`), those who got furthest first.
    /// Friends who do not show their trophies are left out without a word: PSN does not let anyone
    /// see them. So are those over [`MOST_PROGRESS_REQUESTS`], who are asked about another time.
    pub async fn friends_playing(&self, title_id: &str) -> Result<Vec<FriendOwner>> {
        let credentials = self
            .credentials
            .as_ref()
            .ok_or(Error::NotConfigured(NAME))?;
        let mut social = self.social.lock().await;
        let result = self
            .read_friends_playing(&credentials.npsso, title_id, &mut social)
            .await;
        if result.is_err() {
            social.token = None;
        }
        result
    }

    async fn read_friends_playing(
        &self,
        npsso: &str,
        title_id: &str,
        social: &mut Social,
    ) -> Result<Vec<FriendOwner>> {
        let token = self.social_token(npsso, social).await?;
        let ids = self.friend_ids(&token, social).await?;
        let key = |id: &str| (id.to_owned(), title_id.to_owned());
        social
            .progress_requests
            .retain(|since| since.elapsed() < REQUESTS_WINDOW);
        let room = MOST_PROGRESS_REQUESTS.saturating_sub(social.progress_requests.len());
        let missing: Vec<&String> = ids
            .iter()
            .filter(|id| {
                (social.progress.get(&key(id)))
                    .is_none_or(|(since, _)| since.elapsed() >= PROGRESS_LIFETIME)
            })
            .take(room)
            .collect();
        for chunk in missing.chunks(PROFILE_REQUESTS) {
            (social.progress_requests).extend(chunk.iter().map(|_| Instant::now()));
            let reads = chunk
                .iter()
                .map(|id| self.progress_of(id, title_id, &token));
            for (id, progress) in chunk.iter().zip(join_all(reads).await) {
                social.progress.insert(key(id), (Instant::now(), progress));
            }
        }
        let playing: Vec<(String, u8)> = ids
            .iter()
            .filter_map(|id| Some((id.clone(), social.progress.get(&key(id))?.1?)))
            .collect();
        let mut found = Vec::with_capacity(playing.len());
        for (id, progress) in playing {
            let known = (social.profiles.get(&id)).and_then(|(_, profile)| profile.clone());
            let profile = match known {
                Some(profile) => profile,
                None => match self.profile_of(&id, &token).await {
                    Ok(profile) => {
                        social
                            .profiles
                            .insert(id.clone(), (Instant::now(), Some(profile.clone())));
                        profile
                    }
                    Err(error) => {
                        tracing::warn!(%error, "could not read the profile of a friend");
                        continue;
                    }
                },
            };
            found.push(FriendOwner {
                id,
                name: profile.name,
                avatar_url: profile.avatar_url,
                playtime_minutes: 0,
                platform: Platform::Playstation,
                trophy_progress: Some(progress),
            });
        }
        found.sort_by(|a, b| {
            b.trophy_progress
                .cmp(&a.trophy_progress)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        Ok(found)
    }

    /// How far one friend got in `title_id`. `None` when they never played it, or when PSN does
    /// not show it, which it answers the same way as a failure.
    async fn progress_of(&self, account_id: &str, title_id: &str, token: &str) -> Option<u8> {
        let reply: FriendTitles = fetch_json(
            NAME,
            self.http
                .get(format!(
                    "{}/trophy/v1/users/{account_id}/titles/trophyTitles",
                    self.api
                ))
                .query(&[("npTitleIds", title_id)])
                .bearer_auth(token),
        )
        .await
        .ok()?;
        reply
            .titles
            .into_iter()
            .flat_map(|title| title.trophy_titles)
            .map(|list| list.progress)
            .next()
    }
}
