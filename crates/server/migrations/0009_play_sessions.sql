-- Stretches of time a game ran on the user's computer, as the desktop app measured them. The desktop
-- may send one again after a failure, so a session is known by its game and its start.
CREATE TABLE play_sessions (
    id         BIGINT      PRIMARY KEY GENERATED ALWAYS AS IDENTITY,
    game_id    BIGINT      NOT NULL REFERENCES games (id) ON DELETE CASCADE,
    started_at TIMESTAMPTZ NOT NULL,
    ended_at   TIMESTAMPTZ NOT NULL CHECK (ended_at > started_at),
    UNIQUE (game_id, started_at)
);
