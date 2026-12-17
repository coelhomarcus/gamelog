-- What a playthrough was played on. `platform` is the version of the game, and that of a PlayStation 2
-- may be played on a computer.
ALTER TABLE finished_entries ADD COLUMN played_on TEXT;
