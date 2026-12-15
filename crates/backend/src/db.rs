//! All SQL lives here.

use std::{
    collections::{HashMap, HashSet},
    path::Path,
    str::FromStr,
    time::Duration,
};

use anyhow::Context as _;
use chrono::{DateTime, NaiveDate, Utc};
use sqlx::{
    FromRow, QueryBuilder, Sqlite, SqliteConnection, SqlitePool, Transaction,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous},
    types::Json,
};
use uroboros_shared::{
    AccountArtwork, AccountList, BACKUP_VERSION, Backup, ChosenArtwork, FinishedEntry,
    FinishedInput, Game, GameInput, GameStatus, HiddenPlatformGame, HidePlatformGame, Library,
    LinkPlatformGame, LogoPlace, PageArt, Platform, PlatformGame, PlaySession, PlaySessionInput,
    Release, TimeToBeat,
};

use crate::error::{Error, Result};

/// What a sync needs to know of an account game it is about to replace.
#[derive(FromRow)]
struct LinkRow {
    external_id: String,
    list: String,
    game_id: Option<i64>,
    finished_id: Option<i64>,
    unlinked: bool,
}

/// Rows per INSERT, well under the limit of 32766 parameters.
const INSERT_CHUNK: usize = 500;

/// `platform_games` with what the user said of each one: the images, and whether to hide it. A macro, so that `concat!` can build
/// static queries with it.
macro_rules! platform_games {
    () => {
        "(SELECT p.*, a.cover_url AS chosen_cover_url, a.hero_url AS chosen_hero_url,
        a.logo_url AS chosen_logo_url, a.logo_place AS chosen_logo_place,
        COALESCE(a.cover_explicit, FALSE) AS chosen_cover_explicit,
        EXISTS (
            SELECT 1 FROM hidden_platform_games h
            WHERE h.platform = p.platform AND h.external_id = p.external_id
        ) AS hidden
    FROM platform_games p
    LEFT JOIN account_artwork a ON a.platform = p.platform AND a.external_id = p.external_id
    ) AS platform_games"
    };
}

#[derive(Clone)]
pub struct Db {
    pool: SqlitePool,
}

#[derive(FromRow)]
struct GameRow {
    id: i64,
    title: String,
    status: Option<String>,
    platform: Option<String>,
    started_on: Option<NaiveDate>,
    notes: String,
    cover_url: Option<String>,
    cover_explicit: bool,
    hero_url: Option<String>,
    logo_url: Option<String>,
    logo_place: Option<Json<LogoPlace>>,
    summary: Option<String>,
    release_date: Option<NaiveDate>,
    developer: Option<String>,
    genres: Json<Vec<String>>,
    igdb_id: Option<i64>,
    vndb_id: Option<String>,
    steam_app_id: Option<i64>,
    time_to_beat: Option<Json<TimeToBeat>>,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
}

impl From<GameRow> for Game {
    fn from(row: GameRow) -> Self {
        Self {
            id: row.id,
            data: GameInput {
                title: row.title,
                status: row.status.as_deref().and_then(GameStatus::parse),
                platform: row.platform,
                started_on: row.started_on,
                notes: row.notes,
                cover_url: row.cover_url,
                cover_explicit: row.cover_explicit,
                hero_url: row.hero_url,
                logo_url: row.logo_url,
                logo_place: row.logo_place.map(|place| place.0),
                summary: row.summary,
                release_date: row.release_date,
                developer: row.developer,
                genres: row.genres.0,
                igdb_id: row.igdb_id,
                vndb_id: row.vndb_id,
                steam_app_id: row.steam_app_id,
            },
            time_to_beat: row.time_to_beat.map(|times| times.0),
            created_at: row.created_at,
            updated_at: row.updated_at,
        }
    }
}

#[derive(FromRow)]
struct FinishedRow {
    id: i64,
    game_id: i64,
    started_on: Option<NaiveDate>,
    finished_on: Option<NaiveDate>,
    platform: Option<String>,
    notes: String,
    rating: Option<i16>,
}

impl From<FinishedRow> for FinishedEntry {
    fn from(row: FinishedRow) -> Self {
        Self {
            id: row.id,
            data: FinishedInput {
                game_id: row.game_id,
                started_on: row.started_on,
                finished_on: row.finished_on,
                platform: row.platform,
                notes: row.notes,
                rating: row.rating.and_then(|rating| rating.try_into().ok()),
            },
        }
    }
}

#[derive(FromRow)]
struct SessionRow {
    id: i64,
    game_id: i64,
    started_at: DateTime<Utc>,
    ended_at: DateTime<Utc>,
}

impl From<SessionRow> for PlaySession {
    fn from(row: SessionRow) -> Self {
        Self {
            id: row.id,
            data: PlaySessionInput {
                game_id: row.game_id,
                started_at: row.started_at,
                ended_at: row.ended_at,
            },
        }
    }
}

#[derive(FromRow)]
struct ArtworkRow {
    platform: String,
    external_id: String,
    cover_url: Option<String>,
    cover_explicit: bool,
    hero_url: Option<String>,
    logo_url: Option<String>,
    logo_place: Option<Json<LogoPlace>>,
}

impl ArtworkRow {
    fn into_domain(self) -> Option<AccountArtwork> {
        Some(AccountArtwork {
            platform: Platform::parse(&self.platform)?,
            external_id: self.external_id,
            artwork: ChosenArtwork {
                cover_url: self.cover_url,
                cover_explicit: self.cover_explicit,
                hero_url: self.hero_url,
                logo_url: self.logo_url,
                logo_place: self.logo_place.map(|place| place.0),
            },
        })
    }
}

#[derive(FromRow)]
struct PlatformGameRow {
    platform: String,
    external_id: String,
    name: String,
    list: String,
    image_url: Option<String>,
    cover_url: Option<String>,
    icon_url: Option<String>,
    image_explicit: bool,
    playtime_minutes: i64,
    last_played_at: Option<DateTime<Utc>>,
    trophy_progress: Option<i16>,
    system: Option<String>,
    added_at: Option<DateTime<Utc>>,
    started_on: Option<NaiveDate>,
    finished_on: Option<NaiveDate>,
    rating: Option<i16>,
    alternative_titles: Json<Vec<String>>,
    game_id: Option<i64>,
    finished_id: Option<i64>,
    unlinked: bool,
    hidden: bool,
    shared: bool,
    trophy_id: Option<String>,
    is_addition: bool,
    release: Option<Json<Release>>,
    chosen_cover_url: Option<String>,
    chosen_cover_explicit: bool,
    chosen_hero_url: Option<String>,
    chosen_logo_url: Option<String>,
    chosen_logo_place: Option<Json<LogoPlace>>,
}

impl PlatformGameRow {
    fn into_domain(self) -> Option<PlatformGame> {
        Some(PlatformGame {
            platform: Platform::parse(&self.platform)?,
            external_id: self.external_id,
            name: self.name,
            list: AccountList::parse(&self.list)?,
            image_url: self.image_url,
            cover_url: self.cover_url,
            icon_url: self.icon_url,
            image_explicit: self.image_explicit,
            playtime_minutes: self.playtime_minutes,
            last_played_at: self.last_played_at,
            trophy_progress: self.trophy_progress.and_then(|p| p.try_into().ok()),
            system: self.system,
            added_at: self.added_at,
            started_on: self.started_on,
            finished_on: self.finished_on,
            rating: self.rating.and_then(|rating| rating.try_into().ok()),
            alternative_titles: self.alternative_titles.0,
            game_id: self.game_id,
            finished_id: self.finished_id,
            unlinked: self.unlinked,
            hidden: self.hidden,
            shared: self.shared,
            trophy_id: self.trophy_id,
            is_addition: self.is_addition,
            release: self.release.map(|release| release.0),
            artwork: ChosenArtwork {
                cover_url: self.chosen_cover_url,
                cover_explicit: self.chosen_cover_explicit,
                hero_url: self.chosen_hero_url,
                logo_url: self.chosen_logo_url,
                logo_place: self.chosen_logo_place.map(|place| place.0),
            },
        })
    }
}

impl Db {
    /// Opens the file at `path`, creating it when missing, and applies the pending migrations.
    pub async fn open(path: &Path) -> anyhow::Result<Self> {
        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            // Readers go on while a sync writes.
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal)
            .foreign_keys(true)
            // Writes take turns: one waits for the other instead of failing.
            .busy_timeout(Duration::from_secs(30));
        let pool = SqlitePoolOptions::new()
            .max_connections(4)
            .connect_with(options)
            .await
            .with_context(|| format!("cannot open the database at {}", path.display()))?;
        Self::migrated(pool).await
    }

    /// A private database in memory, for tests. One connection, kept for as long as the pool,
    /// because each connection to `:memory:` is a database of its own.
    pub async fn temporary() -> anyhow::Result<Self> {
        let options = SqliteConnectOptions::from_str("sqlite::memory:")?.foreign_keys(true);
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .idle_timeout(None)
            .max_lifetime(None)
            .connect_with(options)
            .await?;
        Self::migrated(pool).await
    }

    /// A transaction that holds the write lock from its start. One that read first and wrote
    /// later would fail, instead of waiting, when another wrote in between.
    async fn write(&self) -> Result<Transaction<'static, Sqlite>> {
        Ok(self.pool.begin_with("BEGIN IMMEDIATE").await?)
    }

    async fn migrated(pool: SqlitePool) -> anyhow::Result<Self> {
        sqlx::migrate!()
            .run(&pool)
            .await
            .context("cannot apply the database migrations")?;
        Ok(Self { pool })
    }
    pub async fn library(&self) -> Result<Library> {
        let games: Vec<GameRow> = sqlx::query_as("SELECT * FROM games ORDER BY lower(title), id")
            .fetch_all(&self.pool)
            .await?;
        let finished: Vec<FinishedRow> = sqlx::query_as(
            "SELECT * FROM finished_entries ORDER BY finished_on DESC NULLS LAST, started_on DESC NULLS LAST, id DESC",
        )
        .fetch_all(&self.pool)
        .await?;
        let platform_games: Vec<PlatformGameRow> = sqlx::query_as(concat!(
            "SELECT * FROM ",
            platform_games!(),
            " ORDER BY last_played_at DESC NULLS LAST, finished_on DESC NULLS LAST,
                 added_at DESC NULLS LAST, name"
        ))
        .fetch_all(&self.pool)
        .await?;
        let sessions: Vec<SessionRow> =
            sqlx::query_as("SELECT * FROM play_sessions ORDER BY started_at DESC, id DESC")
                .fetch_all(&self.pool)
                .await?;
        Ok(Library {
            sessions: sessions.into_iter().map(PlaySession::from).collect(),
            games: games.into_iter().map(Game::from).collect(),
            finished: finished.into_iter().map(FinishedEntry::from).collect(),
            platform_games: platform_games
                .into_iter()
                .filter_map(PlatformGameRow::into_domain)
                .collect(),
        })
    }

    /// What the accounts have, games lent by the Steam family and hidden ones included: everything
    /// but what they only wish for.
    pub async fn owned_platform_games(&self) -> Result<Vec<PlatformGame>> {
        let rows: Vec<PlatformGameRow> = sqlx::query_as(concat!(
            "SELECT * FROM ",
            platform_games!(),
            " WHERE list <> $1"
        ))
        .bind(AccountList::Wishlist.as_str())
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .filter_map(PlatformGameRow::into_domain)
            .collect())
    }

    /// Every game of the catalogue, without the playthroughs and the accounts.
    pub async fn games(&self) -> Result<Vec<Game>> {
        let games: Vec<GameRow> = sqlx::query_as("SELECT * FROM games ORDER BY lower(title), id")
            .fetch_all(&self.pool)
            .await?;
        Ok(games.into_iter().map(Game::from).collect())
    }

    /// The best rating the user gave each game, over all of its playthroughs.
    pub async fn best_ratings(&self) -> Result<Vec<(i64, u8)>> {
        let rows: Vec<(i64, i16)> = sqlx::query_as(
            "SELECT game_id, MAX(rating) FROM finished_entries
             WHERE rating IS NOT NULL GROUP BY game_id",
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .filter_map(|(game, rating)| Some((game, rating.try_into().ok()?)))
            .collect())
    }

    /// The Portuguese of a text translated before.
    pub async fn translation(&self, source: &str) -> Result<Option<String>> {
        Ok(
            sqlx::query_scalar("SELECT translated FROM translations WHERE source = $1")
                .bind(source)
                .fetch_optional(&self.pool)
                .await?,
        )
    }

    pub async fn save_translation(&self, source: &str, translated: &str) -> Result<()> {
        sqlx::query(
            "INSERT INTO translations (source, translated, created_at) VALUES ($1, $2, $3)
             ON CONFLICT (source) DO UPDATE
             SET translated = excluded.translated, created_at = excluded.created_at",
        )
        .bind(source)
        .bind(translated)
        .bind(Utc::now())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// What was found of the icon of a game, if it was looked up: `Some(None)` when there was none,
    /// which is only believed since `missing_since`.
    pub async fn icon(
        &self,
        game: &str,
        missing_since: DateTime<Utc>,
    ) -> Result<Option<Option<String>>> {
        Ok(sqlx::query_scalar(
            "SELECT url FROM icons WHERE game = $1 AND (url IS NOT NULL OR looked_at > $2)",
        )
        .bind(game)
        .bind(missing_since)
        .fetch_optional(&self.pool)
        .await?)
    }

    pub async fn save_icon(&self, game: &str, url: Option<&str>) -> Result<()> {
        sqlx::query(
            "INSERT INTO icons (game, url, looked_at) VALUES ($1, $2, $3)
             ON CONFLICT (game) DO UPDATE SET url = excluded.url, looked_at = excluded.looked_at",
        )
        .bind(game)
        .bind(url)
        .bind(Utc::now())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// What was found for the top of the page of a game, and when.
    pub async fn page_art(&self, game: &str) -> Result<Option<(PageArt, DateTime<Utc>)>> {
        let row: Option<(Option<String>, Option<String>, DateTime<Utc>)> =
            sqlx::query_as("SELECT logo_url, hero_url, looked_at FROM page_art WHERE game = $1")
                .bind(game)
                .fetch_optional(&self.pool)
                .await?;
        Ok(row.map(|(logo_url, hero_url, looked_at)| (PageArt { logo_url, hero_url }, looked_at)))
    }

    pub async fn save_page_art(&self, game: &str, art: &PageArt) -> Result<()> {
        sqlx::query(
            "INSERT INTO page_art (game, logo_url, hero_url, looked_at) VALUES ($1, $2, $3, $4)
             ON CONFLICT (game) DO UPDATE SET logo_url = excluded.logo_url,
                 hero_url = excluded.hero_url, looked_at = excluded.looked_at",
        )
        .bind(game)
        .bind(&art.logo_url)
        .bind(&art.hero_url)
        .bind(Utc::now())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn game(&self, id: i64) -> Result<Game> {
        let mut connection = self.pool.acquire().await?;
        fetch_game(&mut connection, id).await
    }

    pub async fn create_game(&self, input: &GameInput) -> Result<Game> {
        let mut transaction = self.write().await?;
        let id = insert_game(&mut transaction, input).await?;
        let game = fetch_game(&mut transaction, id).await?;
        transaction.commit().await?;
        Ok(game)
    }

    pub async fn update_game(&self, id: i64, input: &GameInput) -> Result<Game> {
        let mut transaction = self.write().await?;
        let result = sqlx::query(
            "UPDATE games SET title = $1, status = $2, platform = $3, started_on = $4, notes = $5,
                 cover_url = $6, cover_explicit = $7, hero_url = $8, summary = $9, release_date = $10,
                 developer = $11, genres = $12, igdb_id = $13, vndb_id = $14, steam_app_id = $15,
                 updated_at = $16, logo_url = $18, logo_place = $19,
                 -- The times belong to the game they were looked up for. Another title or
                 -- IGDB game may be another game, so they are forgotten.
                 time_to_beat = CASE WHEN title = $1 AND igdb_id IS $13
                                     THEN time_to_beat END
             WHERE id = $17",
        )
        .bind(&input.title)
        .bind(input.status.map(GameStatus::as_str))
        .bind(&input.platform)
        .bind(input.started_on)
        .bind(&input.notes)
        .bind(&input.cover_url)
        .bind(input.cover_explicit)
        .bind(&input.hero_url)
        .bind(&input.summary)
        .bind(input.release_date)
        .bind(&input.developer)
        .bind(Json(&input.genres))
        .bind(input.igdb_id)
        .bind(&input.vndb_id)
        .bind(input.steam_app_id)
        .bind(Utc::now())
        .bind(id)
        .bind(&input.logo_url)
        .bind(input.logo_place.map(Json))
        .execute(&mut *transaction)
        .await?;
        found(result.rows_affected(), "game")?;
        // An account game that came with images of its own follows those of the catalogue, so that
        // it does not go back to the old ones when the game leaves.
        sqlx::query(
            "UPDATE account_artwork SET cover_url = $1, cover_explicit = $2, hero_url = $3,
                 logo_url = $5, logo_place = $6
             WHERE EXISTS (
                 SELECT 1 FROM platform_games p
                 WHERE p.game_id = $4 AND p.platform = account_artwork.platform
                   AND p.external_id = account_artwork.external_id)",
        )
        .bind(&input.cover_url)
        .bind(input.cover_explicit)
        .bind(&input.hero_url)
        .bind(id)
        .bind(&input.logo_url)
        .bind(input.logo_place.map(Json))
        .execute(&mut *transaction)
        .await?;
        let game = fetch_game(&mut transaction, id).await?;
        transaction.commit().await?;
        Ok(game)
    }

    /// Not a user edit, so `updated_at` stays.
    pub async fn set_time_to_beat(&self, id: i64, times: &TimeToBeat) -> Result<Game> {
        let mut transaction = self.write().await?;
        let result = sqlx::query("UPDATE games SET time_to_beat = $1 WHERE id = $2")
            .bind(Json(times))
            .bind(id)
            .execute(&mut *transaction)
            .await?;
        found(result.rows_affected(), "game")?;
        let game = fetch_game(&mut transaction, id).await?;
        transaction.commit().await?;
        Ok(game)
    }

    pub async fn delete_game(&self, id: i64) -> Result<()> {
        let result = sqlx::query("DELETE FROM games WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await?;
        found(result.rows_affected(), "game")
    }

    /// Records a finished playthrough. The game leaves the backlog, because the user has
    /// just said they are done with it.
    pub async fn create_finished(&self, input: &FinishedInput) -> Result<FinishedEntry> {
        let mut transaction = self.write().await?;
        let cleared =
            sqlx::query("UPDATE games SET status = NULL, started_on = NULL WHERE id = $1")
                .bind(input.game_id)
                .execute(&mut *transaction)
                .await?;
        found(cleared.rows_affected(), "game")?;
        let id = insert_finished(&mut transaction, input).await?;
        transaction.commit().await?;
        Ok(FinishedEntry {
            id,
            data: input.clone(),
        })
    }

    pub async fn update_finished(&self, id: i64, input: &FinishedInput) -> Result<FinishedEntry> {
        self.game(input.game_id).await?;
        let result = sqlx::query(
            "UPDATE finished_entries
             SET game_id = $1, started_on = $2, finished_on = $3, platform = $4, notes = $5, rating = $6
             WHERE id = $7",
        )
        .bind(input.game_id)
        .bind(input.started_on)
        .bind(input.finished_on)
        .bind(&input.platform)
        .bind(&input.notes)
        .bind(input.rating.map(i16::from))
        .bind(id)
        .execute(&self.pool)
        .await?;
        found(result.rows_affected(), "finished entry")?;
        Ok(FinishedEntry {
            id,
            data: input.clone(),
        })
    }

    pub async fn delete_finished(&self, id: i64) -> Result<()> {
        let result = sqlx::query("DELETE FROM finished_entries WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await?;
        found(result.rows_affected(), "finished entry")
    }

    /// Records a session. Sent again, as the desktop does after a failure, it only takes the later end.
    pub async fn record_session(&self, input: &PlaySessionInput) -> Result<PlaySession> {
        self.game(input.game_id).await?;
        let row: SessionRow = sqlx::query_as(
            "INSERT INTO play_sessions (game_id, started_at, ended_at) VALUES ($1, $2, $3)
             ON CONFLICT (game_id, started_at)
             DO UPDATE SET ended_at = max(play_sessions.ended_at, excluded.ended_at)
             RETURNING *",
        )
        .bind(input.game_id)
        .bind(input.started_at)
        .bind(input.ended_at)
        .fetch_one(&self.pool)
        .await?;
        Ok(row.into())
    }

    pub async fn delete_session(&self, id: i64) -> Result<()> {
        let result = sqlx::query("DELETE FROM play_sessions WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await?;
        found(result.rows_affected(), "play session")
    }

    /// Replaces what `platform` reported before, keeping the links the user made.
    /// `keep_wishlist` and `keep_shared` are for a sync that could not read them, `unread_wishes` for
    /// the part of the wishlist it could not read.
    ///
    /// Returns the catalogue games that were on the wishlist of the account and no longer are.
    pub async fn replace_platform_games(
        &self,
        platform: Platform,
        games: &[PlatformGame],
        unread_wishes: &[String],
        keep_wishlist: bool,
        keep_shared: bool,
    ) -> Result<Vec<i64>> {
        let mut transaction = self.write().await?;
        let before: Vec<LinkRow> = sqlx::query_as(
            "SELECT external_id, list, game_id, finished_id, unlinked FROM platform_games
             WHERE platform = $1 AND (game_id IS NOT NULL OR unlinked)",
        )
        .bind(platform.as_str())
        .fetch_all(&mut *transaction)
        .await?;
        let found: HashSet<&str> = games.iter().map(|g| g.external_id.as_str()).collect();
        // Steam leaves a wished game out of the wishlist when the family lends it, but the user did
        // not take it out.
        let still_wished: HashSet<&str> = games
            .iter()
            .filter(|game| game.list == AccountList::Wishlist || game.shared)
            .map(|game| game.external_id.as_str())
            .chain(unread_wishes.iter().map(String::as_str))
            .collect();
        let dropped = before
            .iter()
            .filter(|row| {
                let id = row.external_id.as_str();
                row.list == AccountList::Wishlist.as_str()
                    && !still_wished.contains(id)
                    // In another list, it left the wishlist even if that could not be read.
                    && (!keep_wishlist || found.contains(id))
            })
            .filter_map(|row| row.game_id)
            .collect();
        let links: HashMap<String, _> = before
            .into_iter()
            .map(|row| {
                (
                    row.external_id,
                    (row.game_id, row.finished_id, row.unlinked),
                )
            })
            .collect();

        sqlx::query(
            "DELETE FROM platform_games
             WHERE platform = $1 AND NOT ($3 AND shared)
               AND NOT (list = 'wishlist'
                        AND external_id NOT IN (SELECT value FROM json_each($4))
                        AND ($2 OR external_id IN (SELECT value FROM json_each($5))))",
        )
        .bind(platform.as_str())
        .bind(keep_wishlist)
        .bind(keep_shared)
        // A wished game that came back in another list, because it was bought, is replaced.
        .bind(Json(found.into_iter().collect::<Vec<_>>()))
        .bind(Json(unread_wishes))
        .execute(&mut *transaction)
        .await?;
        // One statement for many rows, parsed once.
        for chunk in games.chunks(INSERT_CHUNK) {
            let mut insert = QueryBuilder::new(
                "INSERT INTO platform_games (platform, external_id, name, list, image_url,
                     cover_url, icon_url, image_explicit, playtime_minutes, last_played_at,
                     trophy_progress, system, added_at, started_on, finished_on, rating, alternative_titles, game_id,
                     finished_id, unlinked, shared, trophy_id, is_addition, release) ",
            );
            insert.push_values(chunk, |mut row, game| {
                let (game_id, finished_id, unlinked) =
                    links.get(&game.external_id).copied().unwrap_or_default();
                row.push_bind(platform.as_str())
                    .push_bind(&game.external_id)
                    .push_bind(&game.name)
                    .push_bind(game.list.as_str())
                    .push_bind(&game.image_url)
                    .push_bind(&game.cover_url)
                    .push_bind(&game.icon_url)
                    .push_bind(game.image_explicit)
                    .push_bind(game.playtime_minutes)
                    .push_bind(game.last_played_at)
                    .push_bind(game.trophy_progress.map(i16::from))
                    .push_bind(&game.system)
                    .push_bind(game.added_at)
                    .push_bind(game.started_on)
                    .push_bind(game.finished_on)
                    .push_bind(game.rating.map(i16::from))
                    .push_bind(Json(&game.alternative_titles))
                    .push_bind(game_id)
                    .push_bind(finished_id)
                    .push_bind(unlinked)
                    .push_bind(game.shared)
                    .push_bind(&game.trophy_id)
                    .push_bind(game.is_addition)
                    .push_bind(game.release.map(Json));
            });
            insert
                .push(" ON CONFLICT DO NOTHING")
                .build()
                .execute(&mut *transaction)
                .await?;
        }
        transaction.commit().await?;
        Ok(dropped)
    }

    /// Games the user took off the wishlist of an account stop being wished for here too, unless
    /// another account still wishes for them. They stay in the catalogue, with no status.
    pub async fn drop_wishes(&self, game_ids: &[i64]) -> Result<()> {
        sqlx::query(
            "UPDATE games SET status = NULL, updated_at = $2
             WHERE id IN (SELECT value FROM json_each($1)) AND status = 'wishlist'
               AND NOT EXISTS (
                   SELECT 1 FROM platform_games
                   WHERE game_id = games.id AND list = 'wishlist')",
        )
        .bind(Json(game_ids))
        .bind(Utc::now())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn platform_game(
        &self,
        platform: Platform,
        external_id: &str,
    ) -> Result<PlatformGame> {
        let row: Option<PlatformGameRow> = sqlx::query_as(concat!(
            "SELECT * FROM ",
            platform_games!(),
            " WHERE platform = $1 AND external_id = $2"
        ))
        .bind(platform.as_str())
        .bind(external_id)
        .fetch_optional(&self.pool)
        .await?;
        row.and_then(PlatformGameRow::into_domain)
            .ok_or(Error::NotFound("platform game"))
    }

    /// Says which game, and which of its playthroughs, an account game is.
    pub async fn link_platform_game(&self, link: &LinkPlatformGame) -> Result<PlatformGame> {
        if let Some(id) = link.game_id {
            self.game(id).await?;
        }
        if let Some(id) = link.finished_id {
            let game_id: Option<i64> =
                sqlx::query_scalar("SELECT game_id FROM finished_entries WHERE id = $1")
                    .bind(id)
                    .fetch_optional(&self.pool)
                    .await?;
            let game_id = game_id.ok_or(Error::NotFound("finished entry"))?;
            if link.game_id != Some(game_id) {
                return Err(Error::Invalid(
                    "the finished entry is from another game".into(),
                ));
            }
        }
        // A sync that read the links before this one would write them back without it, so this
        // waits for the write lock as a sync does.
        let mut transaction = self.write().await?;
        let result = sqlx::query(
            "UPDATE platform_games SET game_id = $1, finished_id = $2, unlinked = $1 IS NULL
             WHERE platform = $3 AND external_id = $4",
        )
        .bind(link.game_id)
        .bind(link.finished_id)
        .bind(link.platform.as_str())
        .bind(&link.external_id)
        .execute(&mut *transaction)
        .await?;
        found(result.rows_affected(), "platform game")?;
        transaction.commit().await?;
        self.platform_game(link.platform, &link.external_id).await
    }

    /// The account games linked to a catalogue game.
    pub async fn platform_games_of(&self, game_id: i64) -> Result<Vec<PlatformGame>> {
        let rows: Vec<PlatformGameRow> = sqlx::query_as(concat!(
            "SELECT * FROM ",
            platform_games!(),
            " WHERE game_id = $1 ORDER BY platform, name"
        ))
        .bind(game_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .filter_map(PlatformGameRow::into_domain)
            .collect())
    }

    pub async fn hide_platform_game(&self, request: &HidePlatformGame) -> Result<PlatformGame> {
        // Checked first, so that a typo does not leave a hidden row for no game.
        self.platform_game(request.platform, &request.external_id)
            .await?;
        let query = if request.hidden {
            "INSERT INTO hidden_platform_games (platform, external_id, hidden_at)
             VALUES ($1, $2, $3) ON CONFLICT DO NOTHING"
        } else {
            "DELETE FROM hidden_platform_games WHERE platform = $1 AND external_id = $2"
        };
        sqlx::query(query)
            .bind(request.platform.as_str())
            .bind(&request.external_id)
            .bind(Utc::now())
            .execute(&self.pool)
            .await?;
        self.platform_game(request.platform, &request.external_id)
            .await
    }

    /// Sets the images of an account game, or with none of them takes them away.
    pub async fn set_account_artwork(&self, request: &AccountArtwork) -> Result<PlatformGame> {
        // Checked first, so that a typo does not leave images for no game.
        self.platform_game(request.platform, &request.external_id)
            .await?;
        let artwork = &request.artwork;
        let query = if artwork.is_empty() {
            sqlx::query("DELETE FROM account_artwork WHERE platform = $1 AND external_id = $2")
                .bind(request.platform.as_str())
                .bind(&request.external_id)
        } else {
            sqlx::query(
                "INSERT INTO account_artwork (platform, external_id, cover_url, cover_explicit,
                     hero_url, logo_url, logo_place)
                 VALUES ($1, $2, $3, $4, $5, $6, $7)
                 ON CONFLICT (platform, external_id) DO UPDATE SET cover_url = excluded.cover_url,
                     cover_explicit = excluded.cover_explicit, hero_url = excluded.hero_url,
                     logo_url = excluded.logo_url, logo_place = excluded.logo_place",
            )
            .bind(request.platform.as_str())
            .bind(&request.external_id)
            .bind(&artwork.cover_url)
            .bind(artwork.cover_explicit)
            .bind(&artwork.hero_url)
            .bind(&artwork.logo_url)
            .bind(artwork.logo_place.map(Json))
        };
        query.execute(&self.pool).await?;
        self.platform_game(request.platform, &request.external_id)
            .await
    }

    /// Links account games recognised by a sync. One the user has linked meanwhile is kept.
    pub async fn link_recognized(&self, links: &[LinkPlatformGame]) -> Result<()> {
        if links.is_empty() {
            return Ok(());
        }
        let mut transaction = self.write().await?;
        for link in links {
            sqlx::query(
                "UPDATE platform_games SET game_id = $1, finished_id = $2
                 WHERE platform = $3 AND external_id = $4 AND game_id IS NULL AND NOT unlinked",
            )
            .bind(link.game_id)
            .bind(link.finished_id)
            .bind(link.platform.as_str())
            .bind(&link.external_id)
            .execute(&mut *transaction)
            .await?;
        }
        transaction.commit().await?;
        Ok(())
    }

    /// Every table, ordered by key so that two backups of the same data are equal.
    pub async fn backup(&self) -> Result<Backup> {
        // One snapshot for every table, so that a sync running meanwhile cannot leave a link to
        // a row the backup does not have: a read transaction sees the database as it was at its
        // first read.
        let mut transaction = self.pool.begin().await?;
        let games: Vec<GameRow> = sqlx::query_as("SELECT * FROM games ORDER BY id")
            .fetch_all(&mut *transaction)
            .await?;
        let finished: Vec<FinishedRow> =
            sqlx::query_as("SELECT * FROM finished_entries ORDER BY id")
                .fetch_all(&mut *transaction)
                .await?;
        let platform_games: Vec<PlatformGameRow> = sqlx::query_as(concat!(
            "SELECT * FROM ",
            platform_games!(),
            " ORDER BY platform, external_id"
        ))
        .fetch_all(&mut *transaction)
        .await?;
        let hidden: Vec<(String, String, DateTime<Utc>)> = sqlx::query_as(
            "SELECT platform, external_id, hidden_at FROM hidden_platform_games
             ORDER BY platform, external_id",
        )
        .fetch_all(&mut *transaction)
        .await?;
        let artwork: Vec<ArtworkRow> = sqlx::query_as(
            "SELECT platform, external_id, cover_url, cover_explicit, hero_url, logo_url, logo_place
             FROM account_artwork ORDER BY platform, external_id",
        )
        .fetch_all(&mut *transaction)
        .await?;
        let sessions: Vec<SessionRow> = sqlx::query_as("SELECT * FROM play_sessions ORDER BY id")
            .fetch_all(&mut *transaction)
            .await?;
        transaction.commit().await?;
        Ok(Backup {
            play_sessions: sessions.into_iter().map(PlaySession::from).collect(),
            version: BACKUP_VERSION,
            created_at: Utc::now(),
            games: games.into_iter().map(Game::from).collect(),
            finished: finished.into_iter().map(FinishedEntry::from).collect(),
            platform_games: platform_games
                .into_iter()
                .filter_map(PlatformGameRow::into_domain)
                .collect(),
            hidden_platform_games: hidden
                .into_iter()
                .filter_map(|(platform, external_id, hidden_at)| {
                    Some(HiddenPlatformGame {
                        platform: Platform::parse(&platform)?,
                        external_id,
                        hidden_at,
                    })
                })
                .collect(),
            account_artwork: artwork
                .into_iter()
                .filter_map(ArtworkRow::into_domain)
                .collect(),
        })
    }

    /// Replaces everything with `backup`, ids included, in one transaction: a failure leaves
    /// the catalogue as it was. The caller checks that the links of the backup hold.
    pub async fn restore(&self, backup: &Backup) -> Result<()> {
        let mut transaction = self.write().await?;
        for delete in [
            "DELETE FROM play_sessions",
            "DELETE FROM hidden_platform_games",
            "DELETE FROM account_artwork",
            "DELETE FROM platform_games",
            "DELETE FROM finished_entries",
            "DELETE FROM games",
        ] {
            sqlx::query(delete).execute(&mut *transaction).await?;
        }

        for chunk in backup.games.chunks(INSERT_CHUNK) {
            let mut insert = QueryBuilder::new(
                "INSERT INTO games (id, title, status, platform, started_on, notes, cover_url,
                     cover_explicit, hero_url, summary, release_date, developer, genres, igdb_id,
                     vndb_id, steam_app_id, time_to_beat, created_at, updated_at, logo_url,
                     logo_place) ",
            );
            insert.push_values(chunk, |mut row, game| {
                let data = &game.data;
                row.push_bind(game.id)
                    .push_bind(&data.title)
                    .push_bind(data.status.map(GameStatus::as_str))
                    .push_bind(&data.platform)
                    .push_bind(data.started_on)
                    .push_bind(&data.notes)
                    .push_bind(&data.cover_url)
                    .push_bind(data.cover_explicit)
                    .push_bind(&data.hero_url)
                    .push_bind(&data.summary)
                    .push_bind(data.release_date)
                    .push_bind(&data.developer)
                    .push_bind(Json(&data.genres))
                    .push_bind(data.igdb_id)
                    .push_bind(&data.vndb_id)
                    .push_bind(data.steam_app_id)
                    .push_bind(game.time_to_beat.as_ref().map(Json))
                    .push_bind(game.created_at)
                    .push_bind(game.updated_at)
                    .push_bind(&data.logo_url)
                    .push_bind(data.logo_place.map(Json));
            });
            insert.build().execute(&mut *transaction).await?;
        }

        for chunk in backup.finished.chunks(INSERT_CHUNK) {
            let mut insert = QueryBuilder::new(
                "INSERT INTO finished_entries (id, game_id, started_on, finished_on, platform,
                     notes, rating) ",
            );
            insert.push_values(chunk, |mut row, entry| {
                let data = &entry.data;
                row.push_bind(entry.id)
                    .push_bind(data.game_id)
                    .push_bind(data.started_on)
                    .push_bind(data.finished_on)
                    .push_bind(&data.platform)
                    .push_bind(&data.notes)
                    .push_bind(data.rating.map(i16::from));
            });
            insert.build().execute(&mut *transaction).await?;
        }

        for chunk in backup.platform_games.chunks(INSERT_CHUNK) {
            let mut insert = QueryBuilder::new(
                "INSERT INTO platform_games (platform, external_id, name, list, image_url,
                     cover_url, icon_url, image_explicit, playtime_minutes, last_played_at,
                     trophy_progress, system, added_at, started_on, finished_on, rating, alternative_titles, game_id,
                     finished_id, unlinked, shared, trophy_id, is_addition, release) ",
            );
            insert.push_values(chunk, |mut row, game| {
                row.push_bind(game.platform.as_str())
                    .push_bind(&game.external_id)
                    .push_bind(&game.name)
                    .push_bind(game.list.as_str())
                    .push_bind(&game.image_url)
                    .push_bind(&game.cover_url)
                    .push_bind(&game.icon_url)
                    .push_bind(game.image_explicit)
                    .push_bind(game.playtime_minutes)
                    .push_bind(game.last_played_at)
                    .push_bind(game.trophy_progress.map(i16::from))
                    .push_bind(&game.system)
                    .push_bind(game.added_at)
                    .push_bind(game.started_on)
                    .push_bind(game.finished_on)
                    .push_bind(game.rating.map(i16::from))
                    .push_bind(Json(&game.alternative_titles))
                    .push_bind(game.game_id)
                    .push_bind(game.finished_id)
                    .push_bind(game.unlinked)
                    .push_bind(game.shared)
                    .push_bind(&game.trophy_id)
                    .push_bind(game.is_addition)
                    .push_bind(game.release.map(Json));
            });
            insert.build().execute(&mut *transaction).await?;
        }

        for chunk in backup.hidden_platform_games.chunks(INSERT_CHUNK) {
            let mut insert = QueryBuilder::new(
                "INSERT INTO hidden_platform_games (platform, external_id, hidden_at) ",
            );
            insert.push_values(chunk, |mut row, hidden| {
                row.push_bind(hidden.platform.as_str())
                    .push_bind(&hidden.external_id)
                    .push_bind(hidden.hidden_at);
            });
            insert.build().execute(&mut *transaction).await?;
        }

        for chunk in backup.account_artwork.chunks(INSERT_CHUNK) {
            let mut insert = QueryBuilder::new(
                "INSERT INTO account_artwork (platform, external_id, cover_url, cover_explicit,
                     hero_url, logo_url, logo_place) ",
            );
            insert.push_values(chunk, |mut row, given| {
                row.push_bind(given.platform.as_str())
                    .push_bind(&given.external_id)
                    .push_bind(&given.artwork.cover_url)
                    .push_bind(given.artwork.cover_explicit)
                    .push_bind(&given.artwork.hero_url)
                    .push_bind(&given.artwork.logo_url)
                    .push_bind(given.artwork.logo_place.map(Json));
            });
            insert.build().execute(&mut *transaction).await?;
        }

        for chunk in backup.play_sessions.chunks(INSERT_CHUNK) {
            let mut insert =
                QueryBuilder::new("INSERT INTO play_sessions (id, game_id, started_at, ended_at) ");
            insert.push_values(chunk, |mut row, session| {
                row.push_bind(session.id)
                    .push_bind(session.data.game_id)
                    .push_bind(session.data.started_at)
                    .push_bind(session.data.ended_at);
            });
            insert.build().execute(&mut *transaction).await?;
        }

        transaction.commit().await?;
        Ok(())
    }
}
fn found(rows: u64, what: &'static str) -> Result<()> {
    if rows == 0 {
        Err(Error::NotFound(what))
    } else {
        Ok(())
    }
}

async fn fetch_game(connection: &mut SqliteConnection, id: i64) -> Result<Game> {
    let row: Option<GameRow> = sqlx::query_as("SELECT * FROM games WHERE id = $1")
        .bind(id)
        .fetch_optional(connection)
        .await?;
    row.map(Game::from).ok_or(Error::NotFound("game"))
}

async fn insert_game(connection: &mut SqliteConnection, input: &GameInput) -> Result<i64> {
    let now = Utc::now();
    let id = sqlx::query_scalar(
        "INSERT INTO games (title, status, platform, started_on, notes, cover_url,
             cover_explicit, hero_url, summary, release_date, developer, genres, igdb_id,
             vndb_id, steam_app_id, created_at, updated_at, logo_url, logo_place)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18, $19)
         RETURNING id",
    )
    .bind(&input.title)
    .bind(input.status.map(GameStatus::as_str))
    .bind(&input.platform)
    .bind(input.started_on)
    .bind(&input.notes)
    .bind(&input.cover_url)
    .bind(input.cover_explicit)
    .bind(&input.hero_url)
    .bind(&input.summary)
    .bind(input.release_date)
    .bind(&input.developer)
    .bind(Json(&input.genres))
    .bind(input.igdb_id)
    .bind(&input.vndb_id)
    .bind(input.steam_app_id)
    .bind(now)
    .bind(now)
    .bind(&input.logo_url)
    .bind(input.logo_place.map(Json))
    .fetch_one(connection)
    .await?;
    Ok(id)
}

async fn insert_finished(connection: &mut SqliteConnection, input: &FinishedInput) -> Result<i64> {
    let id = sqlx::query_scalar(
        "INSERT INTO finished_entries (game_id, started_on, finished_on, platform, notes, rating)
         VALUES ($1, $2, $3, $4, $5, $6)
         RETURNING id",
    )
    .bind(input.game_id)
    .bind(input.started_on)
    .bind(input.finished_on)
    .bind(&input.platform)
    .bind(&input.notes)
    .bind(input.rating.map(i16::from))
    .fetch_one(connection)
    .await?;
    Ok(id)
}
