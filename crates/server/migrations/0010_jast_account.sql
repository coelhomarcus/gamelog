-- JAST Store (once JAST USA) joins the accounts.
ALTER TABLE platform_games
    DROP CONSTRAINT platform_games_platform_check,
    ADD CONSTRAINT platform_games_platform_check
        CHECK (platform IN ('steam', 'playstation', 'vndb', 'jast'));
