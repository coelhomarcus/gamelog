-- The discs and the cartridges that came in the boxes are read from the file of LaunchBox too. What
-- was kept of it has none of them, so it is thrown away, and the next sync reads the file again.
DELETE FROM launchbox_games;
DELETE FROM launchbox_titles;
DELETE FROM launchbox_reads;
