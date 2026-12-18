-- The games the user means to start next, in the order they chose. A game leaves it when it leaves
-- the catalogue.
CREATE TABLE up_next (
    game_id  INTEGER PRIMARY KEY REFERENCES games (id) ON DELETE CASCADE,
    position INTEGER NOT NULL
);
