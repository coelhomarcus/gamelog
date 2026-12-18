-- Collections the user makes, such as "Soulslike" or "Jogos de infância", and the games in each.
-- Names are told apart without regard to case, so that there are not two of one.
CREATE TABLE collections (
    id         INTEGER   PRIMARY KEY,
    name       TEXT      NOT NULL CHECK (trim(name) <> ''),
    created_at TIMESTAMP NOT NULL
);
CREATE UNIQUE INDEX collections_name ON collections (name COLLATE NOCASE);

-- A game leaves its collections with it. `position` keeps them in the order they were added.
CREATE TABLE collection_games (
    collection_id INTEGER NOT NULL REFERENCES collections (id) ON DELETE CASCADE,
    game_id       INTEGER NOT NULL REFERENCES games (id) ON DELETE CASCADE,
    position      INTEGER NOT NULL,
    PRIMARY KEY (collection_id, game_id)
);
CREATE INDEX collection_games_game ON collection_games (game_id);
