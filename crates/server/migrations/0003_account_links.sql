-- An account game can stand for one playthrough of "Jogos Zerados", not only for a game.
ALTER TABLE platform_games
    -- Other names of the game, to recognise it under the title the user gave it.
    ADD COLUMN alternative_titles JSONB   NOT NULL DEFAULT '[]',
    ADD COLUMN finished_id        BIGINT  REFERENCES finished_entries (id) ON DELETE SET NULL,
    -- The user undid the link, so syncs must not make it again.
    ADD COLUMN unlinked           BOOLEAN NOT NULL DEFAULT FALSE;

CREATE INDEX platform_games_finished ON platform_games (finished_id);