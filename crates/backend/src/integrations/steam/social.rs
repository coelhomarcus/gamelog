//! The friends: who they are, what they own and what they played lately.

use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};

use chrono::DateTime;
use futures_util::future::join_all;
use reqwest::StatusCode;
use serde::Deserialize;
use uroboros_shared::{Friend, FriendGame, FriendOwner, Presence, TrendingGame};

use base64::Engine as _;

use super::{
    ASSET_BASE, DETAILS_CHUNK, Envelope, Library, NAME, Played, Recent, Steam, account::OwnedGames,
    session::Auth,
};
use crate::{
    config::SteamCredentials,
    error::{Error, Result},
    integrations::{Profile, fetch_json},
};

/// People rarely make friends, and what they are doing is asked apart.
const FRIEND_LIST_LIFETIME: Duration = Duration::from_secs(60 * 60);
/// Ids per request for player summaries, the most Steam takes.
const PLAYERS_CHUNK: usize = 100;

/// Two weeks of play change by the hour at most.
const RECENT_LIFETIME: Duration = Duration::from_secs(60 * 60);
/// Games shown as played by the friends.
const MAX_TRENDING: usize = 20;

#[derive(Debug, Clone, Deserialize)]
pub(super) struct RecentGame {
    appid: i64,
    #[serde(default)]
    name: String,
    #[serde(default)]
    playtime_2weeks: i64,
}

#[derive(Deserialize)]
struct RecentGames {
    /// Absent when the profile hides its games, and when nothing was played.
    games: Option<Recent>,
}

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

    /// At most [`PLAYERS_CHUNK`] `ids`. The key's summaries name the game each one plays; without
    /// the key, the session reads what Steam's own apps show of them.
    async fn players(
        &self,
        credentials: &SteamCredentials,
        ids: &[&str],
    ) -> Result<Vec<PlayerSummary>> {
        let Some(key) = Steam::key(credentials) else {
            return self.linked_players(credentials, ids).await;
        };
        let reply: Envelope<PlayerSummaries> = fetch_json(
            NAME,
            self.http
                .get(format!("{}/ISteamUser/GetPlayerSummaries/v2/", self.api))
                .query(&[key.pair(), ("steamids", ids.join(",").as_str())]),
        )
        .await?;
        Ok(reply.response.players)
    }

    /// The players as the session sees them. Their game comes as an app, named by the store.
    async fn linked_players(
        &self,
        credentials: &SteamCredentials,
        ids: &[&str],
    ) -> Result<Vec<PlayerSummary>> {
        let auth = self.auth(credentials).await?;
        let indexed: Vec<(String, &str)> = (ids.iter().enumerate())
            .map(|(index, id)| (format!("steamids[{index}]"), *id))
            .collect();
        let reply: Envelope<LinkDetails> = fetch_json(
            NAME,
            self.http
                .get(format!(
                    "{}/IPlayerService/GetPlayerLinkDetails/v1/",
                    self.api
                ))
                .query(&[auth.pair()])
                .query(&indexed),
        )
        .await?;
        let accounts = reply.response.accounts;
        let playing: Vec<i64> = (accounts.iter())
            .filter(|account| account.private_data.game_extra_info.is_none())
            .filter_map(|account| account.private_data.store_app())
            .collect();
        // Without names the friends still show, only not what they play.
        let names: HashMap<i64, String> = match playing.is_empty() {
            true => HashMap::new(),
            false => (self.store_items(&playing).await.unwrap_or_default())
                .into_iter()
                .filter_map(|item| Some((item.appid?, item.name?)))
                .collect(),
        };
        Ok(accounts
            .into_iter()
            .filter_map(|account| account.into_summary(&names))
            .collect())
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
        // The session reads the list even when the profile hides it, unless Steam refused it.
        let by_key =
            Steam::key(credentials).is_some() && (self.session.is_none() || self.is_refused());
        let ids = match by_key {
            true => self.listed_friend_ids(credentials).await?,
            false => Some(self.session_friend_ids(credentials).await?),
        };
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
        let key = Steam::key(credentials).ok_or(Error::NotConfigured(NAME))?;
        let response = self
            .http
            .get(format!("{}/ISteamUser/GetFriendList/v1/", self.api))
            .query(&[
                key.pair(),
                ("steamid", credentials.steam_id.as_str()),
                ("relationship", "friend"),
            ])
            .send()
            .await
            .map_err(|e| Error::http(NAME, e))?;
        match response.status() {
            // A wrong key is 403. This is a list only its owner may see.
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

    /// The list as the owner's session reads it, private or not.
    async fn session_friend_ids(&self, credentials: &SteamCredentials) -> Result<Vec<String>> {
        let auth = self.auth(credentials).await?;
        let reply: Envelope<SessionFriends> = fetch_json(
            NAME,
            self.http
                .get(format!(
                    "{}/IFriendsListService/GetFriendsList/v1/",
                    self.api
                ))
                .query(&[auth.pair()]),
        )
        .await?;
        let friends = reply.response.friendslist.unwrap_or_default().friends;
        Ok(friends
            .into_iter()
            // The list also holds requests and blocked players.
            .filter(|friend| friend.efriendrelationship == FRIEND)
            .filter_map(|friend| id_text(&friend.ulfriendid))
            .collect())
    }
}

/// `EFriendRelationship::Friend`.
const FRIEND: u32 = 3;
/// What Steam shows for a player who never chose an avatar.
const DEFAULT_AVATAR: &str = "fef49e7fa7e1997310d705b2a6158ff8dc1cdfeb";
const AVATAR_BASE: &str = "https://avatars.steamstatic.com";

#[derive(Deserialize)]
struct SessionFriends {
    friendslist: Option<SessionFriendList>,
}

#[derive(Default, Deserialize)]
struct SessionFriendList {
    #[serde(default)]
    friends: Vec<SessionFriend>,
}

#[derive(Deserialize)]
struct SessionFriend {
    /// 64 bits, which Steam writes as text.
    ulfriendid: serde_json::Value,
    #[serde(default)]
    efriendrelationship: u32,
}

#[derive(Deserialize)]
struct LinkDetails {
    #[serde(default)]
    accounts: Vec<LinkedAccount>,
}

#[derive(Deserialize)]
struct LinkedAccount {
    public_data: PublicData,
    #[serde(default)]
    private_data: PrivateData,
}

#[derive(Deserialize)]
struct PublicData {
    steamid: serde_json::Value,
    #[serde(default)]
    persona_name: String,
    /// The SHA-1 of the avatar, in base64.
    sha_digest_avatar: Option<String>,
}

#[derive(Default, Deserialize)]
struct PrivateData {
    #[serde(default)]
    persona_state: i64,
    /// An app of the store, or above them a program added by hand.
    game_id: Option<serde_json::Value>,
    /// The name of a game outside the store.
    game_extra_info: Option<String>,
    last_logoff_time: Option<i64>,
}

impl PrivateData {
    fn store_app(&self) -> Option<i64> {
        let id = id_text(self.game_id.as_ref()?)?.parse::<u32>().ok()?;
        (id > 0).then_some(i64::from(id))
    }
}

impl LinkedAccount {
    fn into_summary(self, names: &HashMap<i64, String>) -> Option<PlayerSummary> {
        let private = self.private_data;
        let app = private.store_app();
        let game = (private.game_extra_info.clone())
            .filter(|name| !name.trim().is_empty())
            .or_else(|| names.get(&app?).cloned());
        Some(PlayerSummary {
            steamid: id_text(&self.public_data.steamid)?,
            personaname: self.public_data.persona_name,
            avatarfull: Some(avatar_url(self.public_data.sha_digest_avatar.as_deref())),
            personastate: u8::try_from(private.persona_state).unwrap_or(0),
            gameid: game.as_ref().and(app).map(|app| app.to_string()),
            gameextrainfo: game,
            lastlogoff: private.last_logoff_time,
        })
    }
}

/// The address of an avatar from its digest.
fn avatar_url(digest: Option<&str>) -> String {
    let hex = digest
        .and_then(|digest| {
            base64::engine::general_purpose::STANDARD
                .decode(digest)
                .ok()
        })
        .filter(|bytes| bytes.iter().any(|byte| *byte != 0))
        .map(|bytes| bytes.iter().map(|byte| format!("{byte:02x}")).collect())
        .unwrap_or_else(|| DEFAULT_AVATAR.to_owned());
    format!("{AVATAR_BASE}/{hex}_full.jpg")
}

/// An id of 64 bits, which Steam writes as text, or as a number in older replies.
fn id_text(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(text) if !text.is_empty() => Some(text.clone()),
        serde_json::Value::Number(number) => Some(number.to_string()),
        _ => None,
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
        let auth = self.auth(credentials).await?;
        let libraries = self.libraries_of(&auth, &ids).await;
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
    async fn libraries_of(&self, auth: &Auth, ids: &[String]) -> HashMap<String, Option<Library>> {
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
            let lookups = chunk.iter().map(|id| self.library_of(auth, id));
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
    async fn library_of(&self, auth: &Auth, steam_id: &str) -> Result<Option<Library>> {
        let reply: Envelope<OwnedGames> = fetch_json(
            NAME,
            self.http
                .get(format!("{}/IPlayerService/GetOwnedGames/v1/", self.api))
                .query(&[
                    auth.pair(),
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

impl Steam {
    /// The games the friends played most in the last two weeks: those more friends played first,
    /// then those played longer. Empty when the friend list is private. Friends whose profiles hide
    /// their games are left out, and so are the games `is_owned` says the user has, by app and name.
    pub async fn trending(
        &self,
        is_owned: impl Fn(i64, &str) -> bool,
    ) -> Result<Vec<TrendingGame>> {
        let credentials = self
            .credentials
            .as_ref()
            .ok_or(Error::NotConfigured(NAME))?;
        let Some(ids) = self.friend_ids(credentials).await? else {
            return Ok(vec![]);
        };
        let auth = self.auth(credentials).await?;
        let recent = self.recent_of(&auth, &ids).await;
        // By app: its name and who played it for how long, in the order of the friend list.
        let mut games: HashMap<i64, Played> = HashMap::new();
        for id in &ids {
            let Some(Some(played)) = recent.get(id) else {
                continue;
            };
            for game in played.iter().filter(|game| game.playtime_2weeks > 0) {
                let entry = games
                    .entry(game.appid)
                    .or_insert_with(|| (game.name.clone(), Vec::new()));
                entry.1.push((id.clone(), game.playtime_2weeks));
            }
        }
        let mut ranked: Vec<(i64, Played)> = games
            .into_iter()
            .filter(|(app, (name, _))| !is_owned(*app, name))
            .collect();
        ranked.sort_by_key(|(app, (_, players))| {
            let minutes: i64 = players.iter().map(|(_, minutes)| minutes).sum();
            (
                std::cmp::Reverse(players.len()),
                std::cmp::Reverse(minutes),
                *app,
            )
        });
        // The store says what each app is: friends run software too, which no one is "playing". It
        // also gives the art. Asked in parts, the most played first, until there are enough.
        let mut headers: HashMap<i64, String> = HashMap::new();
        let mut kept: Vec<(i64, Played)> = Vec::new();
        let mut ranked = ranked.into_iter().peekable();
        while kept.len() < MAX_TRENDING && ranked.peek().is_some() {
            let part: Vec<(i64, Played)> = ranked.by_ref().take(DETAILS_CHUNK).collect();
            let apps: Vec<i64> = part.iter().map(|(app, _)| *app).collect();
            // Without the store, all are kept, and the plain address is right for most games.
            let items = self.store_items(&apps).await.unwrap_or_default();
            let not_games: HashSet<i64> = (items.iter())
                .filter(|item| !item.is_game())
                .filter_map(|item| item.appid)
                .collect();
            headers.extend(
                items
                    .into_iter()
                    .filter_map(|item| Some((item.appid?, item.banner()?))),
            );
            kept.extend(part.into_iter().filter(|(app, _)| !not_games.contains(app)));
        }
        kept.truncate(MAX_TRENDING);
        let ranked = kept;

        let mut who: Vec<&str> = ranked
            .iter()
            .flat_map(|(_, (_, players))| players.iter().map(|(id, _)| id.as_str()))
            .collect();
        who.sort_unstable();
        who.dedup();
        let mut people: HashMap<String, PlayerSummary> = HashMap::new();
        for chunk in who.chunks(PLAYERS_CHUNK) {
            let players = self.players(credentials, chunk).await?;
            people.extend(players.into_iter().map(|p| (p.steamid.clone(), p)));
        }
        Ok(ranked
            .into_iter()
            .map(|(app, (name, players))| {
                let mut players: Vec<FriendOwner> = players
                    .into_iter()
                    .filter_map(|(id, minutes)| {
                        let person = people.get(&id)?;
                        Some(FriendOwner {
                            id,
                            name: person.personaname.clone(),
                            avatar_url: person.avatarfull.clone(),
                            playtime_minutes: minutes,
                        })
                    })
                    .collect();
                players.sort_by_key(|player| std::cmp::Reverse(player.playtime_minutes));
                TrendingGame {
                    steam_app_id: app,
                    name,
                    image_url: Some(
                        headers
                            .get(&app)
                            .cloned()
                            .unwrap_or_else(|| format!("{ASSET_BASE}/steam/apps/{app}/header.jpg")),
                    ),
                    players,
                }
            })
            .collect())
    }

    /// What each of `ids` played lately, from memory when it was read in the last hour. What could
    /// not be read is not remembered, so that it is asked again next time.
    async fn recent_of(&self, auth: &Auth, ids: &[String]) -> HashMap<String, Option<Recent>> {
        let mut cached = self.recent.lock().await;
        let missing: Vec<&String> = ids
            .iter()
            .filter(|id| {
                cached
                    .get(*id)
                    .is_none_or(|(since, _)| since.elapsed() >= RECENT_LIFETIME)
            })
            .collect();
        for chunk in missing.chunks(LIBRARY_REQUESTS) {
            let lookups = chunk.iter().map(|id| self.recent_games(auth, id));
            for (id, found) in chunk.iter().zip(join_all(lookups).await) {
                match found {
                    Ok(found) => {
                        cached.insert((*id).clone(), (Instant::now(), found));
                    }
                    Err(error) => tracing::debug!(%error, "could not read what a friend played"),
                }
            }
        }
        ids.iter()
            .filter_map(|id| Some((id.clone(), cached.get(id)?.1.clone())))
            .collect()
    }

    /// The games one player played in the last two weeks, or `None` when the profile hides them.
    /// A profile that played nothing says so the same way, which is the same for this purpose.
    async fn recent_games(&self, auth: &Auth, steam_id: &str) -> Result<Option<Recent>> {
        let reply: Envelope<RecentGames> = fetch_json(
            NAME,
            self.http
                .get(format!(
                    "{}/IPlayerService/GetRecentlyPlayedGames/v1/",
                    self.api
                ))
                .query(&[auth.pair(), ("steamid", steam_id), ("count", "0")]),
        )
        .await?;
        Ok(reply.response.games)
    }
}
