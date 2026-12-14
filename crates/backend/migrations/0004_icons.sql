-- The small square a store shows a game with in a list. `NULL` until the next sync says.
ALTER TABLE platform_games ADD COLUMN icon_url TEXT;

-- What SteamGridDB has for the games no store gives an icon to, so that it is asked once for each.
CREATE TABLE icons (
    -- A Steam app, or the title in the form titles are compared in.
    game TEXT PRIMARY KEY,
    -- `NULL` when it had none.
    url TEXT,
    looked_at TEXT NOT NULL
);
