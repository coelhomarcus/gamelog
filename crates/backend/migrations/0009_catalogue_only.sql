-- The app no longer starts, installs or downloads games: it only keeps the catalogue.

-- JAST Store was read for its downloads, and its account goes with them. The games added from it stay
-- in the catalogue, without the link.
DELETE FROM platform_games WHERE platform = 'jast';
DELETE FROM hidden_platform_games WHERE platform = 'jast';
DELETE FROM account_artwork WHERE platform = 'jast';
-- Only its DLC and patches were additions.
ALTER TABLE platform_games DROP COLUMN is_addition;
-- The icons Steam gives, for the list of the library.
ALTER TABLE platform_games DROP COLUMN icon_url;

-- Measured from the processes of the games the app started.
DROP TABLE play_sessions;

-- The icons of the library list and of the shortcuts on the desktop.
DROP TABLE icons;

-- The lists of downloads of the unofficial stores.
DROP TABLE source_downloads;
DROP TABLE download_sources;
