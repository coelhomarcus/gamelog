-- VNDB joins Steam and PlayStation as an account, and an account can report more than the
-- games it owns: wishlists and, on VNDB, reading progress.
ALTER TABLE platform_games
    DROP CONSTRAINT platform_games_platform_check,
    ADD CONSTRAINT platform_games_platform_check
        CHECK (platform IN ('steam', 'playstation', 'vndb')),
    ADD COLUMN list TEXT NOT NULL DEFAULT 'library'
        CHECK (list IN ('library', 'playing', 'finished', 'paused', 'dropped', 'wishlist')),
    ADD COLUMN image_explicit BOOLEAN NOT NULL DEFAULT FALSE,
    ADD COLUMN added_at       TIMESTAMPTZ,
    ADD COLUMN started_on     DATE,
    ADD COLUMN finished_on    DATE,
    ADD COLUMN rating         SMALLINT CHECK (rating BETWEEN 1 AND 10);
