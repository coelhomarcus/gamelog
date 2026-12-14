# CLAUDE.md

Personal game catalogue ("my own Backloggd"). **Single user, forever**: no accounts, no
multi-tenancy, no social features. Do not add abstractions for users that will never exist.
The window of friends only shows what Steam and PlayStation say friends are doing. Nothing is stored
or sent.

## Stack

| Part     | Technology                                                             |
| -------- | ---------------------------------------------------------------------- |
| Desktop  | Rust + **GPUI** (through `gpui-kit`), native Windows app               |
| Backend  | Rust + Axum + SQLx + PostgreSQL, deployed on a VPS with Dokploy        |
| Shared   | Plain Rust crate with the DTOs both sides speak                        |

Hard constraints:

- The desktop app is GPUI only. **No Tauri, Electron, webview, HTML, CSS or JavaScript.**
- Everything, client and server, is Rust.
- PostgreSQL is external: the server only connects to `DATABASE_URL`. Deployment is the
  `Dockerfile` alone. No docker-compose, no database in this repository.

## Layout

```
crates/
  shared/    Domain types and API DTOs (serde). No I/O.
  server/    HTTP API, database, third-party integrations.
    migrations/          SQL migrations, applied on startup. See "Database".
    src/db.rs            The only module that contains SQL.
    src/routes.rs        HTTP handlers. Thin: validate, call db/integrations, reply.
    src/matching.rs      Title normalisation and conservative auto-matching.
    src/showcase.rs      Screenshots and description of a game, read from the stores when it is opened.
    src/sync.rs          Account syncs: on request and, for every configured account, every 2 hours.
    src/integrations/    One module per provider, each with an overridable base URL.
  desktop/   GPUI application.
    src/api.rs           HTTP client. Runs on a Tokio runtime, awaited from GPUI tasks.
    src/state.rs         `AppState` entity: the in-memory copy of the library.
    src/images.rs        Cover download, downscale and disk cache.
    src/launcher.rs      How this computer starts each game: Steam's own files, or a program,
                         shortcut or emulator the user chose (paths kept in the local config).
    src/downloads/       The queue of downloads from JAST Store: `mod.rs` the queue, `transfer.rs` one
                         file with resume, `unpack.rs` its archive and the program in it.
    src/nav.rs           The pages, the tab each one belongs to and the history of the arrows.
    src/shell.rs         The window: tabs at the top, sidebar, page and the bar at the foot.
    src/sessions.rs      Play sessions, measured from the processes of the games.
    src/shortcut.rs      Windows shortcuts: those put on the desktop, and those the user chose.
    src/instance.rs      One GameLog at a time; a later one hands over `--play <id>` and quits.
    src/systems.rs       The systems games are played on, and their icons.
    src/theme.rs         Palette and typography. Colours come from here, never inline.
    src/update.rs        Updates from the releases on GitHub, installed when the app closes.
    src/widgets.rs       Covers, stars, chips and other pieces the screens share.
    src/views/           One module per screen or dialog. `sidebar/` has the bar of each tab, and
                         `friends.rs` a window of its own.
    assets/              `logo.svg` and the `icon.ico` made from it by `examples/render_icon.rs`.
                         `systems/` has the icons we drew for the consoles, `platforms/` the logos of
                         the accounts (from Simple Icons, CC0), `fonts/` Figtree and its licence.
packaging/   `package.ps1` builds the app as it is distributed and packs its installer with Velopack;
             `test-installer.ps1` installs and uninstalls it, only in the CI.
.github/     `workflows/build.yml`: checks every push to `main`, and publishes the tags `vX.Y.Z`.
docs/        The owner's source data. Read-only, and never committed: the repository is public.
```

Dependency direction: `desktop -> shared <- server`. The desktop app never talks to a game
provider; it only talks to our backend. Provider credentials live only on the server.
What is on this computer is the exception that is not a provider: the desktop reads the manifests
Steam keeps on disk, starts or installs games through `steam://` addresses, which Steam's client
handles, starts the programs and emulators the user chose, and reads which processes run to measure
play sessions. Only the sessions (a game, a start and an end) reach the server; paths, processes
and what Steam has installed stay on this computer.
The files bought on JAST Store are the other exception: the server asks the store for an address,
signed and short-lived, and the desktop downloads from it. Games are too big to pass through the
server.

The desktop is divided as Steam is: the tab at the top (Biblioteca, Loja, Diário, Contas) decides
what the sidebar lists. A new page goes in `nav::Route`, with its tab; `Diário` is where the log is,
and recording a finished game has to stay one click away from there and from the page of the game.

## Domain rules

1. **"Zerados" (finished games) is curated by hand.** Rows in `finished_entries` are
   created, edited and deleted only by an explicit user action. Syncs, metadata matching
   and any future automation must never write to that table. Restoring a backup
   (`POST /api/restore`) is such an action: it replaces every table in one transaction.
   `GameStatus` has no `Finished` variant on purpose: do not add one. `tests/api.rs` guards this rule.
2. A game may be finished many times (replays, other platforms): one `Game`, many
   `FinishedEntry`.
3. Account syncs (Steam, PlayStation, VNDB, JAST Store) write only to `platform_games`. A synced game
   enters the catalogue only when the user clicks to add it. `AccountList::Finished` is what
   VNDB says; it may prefill the form for "Zerados", which the user still has to save.
   A sync may link what it recognises without doubt (`matching::recognize`): `game_id` is the
   game and `finished_id` the playthrough. What the user linked or unlinked is never changed.
   The scheduled sync ignores an empty account: it is more likely a failure of the provider.
   One exception to "only `platform_games`": a game that leaves the wishlist of an account loses the
   status `Wishlist`, unless another account wishes for it. It stays in the catalogue, and an empty
   wishlist only counts when the user asked for the sync.
4. Automatic metadata matching accepts a single unambiguous title match. When in doubt it
   does nothing and lets the user choose.
. Play sessions are measured by the desktop while a game's processes run, however it was started,
   and written to `play_sessions` without asking. They never touch `finished_entries` or the status
   of a game: when a game starts, the desktop only offers to move it to "Jogando".

## Database

- Migrations are embedded in the binary and run on every start, so on every deploy, before the
  server accepts requests. A failed migration stops the start.
- To change the schema, add `crates/server/migrations/NNNN_description.sql` with the next
  number. Never edit or delete one that was already applied: sqlx checks their hashes.
- Keep migrations compatible with the previous version of the server, which may still be
  running while the new one starts.
- `tests/api.rs` needs a PostgreSQL in `TEST_DATABASE_URL`. Each test works in the temporary
  schema of its own connection, so it leaves nothing behind.

## Integrations

| Provider     | Used for                       | Credentials (server env)                     |
| ------------ | ------------------------------ | -------------------------------------------- |
| IGDB         | Metadata, covers, screenshots, time to beat | `IGDB_CLIENT_ID`, `IGDB_CLIENT_SECRET`       |
| VNDB         | Metadata, covers, screenshots, user's list | `VNDB_USER`, `VNDB_TOKEN` (list only)        |
| Steam        | Store search, prices, screenshots, reviews, games, family, wishlist, achievements, friends | `STEAM_API_KEY`, `STEAM_ID` (sync only) |
| PlayStation  | Games, trophies, wishlist, friends | `PSN_NPSSO` (unofficial API, expires ~60 d)  |
| JAST Store   | Games bought there and their files | `JAST_EMAIL`, `JAST_PASSWORD` (unofficial API) |
| SteamGridDB  | Alternative covers, heroes and the icons of desktop shortcuts | `STEAMGRIDDB_API_KEY`                        |
| iiDB         | Alternative covers and heroes  | `IIDB_API_KEY`                               |
| HowLongToBeat | Time to beat when IGDB has none | None (private site API, renamed at times)   |
| DeepL        | Descriptions in Portuguese, only on request | `DEEPL_API_KEY`                       |

A missing credential disables that provider with a clear error; it never stops the server.

## Conventions

- **Code, comments, identifiers, docs, logs, API errors and commits are in English.**
  The only Portuguese (pt-BR) in the repository is text shown in the desktop UI and the
  owner's data in `docs/`.
- Comments explain *why*, not *what*.
- `cargo fmt` and `cargo clippy --workspace --all-targets -- -D warnings` must be clean.
- No `unwrap()`/`expect()` outside tests and startup code.
- Never block the GPUI main thread: I/O goes through `api.rs` or `images.rs`.
- Every integration is tested against a mock server (`wiremock`), never the live API.

## Commits

Work only on `main`: commit and push straight to it. No feature branches and no pull requests.

Always in English, following [Conventional Commits](https://www.conventionalcommits.org):

```
<type>(<scope>): <imperative summary, lower case, no trailing period>
```

- Types: `feat`, `fix`, `refactor`, `perf`, `test`, `docs`, `build`, `ci`, `chore`.
- Scopes: `desktop`, `server`, `shared`, or omitted for repo-wide changes.
- One logical change per commit. Breaking changes use `!` and a `BREAKING CHANGE:` footer.

Examples: `feat(desktop): add cover picker`, `fix(server): reject finish date before start date`.

## Commands

```powershell
cargo run -p gamelog-server          # API on http://127.0.0.1:8080, reads .env
cargo run -p gamelog-desktop         # Desktop app
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo build --release -p gamelog-desktop   # target/release/gamelog-desktop.exe
./packaging/package.ps1 -Installer   # target/dist/velopack, needs the vpk of .NET
```

Building needs the MSVC toolchain (Visual Studio Build Tools with the Windows SDK).

## Releases

- The installed app looks for the latest release of this repository when it opens and every 6
  hours, downloads it and installs it when it closes. A build run from anywhere else never updates.
- To publish one: set `version` in the root `Cargo.toml`, run any cargo command to update
  `Cargo.lock`, commit, and push an annotated tag `vX.Y.Z`. Its message becomes the release notes,
  in Portuguese, since they are for the user. Only tag when the user asks.
- The package is `GameLog.App` because uninstalling removes `%LOCALAPPDATA%\GameLog.App`, and
  `%LOCALAPPDATA%\GameLog` already holds the covers. Never rename it: installed apps would not
  find their updates.
- The `velopack` crate and the `vpk` tool (`package.ps1`, `build.yml`) have the same version.

## Configuration and secrets

- Server: environment variables, documented in `.env.example`. `API_TOKEN` and `DATABASE_URL` are
  mandatory.
- Desktop: server URL, how each game opens, the emulators, the folder of the downloads, the place of
  the friends window and the closed shelves in `%APPDATA%\GameLog\config.json`; sessions still
  running or not sent yet in `sessions.json` and the queue of downloads in `downloads.json` beside
  it; the token in Windows Credential Manager. `GAMELOG_CONFIG_DIR` overrides the directory for tests, in which case
  the token is read from `GAMELOG_API_TOKEN` and Credential Manager is left alone.
- Never commit `.env`, tokens or database files.
