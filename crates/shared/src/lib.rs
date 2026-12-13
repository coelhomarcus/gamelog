//! Domain types and API payloads shared by the server and the desktop app.

use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};

/// Where a game stands in the backlog.
///
/// There is deliberately no `Finished` variant: finishing a game is recorded by hand as a
/// [`FinishedEntry`], never derived from a status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GameStatus {
    Playing,
    Backlog,
    Wishlist,
    Paused,
    Dropped,
}

impl GameStatus {
    pub const ALL: [Self; 5] = [
        Self::Playing,
        Self::Backlog,
        Self::Wishlist,
        Self::Paused,
        Self::Dropped,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Playing => "playing",
            Self::Backlog => "backlog",
            Self::Wishlist => "wishlist",
            Self::Paused => "paused",
            Self::Dropped => "dropped",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|s| s.as_str() == value)
    }
}

/// The editable part of a game. Updates replace every field.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GameInput {
    pub title: String,
    pub status: Option<GameStatus>,
    pub platform: Option<String>,
    pub started_on: Option<NaiveDate>,
    pub notes: String,
    pub cover_url: Option<String>,
    /// The cover was flagged as sexual or violent by its source.
    pub cover_explicit: bool,
    pub hero_url: Option<String>,
    pub summary: Option<String>,
    pub release_date: Option<NaiveDate>,
    pub developer: Option<String>,
    pub genres: Vec<String>,
    pub igdb_id: Option<i64>,
    pub vndb_id: Option<String>,
    pub steam_app_id: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Game {
    pub id: i64,
    #[serde(flatten)]
    pub data: GameInput,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// The editable part of one completed playthrough.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FinishedInput {
    pub game_id: i64,
    pub started_on: Option<NaiveDate>,
    pub finished_on: Option<NaiveDate>,
    pub platform: Option<String>,
    pub notes: String,
    /// 1 to 10.
    pub rating: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FinishedEntry {
    pub id: i64,
    #[serde(flatten)]
    pub data: FinishedInput,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Platform {
    Steam,
    Playstation,
}

impl Platform {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Steam => "steam",
            Self::Playstation => "playstation",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        [Self::Steam, Self::Playstation]
            .into_iter()
            .find(|p| p.as_str() == value)
    }
}

/// A game reported by a platform account. It is not part of the catalogue until the user
/// adds it, at which point `game_id` points to the catalogue entry.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlatformGame {
    pub platform: Platform,
    pub external_id: String,
    pub name: String,
    pub image_url: Option<String>,
    pub playtime_minutes: i64,
    pub last_played_at: Option<DateTime<Utc>>,
    /// Trophy completion percentage.
    pub trophy_progress: Option<u8>,
    /// Console generation, such as "PS5".
    pub system: Option<String>,
    pub game_id: Option<i64>,
}

/// Adds a platform game to the catalogue, or links it to a game that is already there.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AddPlatformGame {
    pub platform: Platform,
    pub external_id: String,
    /// Link to this game instead of creating one.
    pub game_id: Option<i64>,
    pub status: Option<GameStatus>,
}

/// Everything the desktop app needs, fetched in one request.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Library {
    pub games: Vec<Game>,
    pub finished: Vec<FinishedEntry>,
    pub platform_games: Vec<PlatformGame>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Provider {
    Igdb,
    Vndb,
    Steam,
}

impl Provider {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Igdb => "igdb",
            Self::Vndb => "vndb",
            Self::Steam => "steam",
        }
    }
}

/// A game found in a metadata provider.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SearchResult {
    pub provider: Provider,
    pub external_id: String,
    pub title: String,
    /// Other names the provider knows, used only for matching.
    #[serde(default)]
    pub alternative_titles: Vec<String>,
    pub cover_url: Option<String>,
    pub cover_explicit: bool,
    pub hero_url: Option<String>,
    pub summary: Option<String>,
    pub release_date: Option<NaiveDate>,
    pub developer: Option<String>,
    pub genres: Vec<String>,
    pub platforms: Vec<String>,
}

impl SearchResult {
    /// Copies provider metadata into `input`. What the user typed (title, status, dates,
    /// notes) is left alone, and a field the provider does not know keeps its value.
    pub fn apply_to(&self, input: &mut GameInput) {
        if self.cover_url.is_some() {
            input.cover_url = self.cover_url.clone();
            input.cover_explicit = self.cover_explicit;
        }
        replace_if_some(&mut input.hero_url, &self.hero_url);
        replace_if_some(&mut input.summary, &self.summary);
        replace_if_some(&mut input.release_date, &self.release_date);
        replace_if_some(&mut input.developer, &self.developer);
        if !self.genres.is_empty() {
            input.genres = self.genres.clone();
        }
        match self.provider {
            Provider::Igdb => input.igdb_id = self.external_id.parse().ok(),
            Provider::Steam => input.steam_app_id = self.external_id.parse().ok(),
            Provider::Vndb => input.vndb_id = Some(self.external_id.clone()),
        }
    }
}

fn replace_if_some<T: Clone>(target: &mut Option<T>, source: &Option<T>) {
    if source.is_some() {
        target.clone_from(source);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtworkKind {
    Cover,
    Hero,
}

/// An image offered by SteamGridDB.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Artwork {
    pub url: String,
    pub thumb_url: String,
    pub explicit: bool,
}

/// Which integrations have credentials on the server.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IntegrationStatus {
    pub igdb: bool,
    pub vndb: bool,
    pub steam: bool,
    pub playstation: bool,
    pub steamgriddb: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportReport {
    pub games_created: usize,
    pub finished_created: usize,
    pub rows_skipped: usize,
    /// Rows that were imported as written but look wrong.
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SyncReport {
    pub total: usize,
}

/// Outcome of automatic metadata matching. `game` is `None` when nothing matched safely.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MatchReport {
    pub game: Option<Game>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ErrorBody {
    pub error: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_round_trips_through_its_database_name() {
        for status in GameStatus::ALL {
            assert_eq!(GameStatus::parse(status.as_str()), Some(status));
            let json = serde_json::to_string(&status).unwrap();
            assert_eq!(json, format!("\"{}\"", status.as_str()));
        }
        assert_eq!(GameStatus::parse("finished"), None);
    }

    #[test]
    fn applying_metadata_keeps_user_fields() {
        let mut input = GameInput {
            title: "My title".into(),
            notes: "note".into(),
            summary: Some("old".into()),
            ..Default::default()
        };
        let result = SearchResult {
            provider: Provider::Steam,
            external_id: "42".into(),
            title: "Provider title".into(),
            alternative_titles: vec![],
            cover_url: Some("cover".into()),
            cover_explicit: true,
            hero_url: None,
            summary: None,
            release_date: None,
            developer: Some("Dev".into()),
            genres: vec![],
            platforms: vec![],
        };
        result.apply_to(&mut input);
        assert_eq!(input.title, "My title");
        assert_eq!(input.notes, "note");
        assert_eq!(input.summary.as_deref(), Some("old"));
        assert_eq!(input.steam_app_id, Some(42));
        assert!(input.cover_explicit);
    }
}
