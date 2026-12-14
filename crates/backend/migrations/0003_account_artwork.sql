-- The images the user gave an account game that is not in the catalogue. Kept apart from
-- platform_games, which every sync rewrites, as hidden_platform_games is.
CREATE TABLE account_artwork (
    platform       TEXT    NOT NULL,
    external_id    TEXT    NOT NULL,
    cover_url      TEXT,
    cover_explicit BOOLEAN NOT NULL DEFAULT FALSE,
    hero_url       TEXT,
    PRIMARY KEY (platform, external_id)
);
