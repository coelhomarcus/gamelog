CREATE TABLE games (
    id             BIGINT      PRIMARY KEY GENERATED ALWAYS AS IDENTITY,
    title          TEXT        NOT NULL CHECK (trim(title) <> ''),
    -- NULL means "in the catalogue, not in the backlog". There is no finished status:
    -- see finished_entries.
    status         TEXT        CHECK (status IN ('playing', 'backlog', 'wishlist', 'paused', 'dropped')),
    platform       TEXT,
    started_on     DATE,
    notes          TEXT        NOT NULL DEFAULT '',
    cover_url      TEXT,
    cover_explicit BOOLEAN     NOT NULL DEFAULT FALSE,
    hero_url       TEXT,
    summary        TEXT,
    release_date   DATE,
    developer      TEXT,
    genres         JSONB       NOT NULL DEFAULT '[]',
    igdb_id        BIGINT,
    vndb_id        TEXT,
    steam_app_id   BIGINT,
    created_at     TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at     TIMESTAMPTZ NOT NULL DEFAULT now()
);

-- Curated by hand. Only explicit user actions may write here.
CREATE TABLE finished_entries (
    id          BIGINT   PRIMARY KEY GENERATED ALWAYS AS IDENTITY,
    game_id     BIGINT   NOT NULL REFERENCES games (id) ON DELETE CASCADE,
    started_on  DATE,
    finished_on DATE,
    platform    TEXT,
    notes       TEXT     NOT NULL DEFAULT '',
    rating      SMALLINT CHECK (rating BETWEEN 1 AND 10)
);

CREATE INDEX finished_entries_game ON finished_entries (game_id);

-- Mirror of what each platform account reports. Rewritten by syncs.
CREATE TABLE platform_games (
    platform         TEXT     NOT NULL CHECK (platform IN ('steam', 'playstation')),
    external_id      TEXT     NOT NULL,
    name             TEXT     NOT NULL,
    image_url        TEXT,
    playtime_minutes BIGINT   NOT NULL DEFAULT 0,
    last_played_at   TIMESTAMPTZ,
    trophy_progress  SMALLINT,
    system           TEXT,
    game_id          BIGINT   REFERENCES games (id) ON DELETE SET NULL,
    PRIMARY KEY (platform, external_id)
);

CREATE INDEX platform_games_game ON platform_games (game_id);
