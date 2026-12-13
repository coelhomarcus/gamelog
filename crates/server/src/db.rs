//! All SQL lives here.

use std::collections::HashMap;

use anyhow::Context as _;
use chrono::{DateTime, NaiveDate, Utc};
use gamelog_shared::{
    AccountList, FinishedEntry, FinishedInput, Game, GameInput, GameStatus, HidePlatformGame,
    Library, LinkPlatformGame, Platform, PlatformGame, TimeToBeat,
};
use sqlx::{
    FromRow, PgConnection, PgPool, QueryBuilder,
    postgres::{PgConnectOptions, PgPoolOptions},
    types::Json,
};

use crate::error::{Error, Result};

/// Rows per INSERT, well under the limit of 65535 parameters.
const INSERT_CHUNK: usize = 500;

/// `platform_games` with whether the user hid each one. A macro, so that `concat!` can build
/// static queries with it.
macro_rules! platform_games {
    () => {
        "(SELECT p.*, EXISTS (
        SELECT 1 FROM hidden_platform_games h
        WHERE h.platform = p.platform AND h.external_id = p.external_id
    ) AS hidden FROM platform_games p) AS platform_games"
    };
}

#[derive(Clone)]
pub struct Db {
    pool: PgPool,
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
struct PlatformGameRow {
    platform: String,
    external_id: String,
    name: String,
    list: String,
    image_url: Option<String>,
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
}

impl PlatformGameRow {
    fn into_domain(self) -> Option<PlatformGame> {
        Some(PlatformGame {
            platform: Platform::parse(&self.platform)?,
            external_id: self.external_id,
            name: self.name,
            list: AccountList::parse(&self.list)?,
            image_url: self.image_url,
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
        })
    }
}

impl Db {
    /// Connects and applies the pending migrations. The pool keeps retrying for a while when
    /// the database is still starting, and sqlx holds a lock so that two servers starting
    /// together do not migrate at the same time.
    pub async fn open(options: PgConnectOptions) -> anyhow::Result<Self> {
        let pool = PgPoolOptions::new()
            .max_connections(5)
            .connect_with(options)
            .await
            .context("cannot connect to PostgreSQL")?;
        Self::migrated(pool).await
    }

    /// A private database for tests. Tables are created in the temporary schema of a single
    /// connection, so the real ones are never touched and nothing is left behind.
    pub async fn temporary(options: PgConnectOptions) -> anyhow::Result<Self> {
        let pool = PgPoolOptions::new()
            .max_connections(1)
            .idle_timeout(None)
            .max_lifetime(None)
            .connect_with(options.options([("search_path", "pg_temp")]))
            .await?;
        Self::migrated(pool).await
    }

    async fn migrated(pool: PgPool) -> anyhow::Result<Self> {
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
        Ok(Library {
            games: games.into_iter().map(Game::from).collect(),
            finished: finished.into_iter().map(FinishedEntry::from).collect(),
            platform_games: platform_games
                .into_iter()
                .filter_map(PlatformGameRow::into_domain)
                .collect(),
        })
    }

    pub async fn game(&self, id: i64) -> Result<Game> {
        let mut connection = self.pool.acquire().await?;
        fetch_game(&mut connection, id).await
    }

    pub async fn create_game(&self, input: &GameInput) -> Result<Game> {
        let mut transaction = self.pool.begin().await?;
        let id = insert_game(&mut transaction, input).await?;
        let game = fetch_game(&mut transaction, id).await?;
        transaction.commit().await?;
        Ok(game)
    }

    pub async fn update_game(&self, id: i64, input: &GameInput) -> Result<Game> {
        let mut transaction = self.pool.begin().await?;
        let result = sqlx::query(
            "UPDATE games SET title = $1, status = $2, platform = $3, started_on = $4, notes = $5,
                 cover_url = $6, cover_explicit = $7, hero_url = $8, summary = $9, release_date = $10,
                 developer = $11, genres = $12, igdb_id = $13, vndb_id = $14, steam_app_id = $15,
                 updated_at = $16,
                 -- The times belong to the game they were looked up for. Another title or
                 -- IGDB game may be another game, so they are forgotten.
                 time_to_beat = CASE WHEN title = $1 AND igdb_id IS NOT DISTINCT FROM $13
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
        .execute(&mut *transaction)
        .await?;
        found(result.rows_affected(), "game")?;
        let game = fetch_game(&mut transaction, id).await?;
        transaction.commit().await?;
        Ok(game)
    }

    /// Not a user edit, so `updated_at` stays.
    pub async fn set_time_to_beat(&self, id: i64, times: &TimeToBeat) -> Result<Game> {
        let mut transaction = self.pool.begin().await?;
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
        let mut transaction = self.pool.begin().await?;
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

    /// Runs the whole import in one transaction, so a failure leaves nothing behind.
    pub async fn import(
        &self,
        games: &[(GameInput, Vec<FinishedInput>)],
    ) -> Result<(usize, usize)> {
        let mut transaction = self.pool.begin().await?;
        let (mut games_created, mut finished_created) = (0, 0);
        for (input, entries) in games {
            let existing: Option<i64> =
                sqlx::query_scalar("SELECT id FROM games WHERE title = $1 ORDER BY id LIMIT 1")
                    .bind(&input.title)
                    .fetch_optional(&mut *transaction)
                    .await?;
            let game_id = match existing {
                Some(id) => id,
                None => {
                    games_created += 1;
                    insert_game(&mut transaction, input).await?
                }
            };
            for entry in entries {
                let entry = FinishedInput {
                    game_id,
                    ..entry.clone()
                };
                let duplicate: bool = sqlx::query_scalar(
                    "SELECT EXISTS (SELECT 1 FROM finished_entries
                     WHERE game_id = $1 AND started_on IS NOT DISTINCT FROM $2
                       AND finished_on IS NOT DISTINCT FROM $3
                       AND platform IS NOT DISTINCT FROM $4)",
                )
                .bind(game_id)
                .bind(entry.started_on)
                .bind(entry.finished_on)
                .bind(&entry.platform)
                .fetch_one(&mut *transaction)
                .await?;
                if !duplicate {
                    insert_finished(&mut transaction, &entry).await?;
                    finished_created += 1;
                }
            }
        }
        transaction.commit().await?;
        Ok((games_created, finished_created))
    }

    /// Replaces what `platform` reported before, keeping the links the user made.
    /// `keep_wishlist` and `keep_shared` are for a sync that could not read them.
    pub async fn replace_platform_games(
        &self,
        platform: Platform,
        games: &[PlatformGame],
        keep_wishlist: bool,
        keep_shared: bool,
    ) -> Result<()> {
        let mut transaction = self.pool.begin().await?;
        let links: Vec<(String, Option<i64>, Option<i64>, bool)> = sqlx::query_as(
            "SELECT external_id, game_id, finished_id, unlinked FROM platform_games
             WHERE platform = $1 AND (game_id IS NOT NULL OR unlinked)",
        )
        .bind(platform.as_str())
        .fetch_all(&mut *transaction)
        .await?;
        let links: HashMap<String, _> = links
            .into_iter()
            .map(|(external_id, game_id, finished_id, unlinked)| {
                (external_id, (game_id, finished_id, unlinked))
            })
            .collect();

        sqlx::query(
            "DELETE FROM platform_games
             WHERE platform = $1 AND NOT ($2 AND list = 'wishlist') AND NOT ($3 AND shared)",
        )
        .bind(platform.as_str())
        .bind(keep_wishlist)
        .bind(keep_shared)
        .execute(&mut *transaction)
        .await?;
        // One statement for many rows: the database may be a network away.
        for chunk in games.chunks(INSERT_CHUNK) {
            let mut insert = QueryBuilder::new(
                "INSERT INTO platform_games (platform, external_id, name, list, image_url,
                     image_explicit, playtime_minutes, last_played_at, trophy_progress, system,
                     added_at, started_on, finished_on, rating, alternative_titles, game_id,
                     finished_id, unlinked, shared, trophy_id) ",
            );
            insert.push_values(chunk, |mut row, game| {
                let (game_id, finished_id, unlinked) =
                    links.get(&game.external_id).copied().unwrap_or_default();
                row.push_bind(platform.as_str())
                    .push_bind(&game.external_id)
                    .push_bind(&game.name)
                    .push_bind(game.list.as_str())
                    .push_bind(&game.image_url)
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
                    .push_bind(&game.trophy_id);
            });
            insert
                .push(" ON CONFLICT DO NOTHING")
                .build()
                .execute(&mut *transaction)
                .await?;
        }
        transaction.commit().await?;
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
        let result = sqlx::query(
            "UPDATE platform_games SET game_id = $1, finished_id = $2, unlinked = $1 IS NULL
             WHERE platform = $3 AND external_id = $4",
        )
        .bind(link.game_id)
        .bind(link.finished_id)
        .bind(link.platform.as_str())
        .bind(&link.external_id)
        .execute(&self.pool)
        .await?;
        found(result.rows_affected(), "platform game")?;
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
            "INSERT INTO hidden_platform_games (platform, external_id) VALUES ($1, $2)
             ON CONFLICT DO NOTHING"
        } else {
            "DELETE FROM hidden_platform_games WHERE platform = $1 AND external_id = $2"
        };
        sqlx::query(query)
            .bind(request.platform.as_str())
            .bind(&request.external_id)
            .execute(&self.pool)
            .await?;
        self.platform_game(request.platform, &request.external_id)
            .await
    }

    /// Links account games recognised by a sync. One the user has linked meanwhile is kept.
    pub async fn link_recognized(&self, links: &[LinkPlatformGame]) -> Result<()> {
        sqlx::query(
            "UPDATE platform_games SET game_id = link.game_id, finished_id = link.finished_id
             FROM UNNEST($1::TEXT[], $2::TEXT[], $3::BIGINT[], $4::BIGINT[])
                 AS link (platform, external_id, game_id, finished_id)
             WHERE platform_games.platform = link.platform
               AND platform_games.external_id = link.external_id
               AND platform_games.game_id IS NULL AND NOT unlinked",
        )
        .bind(
            links
                .iter()
                .map(|l| l.platform.as_str())
                .collect::<Vec<_>>(),
        )
        .bind(
            links
                .iter()
                .map(|l| l.external_id.as_str())
                .collect::<Vec<_>>(),
        )
        .bind(links.iter().map(|l| l.game_id).collect::<Vec<_>>())
        .bind(links.iter().map(|l| l.finished_id).collect::<Vec<_>>())
        .execute(&self.pool)
        .await?;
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

async fn fetch_game(connection: &mut PgConnection, id: i64) -> Result<Game> {
    let row: Option<GameRow> = sqlx::query_as("SELECT * FROM games WHERE id = $1")
        .bind(id)
        .fetch_optional(connection)
        .await?;
    row.map(Game::from).ok_or(Error::NotFound("game"))
}

async fn insert_game(connection: &mut PgConnection, input: &GameInput) -> Result<i64> {
    let now = Utc::now();
    let id = sqlx::query_scalar(
        "INSERT INTO games (title, status, platform, started_on, notes, cover_url,
             cover_explicit, hero_url, summary, release_date, developer, genres, igdb_id,
             vndb_id, steam_app_id, created_at, updated_at)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17)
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
    .fetch_one(connection)
    .await?;
    Ok(id)
}

async fn insert_finished(connection: &mut PgConnection, input: &FinishedInput) -> Result<i64> {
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
