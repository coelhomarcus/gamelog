-- How long a game takes, as IGDB or HowLongToBeat reported it. Empty until it is looked up.
ALTER TABLE games ADD COLUMN time_to_beat JSONB;
