-- The box the user chose for a game, as JSON. `NULL` for the one found by itself.
ALTER TABLE games ADD COLUMN box_art TEXT;

-- The boxes VNDB has of a visual novel, as JSON, so that it is not asked each time.
CREATE TABLE novel_boxes (
    novel TEXT PRIMARY KEY,
    boxes TEXT NOT NULL,
    looked_at TEXT NOT NULL
);

-- What the LaunchBox Games Database has of boxes. It has no search, only a file with all of it, so
-- what matters of that file is kept here, and replaced as a whole by the next one.
CREATE TABLE launchbox_games (
    id INTEGER PRIMARY KEY,
    system TEXT NOT NULL,
    year INTEGER,
    explicit BOOLEAN NOT NULL,
    -- JSON, the best first: where it was sold and the files of its front, its spine and its back, of
    -- which only the front is always there.
    boxes TEXT NOT NULL
);

-- Every title of a game, as `matching::normalize` leaves it.
CREATE TABLE launchbox_titles (
    title TEXT NOT NULL,
    game INTEGER NOT NULL,
    PRIMARY KEY (title, game)
) WITHOUT ROWID;

-- When the file was last read. One row at most.
CREATE TABLE launchbox_reads (
    read_at TEXT NOT NULL
);
