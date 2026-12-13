-- When the store says an account game comes out, as precisely as it says it: the calendar of
-- upcoming wishes reads it. Empty for rows written by an older server.
ALTER TABLE platform_games ADD COLUMN release JSONB;
