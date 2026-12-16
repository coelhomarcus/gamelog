//! The friends: who they are and what they own.

use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

use chrono::DateTime;
use futures_util::future::join_all;
use reqwest::StatusCode;
use serde::Deserialize;
use uroboros_shared::{Friend, FriendGame, FriendOwner, Platform, Presence};

use super::{Envelope, Library, NAME, Steam, account::OwnedGames};
use crate::{
    config::SteamCredentials,
    error::{Error, Result},
    integrations::{Profile, fetch_json},
};

/// People rarely make friends, and what they are doing is asked apart.
const FRIEND_LIST_LIFETIME: Duration = Duration::from_secs(60 * 60);
/// Ids per request for player summaries, the most Steam takes.
const PLAYERS_CHUNK: usize = 100;

/// Libraries grow slowly, and reading every friend's costs a request each.
const LIBRARY_LIFETIME: Duration = Duration::from_secs(6 * 60 * 60);
/// Requests for the libraries of friends at once. Steam limits a key to some per second.
const LIBRARY_REQUESTS: usize = 6;

#[derive(Deserialize)]
struct PlayerSummaries {
    #[serde(default)]
    players: Vec<PlayerSummary>,
}

#[derive(Deserialize)]
struct PlayerSummary {
    #[serde(default)]
    steamid: String,
    personaname: String,
    avatarfull: Option<String>,
    #[serde(default)]
    personastate: u8,
    /// The name of the game being played. Absent when the player hides it.
    gameextrainfo: Option<String>,
    gameid: Option<String>,
    lastlogoff: Option<i64>,
}

#[derive(Deserialize)]
struct FriendListReply {
    friendslist: FriendList,
}

#[derive(Deserialize)]
struct FriendList {
    #[serde(default)]
    friends: Vec<FriendId>,
}

#[derive(Deserialize)]
struct FriendId {
    steamid: String,
}

impl From<PlayerSummary> for Friend {
    fn from(player: PlayerSummary) -> Self {
        let game = player.gameextrainfo.map(|name| FriendGame {
            name,
            // A program the player added by hand has an id far above those of the store.
            steam_app_id: player
                .gameid
                .and_then(|id| id.parse::<u32>().ok())
                .map(i64::from),
        });
        Self {
            id: player.steamid,
            name: player.personaname,
            avatar_url: player.avatarfull,
            presence: match player.personastate {
                0 if game.is_none() => Presence::Offline,
                3 | 4 => Presence::Away,
                _ => Presence::Online,
            },
            game,
            system: None,
            last_seen: player
                .lastlogoff
                .filter(|seconds| *seconds > 0)
                .and_then(|seconds| DateTime::from_timestamp(seconds, 0)),
        }
    }
}

impl Steam {
    /// The persona name and avatar of `STEAM_ID`.
    pub async fn profile(&self) -> Result<Profile> {
        let credentials = self
            .credentials
            .as_ref()
            .ok_or(Error::NotConfigured(NAME))?;
        let players = self.players(credentials, &[&credentials.steam_id]).await?;
        let player = players
            .into_iter()
            .next()
            .ok_or_else(|| Error::upstream(NAME, "no profile for STEAM_ID"))?;
        Ok(Profile {
            name: player.personaname,
            avatar_url: player.avatarfull,
        })
    }

    /// The public summaries of at most [`PLAYERS_CHUNK`] Steam IDs.
    async fn players(
        &self,
        credentials: &SteamCredentials,
        ids: &[&str],
    ) -> Result<Vec<PlayerSummary>> {
        let reply: Envelope<PlayerSummaries> = fetch_json(
            NAME,
            self.http
                .get(format!("{}/ISteamUser/GetPlayerSummaries/v2/", self.api))
                .query(&[
                    ("key", credentials.api_key.as_str()),
                    ("steamids", ids.join(",").as_str()),
                ]),
        )
        .await?;
        Ok(reply.response.players)
    }

    /// The friends of `STEAM_ID` and what they are doing, or `None` when the list is private.
    pub async fn friends(&self) -> Result<Option<Vec<Friend>>> {
        let credentials = self
            .credentials
            .as_ref()
            .ok_or(Error::NotConfigured(NAME))?;
        let Some(ids) = self.friend_ids(credentials).await? else {
            return Ok(None);
        };
        let mut friends = Vec::with_capacity(ids.len());
        for chunk in ids.chunks(PLAYERS_CHUNK) {
            let chunk: Vec<&str> = chunk.iter().map(String::as_str).collect();
            let players = self.players(credentials, &chunk).await?;
            friends.extend(players.into_iter().map(Friend::from));
        }
        Ok(Some(friends))
    }

    async fn friend_ids(&self, credentials: &SteamCredentials) -> Result<Option<Vec<String>>> {
        let mut cached = self.friends.lock().await;
        if let Some((fetched, ids)) = cached.as_ref()
            && fetched.elapsed() < FRIEND_LIST_LIFETIME
        {
            return Ok(Some(ids.clone()));
        }
        let ids = self.listed_friend_ids(credentials).await?;
        if let Some(ids) = &ids {
            *cached = Some((Instant::now(), ids.clone()));
        }
        Ok(ids)
    }

    /// The list as the key reads it: only when the profile shows it.
    async fn listed_friend_ids(
        &self,
        credentials: &SteamCredentials,
    ) -> Result<Option<Vec<String>>> {
        let response = self
            .http
            .get(format!("{}/ISteamUser/GetFriendList/v1/", self.api))
            .query(&[
                ("key", credentials.api_key.as_str()),
                ("steamid", credentials.steam_id.as_str()),
                ("relationship", "friend"),
            ])
            .send()
            .await
            .map_err(|e| Error::http(NAME, e))?;
        match response.status() {
            // Steam reports a private friend list as 401.
            StatusCode::UNAUTHORIZED => return Ok(None),
            status if !status.is_success() => {
                return Err(Error::upstream(NAME, format!("HTTP {status}")));
            }
            _ => {}
        }
        let reply: FriendListReply = response.json().await.map_err(|e| Error::http(NAME, e))?;
        let friends = reply.friendslist.friends.into_iter();
        Ok(Some(friends.map(|friend| friend.steamid).collect()))
    }
}

impl Steam {
    /// The friends who own `app_id`, the ones who played it most first. `None` when the friend list
    /// is private. Friends whose game details are private, or whose library could not be read, are
    /// left out without a word: Steam does not let anyone see those.
    pub async fn friends_owning(&self, app_id: i64) -> Result<Option<Vec<FriendOwner>>> {
        let credentials = self
            .credentials
            .as_ref()
            .ok_or(Error::NotConfigured(NAME))?;
        let Some(ids) = self.friend_ids(credentials).await? else {
            return Ok(None);
        };
        let libraries = self.libraries_of(&credentials.api_key, &ids).await;
        // In the order of the friend list, so that the same friends make the same request.
        let owners: Vec<(String, i64)> = ids
            .into_iter()
            .filter_map(|id| {
                let minutes = *libraries.get(&id)?.as_ref()?.get(&app_id)?;
                Some((id, minutes))
            })
            .collect();
        let mut found = Vec::with_capacity(owners.len());
        let minutes: HashMap<&str, i64> = owners.iter().map(|(id, m)| (id.as_str(), *m)).collect();
        let ids: Vec<&str> = owners.iter().map(|(id, _)| id.as_str()).collect();
        for chunk in ids.chunks(PLAYERS_CHUNK) {
            for player in self.players(credentials, chunk).await? {
                let playtime_minutes = minutes.get(player.steamid.as_str()).copied().unwrap_or(0);
                found.push(FriendOwner {
                    id: player.steamid,
                    name: player.personaname,
                    avatar_url: player.avatarfull,
                    playtime_minutes,
                    platform: Platform::Steam,
                    trophy_progress: None,
                });
            }
        }
        found.sort_by(|a, b| {
            b.playtime_minutes
                .cmp(&a.playtime_minutes)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        Ok(Some(found))
    }

    /// The library of each of `ids`, from memory when it was read lately. A library that could not
    /// be read is not remembered, so that it is asked again next time.
    async fn libraries_of(&self, key: &str, ids: &[String]) -> HashMap<String, Option<Library>> {
        // Held throughout, so that two pages opened together do not both read every library.
        let mut cached = self.libraries.lock().await;
        let missing: Vec<&String> = ids
            .iter()
            .filter(|id| {
                cached
                    .get(*id)
                    .is_none_or(|(since, _)| since.elapsed() >= LIBRARY_LIFETIME)
            })
            .collect();
        let mut read = Vec::with_capacity(missing.len());
        for chunk in missing.chunks(LIBRARY_REQUESTS) {
            let lookups = chunk.iter().map(|id| self.library_of(key, id));
            read.extend(chunk.iter().copied().cloned().zip(join_all(lookups).await));
        }
        for (id, library) in read {
            match library {
                Ok(library) => {
                    cached.insert(id, (Instant::now(), library));
                }
                Err(error) => tracing::debug!(%error, "could not read the library of a friend"),
            }
        }
        ids.iter()
            .filter_map(|id| Some((id.clone(), cached.get(id)?.1.clone())))
            .collect()
    }

    /// Minutes played by app, or `None` when the profile hides its games.
    async fn library_of(&self, key: &str, steam_id: &str) -> Result<Option<Library>> {
        let reply: Envelope<OwnedGames> = fetch_json(
            NAME,
            self.http
                .get(format!("{}/IPlayerService/GetOwnedGames/v1/", self.api))
                .query(&[
                    ("key", key),
                    ("steamid", steam_id),
                    ("include_played_free_games", "1"),
                ]),
        )
        .await?;
        Ok(reply.response.games.map(|games| {
            games
                .into_iter()
                .map(|game| (game.appid, game.playtime_forever))
                .collect()
        }))
    }
}
