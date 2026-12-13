ALTER TABLE platform_games
    -- Lent by another member of the Steam family, not owned.
    ADD COLUMN shared    BOOLEAN NOT NULL DEFAULT FALSE,
    -- The PlayStation trophy list (npCommunicationId), to read the trophies of the game.
    ADD COLUMN trophy_id TEXT;
