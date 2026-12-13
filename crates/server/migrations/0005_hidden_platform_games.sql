-- Account games the user does not want to see. Kept apart from platform_games, which every
-- sync rewrites, so that a game that leaves the account and comes back stays hidden.
CREATE TABLE hidden_platform_games (
    platform    TEXT        NOT NULL,
    external_id TEXT        NOT NULL,
    hidden_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (platform, external_id)
);
