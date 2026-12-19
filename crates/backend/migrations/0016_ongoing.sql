-- no-transaction
-- Adds 'ongoing', a game played on and on with no end in sight (a multiplayer, a sandbox), to what a
-- status may be. SQLite cannot change a CHECK, so the table is made again and the rows copied over,
-- as its documentation does it: without enforcing foreign keys, or dropping the old table would take
-- every row that refers to a game along with it. The rest is one transaction of its own.
PRAGMA foreign_keys = OFF;

BEGIN IMMEDIATE;

CREATE TABLE games_new (
    id             INTEGER   PRIMARY KEY,
    title          TEXT      NOT NULL CHECK (trim(title) <> ''),
    -- NULL means "in the catalogue, not in the backlog". There is no finished status:
    -- see finished_entries.
    status         TEXT      CHECK (status IN ('playing', 'ongoing', 'backlog', 'wishlist', 'paused', 'dropped')),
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
    updated_at     TIMESTAMP NOT NULL,
    logo_url       TEXT,
    logo_place     TEXT,
    box_art        TEXT
);

INSERT INTO games_new (
    id, title, status, platform, started_on, notes, cover_url, cover_explicit, hero_url, summary,
    release_date, developer, genres, igdb_id, vndb_id, steam_app_id, time_to_beat, created_at,
    updated_at, logo_url, logo_place, box_art
)
SELECT
    id, title, status, platform, started_on, notes, cover_url, cover_explicit, hero_url, summary,
    release_date, developer, genres, igdb_id, vndb_id, steam_app_id, time_to_beat, created_at,
    updated_at, logo_url, logo_place, box_art
FROM games;

DROP TABLE games;
ALTER TABLE games_new RENAME TO games;

COMMIT;

PRAGMA foreign_keys = ON;
