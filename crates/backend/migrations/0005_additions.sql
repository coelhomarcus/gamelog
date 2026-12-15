-- Extra content for another game, such as a DLC or a patch of JAST Store, which is never that game.
ALTER TABLE platform_games ADD COLUMN is_addition BOOLEAN NOT NULL DEFAULT FALSE;

-- JAST Store keeps other titles only for those, naming the game they are for.
UPDATE platform_games SET is_addition = TRUE
WHERE platform = 'jast' AND json_array_length(alternative_titles) > 0;
