-- Lists of downloads others publish, which the user added: the unofficial stores. The app hosts
-- none of what they list. They are read again from their address, so no backup carries them.
CREATE TABLE download_sources (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    -- `NULL` for one imported from a file.
    url TEXT UNIQUE,
    fetched_at TEXT NOT NULL
);

CREATE TABLE source_downloads (
    id INTEGER PRIMARY KEY,
    source_id INTEGER NOT NULL REFERENCES download_sources (id) ON DELETE CASCADE,
    title TEXT NOT NULL,
    -- The title in the form titles are compared in, without versions, editions and notes, so the
    -- downloads of a game are found by its name.
    title_key TEXT NOT NULL,
    -- A JSON array of magnet links and addresses.
    uris TEXT NOT NULL,
    uploaded_at TEXT,
    file_size TEXT,
    platform TEXT
);

CREATE INDEX source_downloads_by_source ON source_downloads (source_id);
CREATE INDEX source_downloads_by_key ON source_downloads (title_key);
