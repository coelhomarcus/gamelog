-- The catalogue as the ten migrations of the PostgreSQL server left it, for the SQLite file the
-- desktop keeps. Data comes over through a backup.
--
-- Declared types matter to sqlx: BOOLEAN, DATE and TIMESTAMP columns decode as such. Timestamps
-- are RFC 3339 text in UTC, so comparing them as text compares them in time.

CREATE TABLE games (
    id             INTEGER   PRIMARY KEY,
    title          TEXT      NOT NULL CHECK (trim(title) <> ''),
    -- NULL means "in the catalogue, not in the backlog". There is no finished status:
    -- see finished_entries.
    status         TEXT      CHECK (status IN ('playing', 'backlog', 'wishlist', 'paused', 'dropped')),
    platform       TEXT,
    started_on     DATE,
    notes          TEXT      NOT NULL DEFAULT '',
    cover_url      TEXT,
    cover_explicit BOOLEAN   NOT NULL DEFAULT FALSE,
    hero_url       TEXT,
    summary        TEXT,
    release_date   DATE,
    developer      TEXT,
    genres         TEXT      NOT NULL DEFAULT '[]',
    igdb_id        INTEGER,
    vndb_id        TEXT,
    steam_app_id   INTEGER,
    -- How long a game takes, as IGDB or HowLongToBeat reported it. Empty until it is looked up.
    time_to_beat   TEXT,
    created_at     TIMESTAMP NOT NULL,
    updated_at     TIMESTAMP NOT NULL
);

-- Curated by hand. Only explicit user actions may write here.
CREATE TABLE finished_entries (
    id          INTEGER PRIMARY KEY,
    game_id     INTEGER NOT NULL REFERENCES games (id) ON DELETE CASCADE,
    started_on  DATE,
    finished_on DATE,
    platform    TEXT,
    notes       TEXT    NOT NULL DEFAULT '',
    rating      INTEGER CHECK (rating BETWEEN 1 AND 10)
);

CREATE INDEX finished_entries_game ON finished_entries (game_id);

-- Mirror of what each account reports. Rewritten by syncs.
CREATE TABLE platform_games (
    platform           TEXT      NOT NULL CHECK (platform IN ('steam', 'playstation', 'vndb', 'jast')),
    external_id        TEXT      NOT NULL,
    name               TEXT      NOT NULL,
    -- An account can report more than the games it owns: wishlists and, on VNDB, reading progress.
    list               TEXT      NOT NULL DEFAULT 'library'
        CHECK (list IN ('library', 'playing', 'finished', 'paused', 'dropped', 'wishlist')),
    image_url          TEXT,
    image_explicit     BOOLEAN   NOT NULL DEFAULT FALSE,
    playtime_minutes   INTEGER   NOT NULL DEFAULT 0,
    last_played_at     TIMESTAMP,
    trophy_progress    INTEGER,
    system             TEXT,
    added_at           TIMESTAMP,
    started_on         DATE,
    finished_on        DATE,
    rating             INTEGER   CHECK (rating BETWEEN 1 AND 10),
    -- Other names of the game, to recognise it under the title the user gave it.
    alternative_titles TEXT      NOT NULL DEFAULT '[]',
    game_id            INTEGER   REFERENCES games (id) ON DELETE SET NULL,
    -- An account game can stand for one playthrough of "Jogos Zerados", not only for a game.
    finished_id        INTEGER   REFERENCES finished_entries (id) ON DELETE SET NULL,
    -- The user undid the link, so syncs must not make it again.
    unlinked           BOOLEAN   NOT NULL DEFAULT FALSE,
    -- Lent by another member of the Steam family, not owned.
    shared             BOOLEAN   NOT NULL DEFAULT FALSE,
    -- The PlayStation trophy list (npCommunicationId), to read the trophies of the game.
    trophy_id          TEXT,
    -- When the store says an account game comes out, as precisely as it says it.
    release            TEXT,
    PRIMARY KEY (platform, external_id)
);

CREATE INDEX platform_games_game ON platform_games (game_id);
CREATE INDEX platform_games_finished ON platform_games (finished_id);

-- Account games the user does not want to see. Kept apart from platform_games, which every
-- sync rewrites, so that a game that leaves the account and comes back stays hidden.
CREATE TABLE hidden_platform_games (
    platform    TEXT      NOT NULL,
    external_id TEXT      NOT NULL,
    hidden_at   TIMESTAMP NOT NULL,
    PRIMARY KEY (platform, external_id)
);

-- Descriptions put into Brazilian Portuguese, so the same text is never sent to the translator
-- twice. A description that changes is another text, translated again only when asked.
CREATE TABLE translations (
    source     TEXT      PRIMARY KEY,
    translated TEXT      NOT NULL,
    created_at TIMESTAMP NOT NULL
);

-- Stretches of time a game ran on this computer. The desktop may record one again after a
-- failure, so a session is known by its game and its start.
CREATE TABLE play_sessions (
    id         INTEGER   PRIMARY KEY,
    game_id    INTEGER   NOT NULL REFERENCES games (id) ON DELETE CASCADE,
    started_at TIMESTAMP NOT NULL,
    ended_at   TIMESTAMP NOT NULL CHECK (ended_at > started_at),
    UNIQUE (game_id, started_at)
);
