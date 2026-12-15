-- The logo over the banner of a game: the one the user chose, and where they put it, as JSON. `NULL`
-- for what is found by itself, and for the usual place.
ALTER TABLE games ADD COLUMN logo_url TEXT;
ALTER TABLE games ADD COLUMN logo_place TEXT;
ALTER TABLE account_artwork ADD COLUMN logo_url TEXT;
ALTER TABLE account_artwork ADD COLUMN logo_place TEXT;

-- What Steam and SteamGridDB have for the top of the page of a game, so that it is not asked each time.
CREATE TABLE page_art (
    -- A Steam app, or the title in the form titles are compared in, as in `icons`.
    game TEXT PRIMARY KEY,
    logo_url TEXT,
    hero_url TEXT,
    looked_at TEXT NOT NULL
);
