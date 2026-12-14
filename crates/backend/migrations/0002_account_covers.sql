-- The box art of an account game, beside `image_url`, the art its store shows it with. On Steam that
-- is a wide banner, which looks out of place wherever a cover goes.
ALTER TABLE platform_games ADD COLUMN cover_url TEXT;

-- A game whose banner is at the plain address has its box art at one too. The others keep their art
-- under a hash only the store knows, so they show the banner until the next sync asks for it.
UPDATE platform_games
SET cover_url = 'https://shared.akamai.steamstatic.com/store_item_assets/steam/apps/'
    || external_id || '/library_600x900_2x.jpg'
WHERE platform = 'steam' AND image_url LIKE '%/apps/' || external_id || '/header.jpg%';
