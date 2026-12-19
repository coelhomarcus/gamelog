//! All SQL lives here.

use std::{
    collections::{HashMap, HashSet},
    path::Path,
    str::FromStr,
    time::Duration,
};

use anyhow::Context as _;
use chrono::{DateTime, NaiveDate, Utc};
use futures_util::TryStreamExt as _;
use sqlx::{
    FromRow, QueryBuilder, Sqlite, SqliteConnection, SqlitePool, Transaction,
    sqlite::{SqliteConnectOptions, SqliteJournalMode, SqlitePoolOptions, SqliteSynchronous},
    types::Json,
};
use uroboros_shared::{
    AccountArtwork, AccountList, ArtworkKind, BACKUP_VERSION, Backup, BoxArt, ChosenArtwork,
    Collection, FinishedEntry, FinishedInput, GalleryImage, GalleryInput, Game, GameInput,
    GameStatus, HiddenPlatformGame, HidePlatformGame, Library, LinkPlatformGame, LogoPlace,
    PageArt, Platform, PlatformGame, Release, TimeToBeat,
};

use crate::{
    error::{Error, Result},
    integrations::{BoxedGame, Sides},
};

/// What a sync needs to know of an account game it is about to replace.
#[derive(FromRow)]
struct LinkRow {
    external_id: String,
    list: String,
    game_id: Option<i64>,
    finished_id: Option<i64>,
    unlinked: bool,
}

#[derive(FromRow)]
pub(crate) struct BoxCandidate {
    pub id: i64,
    pub title: String,
    pub platform: Option<String>,
    pub release_date: Option<NaiveDate>,
    pub cached: Option<Json<BoxArt>>,
}

#[derive(FromRow)]
struct BoxedRow {
    requested: i64,
    system: String,
    year: Option<i32>,
    explicit: bool,
    boxes: Json<Vec<Sides>>,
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
    box_art: Option<Json<BoxArt>>,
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
                box_art: row.box_art.map(|art| art.0),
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
    played_on: Option<String>,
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
                played_on: row.played_on,
                notes: row.notes,
                rating: row.rating.and_then(|rating| rating.try_into().ok()),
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
        let mut connection = self.pool.acquire().await?;
        let collections = fetch_collections(&mut connection).await?;
        let up_next = fetch_up_next(&mut connection).await?;
        let gallery = fetch_gallery(&mut connection).await?;
        Ok(Library {
            games: games.into_iter().map(Game::from).collect(),
            finished: finished.into_iter().map(FinishedEntry::from).collect(),
            platform_games: platform_games
                .into_iter()
                .filter_map(PlatformGameRow::into_domain)
                .collect(),
            collections,
            up_next,
            gallery,
        })
    }

    /// Puts an image at the end of the gallery of `game_id`.
    pub async fn add_gallery_image(
        &self,
        game_id: i64,
        input: &GalleryInput,
    ) -> Result<GalleryImage> {
        let mut transaction = self.write().await?;
        fetch_game(&mut transaction, game_id).await?;
        let row: GalleryRow = sqlx::query_as(
            "INSERT INTO gallery_images (game_id, hash, format, position, added_at)
             VALUES ($1, $2, $3, (SELECT COALESCE(MAX(position), 0) + 1
                                  FROM gallery_images WHERE game_id = $1), $4)
             RETURNING id, game_id, hash, format, added_at, note",
        )
        .bind(game_id)
        .bind(&input.hash)
        .bind(&input.format)
        .bind(Utc::now())
        .fetch_one(&mut *transaction)
        .await?;
        transaction.commit().await?;
        Ok(row.into())
    }

    /// Replaces what the user wrote about an image.
    pub async fn set_gallery_note(&self, id: i64, note: &str) -> Result<GalleryImage> {
        let row: Option<GalleryRow> = sqlx::query_as(
            "UPDATE gallery_images SET note = $2 WHERE id = $1
             RETURNING id, game_id, hash, format, added_at, note",
        )
        .bind(id)
        .bind(note)
        .fetch_optional(&self.pool)
        .await?;
        row.map(GalleryImage::from)
            .ok_or(Error::NotFound("gallery image"))
    }

    /// Takes an image out of its gallery. Its file is the desktop's to keep or delete.
    pub async fn delete_gallery_image(&self, id: i64) -> Result<()> {
        let result = sqlx::query("DELETE FROM gallery_images WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await?;
        found(result.rows_affected(), "gallery image")
    }

    /// Replaces the games to play next with `games`, in that order. The caller checks that none
    /// repeats.
    pub async fn set_up_next(&self, games: &[i64]) -> Result<Vec<i64>> {
        let mut transaction = self.write().await?;
        // A short list: each game is looked up, so that a missing one is named as such.
        for game in games {
            fetch_game(&mut transaction, *game).await?;
        }
        sqlx::query("DELETE FROM up_next")
            .execute(&mut *transaction)
            .await?;
        insert_up_next(&mut transaction, games).await?;
        let order = fetch_up_next(&mut transaction).await?;
        transaction.commit().await?;
        Ok(order)
    }

    pub async fn create_collection(&self, name: &str) -> Result<Collection> {
        let mut transaction = self.write().await?;
        ensure_unique_name(&mut transaction, name, None).await?;
        let id = sqlx::query_scalar(
            "INSERT INTO collections (name, created_at) VALUES ($1, $2) RETURNING id",
        )
        .bind(name)
        .bind(Utc::now())
        .fetch_one(&mut *transaction)
        .await?;
        let collection = fetch_collection(&mut transaction, id).await?;
        transaction.commit().await?;
        Ok(collection)
    }

    pub async fn rename_collection(&self, id: i64, name: &str) -> Result<Collection> {
        let mut transaction = self.write().await?;
        ensure_unique_name(&mut transaction, name, Some(id)).await?;
        let result = sqlx::query("UPDATE collections SET name = $1 WHERE id = $2")
            .bind(name)
            .bind(id)
            .execute(&mut *transaction)
            .await?;
        found(result.rows_affected(), "collection")?;
        let collection = fetch_collection(&mut transaction, id).await?;
        transaction.commit().await?;
        Ok(collection)
    }

    /// The games stay in the catalogue.
    pub async fn delete_collection(&self, id: i64) -> Result<()> {
        let result = sqlx::query("DELETE FROM collections WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await?;
        found(result.rows_affected(), "collection")
    }

    /// Puts `game_id` at the end of the collection. A game already in it stays where it was.
    pub async fn add_to_collection(&self, id: i64, game_id: i64) -> Result<Collection> {
        let mut transaction = self.write().await?;
        fetch_collection(&mut transaction, id).await?;
        fetch_game(&mut transaction, game_id).await?;
        sqlx::query(
            "INSERT INTO collection_games (collection_id, game_id, position)
             VALUES ($1, $2, (SELECT COALESCE(MAX(position), 0) + 1
                              FROM collection_games WHERE collection_id = $1))
             ON CONFLICT (collection_id, game_id) DO NOTHING",
        )
        .bind(id)
        .bind(game_id)
        .execute(&mut *transaction)
        .await?;
        let collection = fetch_collection(&mut transaction, id).await?;
        transaction.commit().await?;
        Ok(collection)
    }

    /// Takes `game_id` out of the collection, if it was there.
    pub async fn remove_from_collection(&self, id: i64, game_id: i64) -> Result<Collection> {
        let mut transaction = self.write().await?;
        sqlx::query("DELETE FROM collection_games WHERE collection_id = $1 AND game_id = $2")
            .bind(id)
            .bind(game_id)
            .execute(&mut *transaction)
            .await?;
        let collection = fetch_collection(&mut transaction, id).await?;
        transaction.commit().await?;
        Ok(collection)
    }

    /// Every game of the catalogue, without the playthroughs and the accounts.
    pub async fn games(&self) -> Result<Vec<Game>> {
        let games: Vec<GameRow> = sqlx::query_as("SELECT * FROM games ORDER BY lower(title), id")
            .fetch_all(&self.pool)
            .await?;
        Ok(games.into_iter().map(Game::from).collect())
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

    /// The boxes found for a visual novel, and when.
    pub async fn novel_boxes(&self, novel: &str) -> Result<Option<(Vec<BoxArt>, DateTime<Utc>)>> {
        let row: Option<(Json<Vec<BoxArt>>, DateTime<Utc>)> =
            sqlx::query_as("SELECT boxes, looked_at FROM novel_boxes WHERE novel = $1")
                .bind(novel)
                .fetch_optional(&self.pool)
                .await?;
        Ok(row.map(|(boxes, looked_at)| (boxes.0, looked_at)))
    }

    pub async fn save_novel_boxes(&self, novel: &str, boxes: &[BoxArt]) -> Result<()> {
        sqlx::query(
            "INSERT INTO novel_boxes (novel, boxes, looked_at) VALUES ($1, $2, $3)
             ON CONFLICT (novel) DO UPDATE SET boxes = excluded.boxes,
                 looked_at = excluded.looked_at",
        )
        .bind(novel)
        .bind(Json(boxes))
        .bind(Utc::now())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Recover the purpose of old, unlabelled image files from local data
    /// only. Stream the index so it never needs to fit in memory twice.
    pub async fn visit_cached_art(
        &self,
        mut art: impl FnMut(ArtworkKind, &str),
        mut scan: impl FnMut(&BoxArt),
    ) -> Result<()> {
        type Artwork = (Option<String>, Option<String>, Option<String>);
        let mut images = sqlx::query_as::<_, Artwork>(
            "SELECT cover_url, hero_url, logo_url FROM games
             UNION ALL SELECT cover_url, hero_url, logo_url FROM account_artwork
             UNION ALL SELECT NULL, hero_url, logo_url FROM page_art
             UNION ALL SELECT cover_url, NULL, NULL FROM platform_games
             UNION ALL SELECT image_url, NULL, NULL FROM platform_games",
        )
        .fetch(&self.pool);
        while let Some((cover, hero, logo)) = images.try_next().await? {
            for (kind, url) in [
                (ArtworkKind::Cover, cover),
                (ArtworkKind::Hero, hero),
                (ArtworkKind::Logo, logo),
            ] {
                if let Some(url) = url {
                    art(kind, &url);
                }
            }
        }
        let mut saved = sqlx::query_scalar::<_, Json<BoxArt>>(
            "SELECT box_art FROM games WHERE box_art IS NOT NULL
             UNION ALL SELECT j.value FROM novel_boxes n, json_each(n.boxes) j",
        )
        .fetch(&self.pool);
        while let Some(Json(edition)) = saved.try_next().await? {
            scan(&edition);
        }
        let mut indexed =
            sqlx::query_scalar::<_, Json<Vec<Sides>>>("SELECT boxes FROM launchbox_games")
                .fetch(&self.pool);
        while let Some(Json(boxes)) = indexed.try_next().await? {
            for side in boxes {
                scan(&side.into_art(None, false));
            }
        }
        Ok(())
    }

    /// When the file of LaunchBox was last read.
    pub async fn launchbox_read_at(&self) -> Result<Option<DateTime<Utc>>> {
        Ok(
            sqlx::query_scalar("SELECT read_at FROM launchbox_reads ORDER BY read_at DESC LIMIT 1")
                .fetch_optional(&self.pool)
                .await?,
        )
    }

    /// Only the fields used to rank releases. A cached VNDB edition is already
    /// a match by id, even when the LaunchBox index is still empty.
    pub(crate) async fn box_candidates(&self) -> Result<Vec<BoxCandidate>> {
        Ok(sqlx::query_as(
            "SELECT g.id, g.title, g.platform, g.release_date,
                    json_extract(n.boxes, '$[0]') AS cached
             FROM games g
             LEFT JOIN novel_boxes n ON n.novel = coalesce(g.vndb_id,
                 (SELECT p.external_id FROM platform_games p
                  WHERE p.platform = 'vndb' AND p.game_id = g.id LIMIT 1))
             WHERE g.box_art IS NULL",
        )
        .fetch_all(&self.pool)
        .await?)
    }

    /// One indexed lookup per normalised title in a single round trip. Two
    /// aliases of one game must never duplicate its editions.
    pub async fn boxed_games(
        &self,
        titles: &[(i64, String)],
    ) -> Result<HashMap<i64, Vec<BoxedGame>>> {
        if titles.is_empty() {
            return Ok(HashMap::new());
        }
        let rows: Vec<BoxedRow> = sqlx::query_as(
            "WITH matches AS (
                 SELECT DISTINCT r.value ->> 0 AS requested, t.game
                 FROM json_each($1) r JOIN launchbox_titles t ON t.title = r.value ->> 1
             )
             SELECT m.requested, g.system, g.year, g.explicit, g.boxes
             FROM matches m JOIN launchbox_games g ON g.id = m.game
             ORDER BY m.requested, g.id",
        )
        .bind(Json(titles))
        .fetch_all(&self.pool)
        .await?;
        let mut found = HashMap::<_, Vec<_>>::new();
        for row in rows {
            found.entry(row.requested).or_default().push(BoxedGame {
                titles: vec![],
                system: row.system,
                year: row.year,
                explicit: row.explicit,
                boxes: row.boxes.0,
            });
        }
        Ok(found)
    }

    /// Takes these in the place of all LaunchBox had before.
    pub async fn replace_boxed_games(&self, games: &[BoxedGame]) -> Result<DateTime<Utc>> {
        let mut transaction = self.write().await?;
        for statement in [
            "DELETE FROM launchbox_games",
            "DELETE FROM launchbox_titles",
            "DELETE FROM launchbox_reads",
        ] {
            sqlx::query(statement).execute(&mut *transaction).await?;
        }
        for (id, game) in (1_i64..).zip(games) {
            sqlx::query(
                "INSERT INTO launchbox_games (id, system, year, explicit, boxes)
                 VALUES ($1, $2, $3, $4, $5)",
            )
            .bind(id)
            .bind(&game.system)
            .bind(game.year)
            .bind(game.explicit)
            .bind(Json(&game.boxes))
            .execute(&mut *transaction)
            .await?;
            sqlx::query(
                "INSERT OR IGNORE INTO launchbox_titles (title, game)
                 SELECT value, $2 FROM json_each($1)",
            )
            .bind(Json(&game.titles))
            .bind(id)
            .execute(&mut *transaction)
            .await?;
        }
        let read_at = Utc::now();
        sqlx::query("INSERT INTO launchbox_reads (read_at) VALUES ($1)")
            .bind(read_at)
            .execute(&mut *transaction)
            .await?;
        transaction.commit().await?;
        Ok(read_at)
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
                 updated_at = $16, logo_url = $18, logo_place = $19, box_art = $20,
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
        .bind(input.box_art.as_ref().map(Json))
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
             SET game_id = $1, started_on = $2, finished_on = $3, platform = $4, notes = $5, rating = $6,
                 played_on = $7
             WHERE id = $8",
        )
        .bind(input.game_id)
        .bind(input.started_on)
        .bind(input.finished_on)
        .bind(&input.platform)
        .bind(&input.notes)
        .bind(input.rating.map(i16::from))
        .bind(&input.played_on)
        .bind(id)
        .execute(&self.pool)
        .await?;
        found(result.rows_affected(), "finished entry")?;
        Ok(FinishedEntry {
            id,
            data: input.clone(),
        })
    }

    /// Empties what the user wrote about every playthrough, and nothing else of them.
    pub async fn clear_reviews(&self) -> Result<()> {
        sqlx::query("UPDATE finished_entries SET notes = '' WHERE notes <> ''")
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Empties the notes of every game.
    pub async fn clear_notes(&self) -> Result<()> {
        sqlx::query("UPDATE games SET notes = '' WHERE notes <> ''")
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn delete_finished(&self, id: i64) -> Result<()> {
        let result = sqlx::query("DELETE FROM finished_entries WHERE id = $1")
            .bind(id)
            .execute(&self.pool)
            .await?;
        found(result.rows_affected(), "finished entry")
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
                     cover_url, image_explicit, playtime_minutes, last_played_at,
                     trophy_progress, system, added_at, started_on, finished_on, rating, alternative_titles, game_id,
                     finished_id, unlinked, shared, trophy_id, release) ",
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
        let collections = fetch_collections(&mut transaction).await?;
        let up_next = fetch_up_next(&mut transaction).await?;
        let gallery = fetch_gallery(&mut transaction).await?;
        transaction.commit().await?;
        Ok(Backup {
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
            collections,
            up_next,
            gallery,
        })
    }

    /// Replaces everything with `backup`, ids included, in one transaction: a failure leaves
    /// the catalogue as it was. The caller checks that the links of the backup hold.
    pub async fn restore(&self, backup: &Backup) -> Result<()> {
        let mut transaction = self.write().await?;
        for delete in [
            "DELETE FROM gallery_images",
            "DELETE FROM up_next",
            "DELETE FROM collection_games",
            "DELETE FROM collections",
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
                     logo_place, box_art) ",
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
                    .push_bind(data.logo_place.map(Json))
                    .push_bind(data.box_art.as_ref().map(Json));
            });
            insert.build().execute(&mut *transaction).await?;
        }

        for chunk in backup.finished.chunks(INSERT_CHUNK) {
            let mut insert = QueryBuilder::new(
                "INSERT INTO finished_entries (id, game_id, started_on, finished_on, platform,
                     notes, rating, played_on) ",
            );
            insert.push_values(chunk, |mut row, entry| {
                let data = &entry.data;
                row.push_bind(entry.id)
                    .push_bind(data.game_id)
                    .push_bind(data.started_on)
                    .push_bind(data.finished_on)
                    .push_bind(&data.platform)
                    .push_bind(&data.notes)
                    .push_bind(data.rating.map(i16::from))
                    .push_bind(&data.played_on);
            });
            insert.build().execute(&mut *transaction).await?;
        }

        for chunk in backup.platform_games.chunks(INSERT_CHUNK) {
            let mut insert = QueryBuilder::new(
                "INSERT INTO platform_games (platform, external_id, name, list, image_url,
                     cover_url, image_explicit, playtime_minutes, last_played_at,
                     trophy_progress, system, added_at, started_on, finished_on, rating, alternative_titles, game_id,
                     finished_id, unlinked, shared, trophy_id, release) ",
            );
            insert.push_values(chunk, |mut row, game| {
                row.push_bind(game.platform.as_str())
                    .push_bind(&game.external_id)
                    .push_bind(&game.name)
                    .push_bind(game.list.as_str())
                    .push_bind(&game.image_url)
                    .push_bind(&game.cover_url)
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

        for collection in &backup.collections {
            sqlx::query("INSERT INTO collections (id, name, created_at) VALUES ($1, $2, $3)")
                .bind(collection.id)
                .bind(&collection.name)
                .bind(collection.created_at)
                .execute(&mut *transaction)
                .await?;
            let members: Vec<(usize, &i64)> = collection.game_ids.iter().enumerate().collect();
            for chunk in members.chunks(INSERT_CHUNK) {
                let mut insert = QueryBuilder::new(
                    "INSERT INTO collection_games (collection_id, game_id, position) ",
                );
                insert.push_values(chunk, |mut row, (position, game_id)| {
                    row.push_bind(collection.id)
                        .push_bind(**game_id)
                        .push_bind(*position as i64 + 1);
                });
                insert.build().execute(&mut *transaction).await?;
            }
        }

        insert_up_next(&mut transaction, &backup.up_next).await?;

        // In the order of the backup, which is that of each gallery.
        let images: Vec<(usize, &GalleryImage)> = backup.gallery.iter().enumerate().collect();
        for chunk in images.chunks(INSERT_CHUNK) {
            let mut insert = QueryBuilder::new(
                "INSERT INTO gallery_images (id, game_id, hash, format, position, added_at, note) ",
            );
            insert.push_values(chunk, |mut row, (position, image)| {
                row.push_bind(image.id)
                    .push_bind(image.game_id)
                    .push_bind(&image.hash)
                    .push_bind(&image.format)
                    .push_bind(*position as i64 + 1)
                    .push_bind(image.added_at)
                    .push_bind(&image.note);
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

#[derive(FromRow)]
struct GalleryRow {
    id: i64,
    game_id: i64,
    hash: String,
    format: String,
    added_at: DateTime<Utc>,
    note: String,
}

impl From<GalleryRow> for GalleryImage {
    fn from(row: GalleryRow) -> Self {
        Self {
            id: row.id,
            game_id: row.game_id,
            hash: row.hash,
            format: row.format,
            added_at: row.added_at,
            note: row.note,
        }
    }
}

/// Every image, by game and then in the order of its gallery.
async fn fetch_gallery(connection: &mut SqliteConnection) -> Result<Vec<GalleryImage>> {
    let rows: Vec<GalleryRow> = sqlx::query_as(
        "SELECT id, game_id, hash, format, added_at, note FROM gallery_images
         ORDER BY game_id, position, id",
    )
    .fetch_all(connection)
    .await?;
    Ok(rows.into_iter().map(GalleryImage::from).collect())
}

async fn fetch_up_next(connection: &mut SqliteConnection) -> Result<Vec<i64>> {
    Ok(
        sqlx::query_scalar("SELECT game_id FROM up_next ORDER BY position")
            .fetch_all(connection)
            .await?,
    )
}

/// A game that is not in the catalogue is refused by its foreign key.
async fn insert_up_next(connection: &mut SqliteConnection, games: &[i64]) -> Result<()> {
    let order: Vec<(usize, &i64)> = games.iter().enumerate().collect();
    for chunk in order.chunks(INSERT_CHUNK) {
        let mut insert = QueryBuilder::new("INSERT INTO up_next (game_id, position) ");
        insert.push_values(chunk, |mut row, (position, game)| {
            row.push_bind(**game).push_bind(*position as i64 + 1);
        });
        insert.build().execute(&mut *connection).await?;
    }
    Ok(())
}

/// Every collection, by name, with its games in the order they were added.
async fn fetch_collections(connection: &mut SqliteConnection) -> Result<Vec<Collection>> {
    let rows: Vec<(i64, String, DateTime<Utc>)> = sqlx::query_as(
        "SELECT id, name, created_at FROM collections ORDER BY name COLLATE NOCASE, id",
    )
    .fetch_all(&mut *connection)
    .await?;
    let members: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT collection_id, game_id FROM collection_games ORDER BY collection_id, position",
    )
    .fetch_all(&mut *connection)
    .await?;
    let mut games: HashMap<i64, Vec<i64>> = HashMap::new();
    for (collection, game) in members {
        games.entry(collection).or_default().push(game);
    }
    Ok(rows
        .into_iter()
        .map(|(id, name, created_at)| Collection {
            id,
            name,
            game_ids: games.remove(&id).unwrap_or_default(),
            created_at,
        })
        .collect())
}

async fn fetch_collection(connection: &mut SqliteConnection, id: i64) -> Result<Collection> {
    let row: Option<(String, DateTime<Utc>)> =
        sqlx::query_as("SELECT name, created_at FROM collections WHERE id = $1")
            .bind(id)
            .fetch_optional(&mut *connection)
            .await?;
    let (name, created_at) = row.ok_or(Error::NotFound("collection"))?;
    let game_ids = sqlx::query_scalar(
        "SELECT game_id FROM collection_games WHERE collection_id = $1 ORDER BY position",
    )
    .bind(id)
    .fetch_all(&mut *connection)
    .await?;
    Ok(Collection {
        id,
        name,
        game_ids,
        created_at,
    })
}

/// A name another collection has would break its unique index: refused with a reason instead.
async fn ensure_unique_name(
    connection: &mut SqliteConnection,
    name: &str,
    except: Option<i64>,
) -> Result<()> {
    let taken: Option<i64> = sqlx::query_scalar(
        "SELECT id FROM collections WHERE name = $1 COLLATE NOCASE AND id IS NOT $2",
    )
    .bind(name)
    .bind(except)
    .fetch_optional(connection)
    .await?;
    match taken {
        Some(_) => Err(Error::Invalid(format!(
            "a collection named {name} already exists"
        ))),
        None => Ok(()),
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
             vndb_id, steam_app_id, created_at, updated_at, logo_url, logo_place,
             box_art)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18,
             $19, $20)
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
    .bind(input.box_art.as_ref().map(Json))
    .fetch_one(connection)
    .await?;
    Ok(id)
}

async fn insert_finished(connection: &mut SqliteConnection, input: &FinishedInput) -> Result<i64> {
    let id = sqlx::query_scalar(
        "INSERT INTO finished_entries (game_id, started_on, finished_on, platform, notes, rating,
             played_on)
         VALUES ($1, $2, $3, $4, $5, $6, $7)
         RETURNING id",
    )
    .bind(input.game_id)
    .bind(input.started_on)
    .bind(input.finished_on)
    .bind(&input.platform)
    .bind(&input.notes)
    .bind(input.rating.map(i16::from))
    .bind(&input.played_on)
    .fetch_one(connection)
    .await?;
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Making the table of the games again must keep every game and what refers to it, and its
    /// foreign keys must still cascade afterwards.
    #[tokio::test]
    async fn the_status_ongoing_keeps_the_games_and_what_refers_to_them() {
        let options = SqliteConnectOptions::from_str("sqlite::memory:")
            .unwrap()
            .foreign_keys(true);
        let pool = SqlitePoolOptions::new()
            .max_connections(1)
            .idle_timeout(None)
            .max_lifetime(None)
            .connect_with(options)
            .await
            .unwrap();
        let migrations = sqlx::migrate!();
        let run = |range: std::ops::RangeInclusive<i64>| {
            let pool = pool.clone();
            let sql: Vec<String> = (migrations.iter())
                .filter(|migration| range.contains(&migration.version))
                .map(|migration| migration.sql.as_str().to_owned())
                .collect();
            async move {
                for sql in sql {
                    sqlx::raw_sql(sqlx::AssertSqlSafe(sql))
                        .execute(&pool)
                        .await
                        .unwrap();
                }
            }
        };
        run(1..=15).await;
        sqlx::raw_sql(
            "INSERT INTO games (id, title, status, created_at, updated_at, logo_url)
                 VALUES (7, 'Minecraft', 'playing', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z',
                         'logo.png');
             INSERT INTO finished_entries (game_id, notes) VALUES (7, 'ender dragon');
             INSERT INTO up_next (game_id, position) VALUES (7, 1);",
        )
        .execute(&pool)
        .await
        .unwrap();
        run(16..=i64::MAX).await;

        let db = Db { pool: pool.clone() };
        let library = db.library().await.unwrap();
        assert_eq!(library.games.len(), 1);
        assert_eq!(library.games[0].data.logo_url.as_deref(), Some("logo.png"));
        assert_eq!(library.finished.len(), 1);
        assert_eq!(library.up_next, [7]);

        sqlx::query("UPDATE games SET status = 'ongoing' WHERE id = 7")
            .execute(&pool)
            .await
            .unwrap();
        let wrong = sqlx::query("UPDATE games SET status = 'finished' WHERE id = 7")
            .execute(&pool)
            .await;
        assert!(wrong.is_err());
        let violations: Vec<(String,)> =
            sqlx::query_as("SELECT \"table\" FROM pragma_foreign_key_check")
                .fetch_all(&pool)
                .await
                .unwrap();
        assert!(violations.is_empty());

        sqlx::query("DELETE FROM games WHERE id = 7")
            .execute(&pool)
            .await
            .unwrap();
        let library = db.library().await.unwrap();
        assert!(library.finished.is_empty() && library.up_next.is_empty());
    }
}
