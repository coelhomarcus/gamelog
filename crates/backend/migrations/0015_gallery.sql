-- The user's own screenshots and images of a game. The files are not here: the desktop keeps them in
-- a folder of its own, each named by the SHA-256 of its bytes, which `hash` is. `position` keeps the
-- images of a game in the order they were added.
CREATE TABLE gallery_images (
    id       INTEGER   PRIMARY KEY,
    game_id  INTEGER   NOT NULL REFERENCES games (id) ON DELETE CASCADE,
    hash     TEXT      NOT NULL CHECK (length(hash) = 64),
    format   TEXT      NOT NULL CHECK (format IN ('png', 'jpg', 'webp', 'gif')),
    position INTEGER   NOT NULL,
    added_at TIMESTAMP NOT NULL
);
CREATE INDEX gallery_images_game ON gallery_images (game_id, position);
