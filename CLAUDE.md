# CLAUDE.md

**Uroboros**: a personal game catalogue and launcher ("my own Backloggd"). **Single user,
forever**: no accounts, no multi-tenancy, no social features. Do not add abstractions for users
that will never exist.
The one exception is the profile (`profile.rs`): a name and a picture over the connected accounts,
kept in the config. There is one, but the config keeps a list and everything reads it through
`profile::current`, so more can come without moving what is saved. It never reaches the catalogue.
The window of friends only shows what Steam and PlayStation say friends are doing, under the profile.
Nothing is stored or sent.

## Stack

| Part     | Technology                                                             |
| -------- | ---------------------------------------------------------------------- |
| Desktop  | Rust + **GPUI** (through `gpui-kit`), native Windows app               |
| Backend  | Rust library + SQLx + SQLite, run inside the desktop app               |
| Shared   | Plain Rust crate with the DTOs both sides speak                        |

Hard constraints:

- The desktop app is GPUI only. **No Tauri, Electron, webview, HTML, CSS or JavaScript.**
- Everything is Rust.
- There is no server. The backend is a library the desktop runs in its own process, on a SQLite
  file of this computer. Its Axum routes are answered in memory (`Backend::call`), never on a
  socket, so there is no port and no token. The keys of the providers are typed in the app.

## Layout

```
crates/
  shared/    Domain types and API DTOs (serde). No I/O.
  backend/   The catalogue and the providers, as a library the desktop runs.
    migrations/          SQL migrations of the SQLite file, applied when it opens. See "Database".
    src/lib.rs           `Backend`: opens the file, answers the routes in memory, runs the syncs.
    src/config.rs        `ProviderSettings`, the keys of each provider as typed in the app.
    src/db.rs            The only module that contains SQL.
    src/routes.rs        API handlers. Thin: validate, call db/integrations, reply.
    src/matching.rs      Title normalisation and conservative auto-matching.
    src/showcase.rs      Screenshots and description of a game, read from the stores when it is opened.
    src/storefront.rs    The shelves of the stores, without what the user already has in an account.
    src/sync.rs          Account syncs: on request and, for every configured account, every 2 hours
                         while the app runs.
    src/integrations/    One module per provider, each with an overridable base URL.
  desktop/   GPUI application.
    src/api.rs           The calls to the backend. Run on a Tokio runtime, awaited from GPUI tasks.
    src/backup.rs        The copies of the catalogue the app makes by itself.
    src/state.rs         `AppState` entity: the in-memory copy of the library.
    src/images.rs        Cover download, downscale and disk cache. What stays in memory is limited by
                         size, and all of it goes when the window is out of sight.
    src/index.rs         Where each game and what belongs to it is in the library, by id.
    src/emulators.rs     The emulators known by their program: systems, arguments and files.
    src/grow.rs          A block that eases to the height of its content when the content changes.
    src/jump_list.rs     The games played last, in the menu of the icon in the taskbar.
    src/launcher.rs      How this computer starts each game: Steam's own files, or a program,
                         shortcut or emulator the user chose (paths kept in the local config).
    src/menu.rs          The menus: the gear of a page, a right click, the order of a list. Ours and not
                         the kit's, whose lines are too small, drawn as Steam draws its own.
    src/downloads/       The queue of downloads from JAST Store: `mod.rs` the queue, `transfer.rs` one
                         file with resume, `unpack.rs` its archive and the program in it.
    src/nav.rs           The pages, the tab each one belongs to and the history of the arrows.
    src/owned.rs         The library: what this computer starts and what its PC accounts can install.
    src/playing.rs       Where each game stands, from "Jogar" to "Parar de jogar" and its end.
    src/profile.rs       Who uses the app: a name and a picture over the accounts. One for now.
    src/roms.rs          The games in a folder of ROMs: tracks, discs and the names consoles keep.
    src/shell.rs         The window: tabs at the top, sidebar, page and the bar at the foot.
    src/sessions.rs      Play sessions, measured from the processes of the games.
    src/shortcut.rs      Windows shortcuts: those put on the desktop, and those the user chose.
    src/instance.rs      One Uroboros at a time; a later one hands over `--play <id>` and quits.
    src/systems.rs       The systems games are played on, and their icons.
    src/theme.rs         The themes (`Palette`) and typography. Colours come from here, never inline.
    src/update.rs        Updates from the releases on GitHub, installed when the app closes.
    src/widgets.rs       Covers, stars, chips and other pieces the screens share.
    src/views/           One module per screen or dialog. `sidebar/` has the bar of each tab, and
                         `friends.rs` a window of its own. `manage.rs` is the menu of a game, opened
                         by the gear of its page and by a right click: what is done now and then
                         goes there, not on the page. `personalize.rs` is its art, a row for each kind
                         as in Steam, and `artwork_picker.rs` the images of one kind to choose from.
    assets/              `logo.svg` and `logo_24.svg`, pixel art of 16 and 24 pixels, and the
                         `icon.ico` made from them by `examples/render_icon.rs`.
                         `systems/` has the icons we drew for the consoles, `platforms/` the logos of
                         the accounts (from Simple Icons, CC0, and that of JAST Store from its site),
                         `fonts/` Figtree and its licence, `licences/` that of Playnite, whose
                         definitions of emulators `emulators.rs` follows.
packaging/   `package.ps1` builds the app as it is distributed and packs its installer with Velopack;
             `test-installer.ps1` installs and uninstalls it, only in the CI.
.github/     `workflows/build.yml`: checks every push to `main`, and publishes the tags `vX.Y.Z`. Lint
             and tests use the `ci` profile of `Cargo.toml`, the release build runs beside them.
docs/        The owner's source data. Read-only, and never committed: the repository is public.
```

Dependency direction: `desktop -> backend -> shared`, and `desktop -> shared`. Only the backend
talks to game providers; the views reach it through `api.rs`, never directly. Provider keys are
the backend's to use: the desktop only stores them (Credential Manager) and hands them over.
What is on this computer is the exception that is not a provider: the desktop reads the manifests
Steam keeps on disk, starts or installs games through `steam://` addresses, which Steam's client
handles, starts the programs and emulators the user chose, and reads which processes run to measure
play sessions. Only the sessions (a game, a start and an end) reach the catalogue; paths, processes
and what Steam has installed stay in the local config.
The files bought on JAST Store are the other exception: the backend asks the store for an address,
signed and short-lived, and the desktop downloads from it with resume, as its own queue.

The desktop is divided as Steam is: the tab at the top (Loja, Biblioteca, Diário, Contas) decides
what the sidebar lists. A new page goes in `nav::Route`, with its tab. `Loja` has a page for each
store (`Route::Shop(Store)`), whose name never leaves the screen, and what matters to the user
wherever it is sold: "Para você", the wishes and their releases. Two stores never share a page, and
no shelf shows a game the user already has in any account (`storefront.rs`; on Steam by app id,
across accounts by title), nor one that is on another shelf of the page. How a shelf is laid out
(`tiles::Display`) goes by what it is for, so they do not all look the same. A new store is a variant of `Store`, a `shelves()` in its integration that
answers in the kinds of `ShelfKind`, and what the compiler then asks for.
`Biblioteca` is only what this computer plays: the games it starts and those the Steam and JAST Store
accounts can install, listed beside the page of the one chosen (`Route::Owned`). A game that is in both accounts, such
as one of Steam with its DLC on JAST Store, offers the two wherever it can be brought from
(`views/sources.rs`). `Diário` is the
catalogue: the shelves, the log, "Zerados" and the stats. The two are never mixed, and a game opens
in the tab it was clicked in. The button that adds a game says where it goes (to the PC, to the diary
or to the wishes), and recording a finished game has to stay one click away from the diary and from
the page of the game. Each of those has a dialog of its own, which asks only what matters there
(`game_form::Purpose`): the diary where the user stands with the game, "Zerados" how it went, a wish
neither. The one of the PC (`views/add_pc_game.rs`) starts from the file that opens the game, and
teaches a game of the catalogue how to open instead of adding it twice. So does importing a folder of
ROMs (`views/rom_import.rs`), which shows what it found and keeps nothing until the user confirms. What a dialog shows takes its
whole width.
"Jogando" is a shelf of the diary, and never means that the game is open: what is on it is "Em
andamento" in the banner of the library, and only a game that is running is "Aberto agora".
An account game has two images: `image_url`, what its store shows it with, and `cover()`, its box art.
The user may replace its cover and banner in the library (`account_artwork`, which syncs never touch).
They go with it into the diary, where those of the `Game` count from then on, and follow them.
The list of the library shows icons, not covers: those Steam gives its games (`icon_url`), and for the
rest what SteamGridDB has for that very title, looked up once and kept in `icons`. The cover stands in
when there is none.
The banners of Steam are only for `Loja` (`Shape::in_store`); every other page shows the cover.

A theme is a `Scheme` of the config and its `Palette`, chosen in **Configurações > Geral**; "Carbon
Dark" is the default. Text over `theme::PRIMARY` is `theme::ON_PRIMARY`, for a theme may have a white
primary colour.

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
. "Parar de jogar" asks the windows of the game to close. Ending its processes loses what was not
   saved, so it is only offered when the game stays open, and only done when the user accepts.

## Database

- A SQLite file, `%APPDATA%\Uroboros\uroboros.db`, in WAL mode. Only this app opens it.
- Migrations are embedded in the binary and run every time the app opens the file. A failed
  migration leaves the catalogue unopened, with the error on screen.
- To change the schema, add `crates/backend/migrations/NNNN_description.sql` with the next
  number. Never edit or delete one that was already applied: sqlx checks their hashes.
  `0001_initial.sql` is the PostgreSQL schema of the old server, folded into one.
- A transaction that writes starts with `BEGIN IMMEDIATE` (`Db::write`): one that read first would
  fail, not wait, when a sync wrote in between. Timestamps are RFC 3339 text in UTC, so they compare
  as text.
- Data comes and goes as backups (`GET /api/backup`, `POST /api/restore`), JSON in the shape of
  `uroboros_shared::Backup`. That is also how the catalogue of GameLog, its old server, came over.
- `tests/api.rs` drives the routes against a database in memory, one per test: no setup needed.

## Integrations

| Provider     | Used for                       | Settings (named as in the old `.env`)        |
| ------------ | ------------------------------ | -------------------------------------------- |
| IGDB         | Metadata, covers, screenshots, time to beat | `IGDB_CLIENT_ID`, `IGDB_CLIENT_SECRET`       |
| VNDB         | Metadata, covers, screenshots, user's list | `VNDB_USER`, `VNDB_TOKEN` (list only)        |
| Steam        | Store shelves, search, prices, screenshots, reviews, games, family, wishlist, achievements, friends | `STEAM_API_KEY`, `STEAM_ID` (sync only) |
| PlayStation  | Games, trophies, wishlist, friends | `PSN_NPSSO` (unofficial API, expires ~60 d)  |
| JAST Store   | Store shelves and pages (public), games bought there and their files | `JAST_EMAIL`, `JAST_PASSWORD` (games only, unofficial API) |
| SteamGridDB  | Alternative covers, heroes, the icons of desktop shortcuts and of the library | `STEAMGRIDDB_API_KEY`                        |
| iiDB         | Alternative covers and heroes  | `IIDB_API_KEY`                               |
| HowLongToBeat | Time to beat when IGDB has none | None (private site API, renamed at times)   |
| DeepL        | Descriptions in Portuguese, only on request | `DEEPL_API_KEY`                       |

A missing key disables that provider with a clear error; it never stops the app. Saving the keys
takes effect at once (`Providers::reconfigure`).

## Conventions

- **Code, comments, identifiers, docs, logs, API errors and commits are in English.**
  The only Portuguese (pt-BR) in the repository is text shown in the desktop UI and the
  owner's data in `docs/`.
- Comments explain *why*, not *what*.
- `cargo fmt` and `cargo clippy --workspace --all-targets -- -D warnings` must be clean.
- No `unwrap()`/`expect()` outside tests and startup code.
- Never block the GPUI main thread: I/O goes through `api.rs` or `images.rs`.
- Text takes a step of `theme::TypeScale` by what it is (`theme.rs` lists them): GPUI's `text_xs` and
  the rest are refused by clippy (`crates/desktop/clippy.toml`). Titles have three steps: the
  section of a page (`section_title`), a part of a section, card or dialog (`block_title`), and every
  dialog has `dialog_title`.
- No button is left bare: one with text is `.soft()` (`widgets::Soft`), one with an icon only
  `.secondary()`. Only those of the title bar (the arrows, the gear and reloading the catalogue)
  and of the bar at the foot (adding a game and the friends) are ghosts.
- What scrolls keeps `theme::SCROLL_GUTTER` free on its right, where its bar shows.
- What waits for content is that content laid out in blocks, at the same sizes (`Display::waiting`,
  `section::waiting`): nothing may move when it arrives. Lines of text it replaces have a fixed height.
  What cannot know its height ahead, such as a description or a card that may not come, goes in
  `grow::grow`, which eases from the height it had to the new one instead of jumping.
- A page that lists the catalogue or an account goes through `tiles::page`, which builds only the
  lines in sight and so needs lines of a known height. `tiles::render` builds every tile: only for a few.
- Every integration is tested against a mock server (`wiremock`), never the live API.

## Commits

Work only on `main`: commit and push straight to it. No feature branches and no pull requests.

Always in English, following [Conventional Commits](https://www.conventionalcommits.org):

```
<type>(<scope>): <imperative summary, lower case, no trailing period>
```

- Types: `feat`, `fix`, `refactor`, `perf`, `test`, `docs`, `build`, `ci`, `chore`.
- Scopes: `desktop`, `backend`, `shared`, or omitted for repo-wide changes.
- One logical change per commit. Breaking changes use `!` and a `BREAKING CHANGE:` footer.

Examples: `feat(desktop): add cover picker`, `fix(backend): reject finish date before start date`.

## Commands

```powershell
cargo run -p uroboros-desktop         # The app, with its backend and catalogue
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo build --release -p uroboros-desktop   # target/release/uroboros-desktop.exe
./packaging/package.ps1 -Installer   # target/dist/velopack, needs the vpk of .NET
```

Building needs the MSVC toolchain (Visual Studio Build Tools with the Windows SDK).

## Releases

- The installed app looks for the latest release of this repository when it opens and every 6
  hours, downloads it and installs it when it closes. A build run from anywhere else never updates.
- To publish one: set `version` in the root `Cargo.toml`, run any cargo command to update
  `Cargo.lock`, commit, and push an annotated tag `vX.Y.Z`. Its message becomes the release notes:
  write it to a file and tag with `git tag -a vX.Y.Z --cleanup=verbatim -F notes.md`, or git drops
  every line that starts with `#`, the Markdown headings with them.
  **Release notes, the release title and everything else in a release are in English only.** Only
  tag when the user asks.
- A release holds only what installing and updating need: `Uroboros.App-win-Setup.exe`, the
  `.nupkg` packages and `releases.win.json`. No portable zip (`--noPortable`), no checksum file
  (GitHub shows the SHA-256 of each asset), and the legacy `RELEASES` that vpk writes for Squirrel
  is deleted from the draft before it is published.
- The package is `Uroboros.App` because uninstalling removes `%LOCALAPPDATA%\Uroboros.App`, and
  `%LOCALAPPDATA%\Uroboros` already holds the covers. Never rename it: installed apps would not
  find their updates. The app was called GameLog; `config::adopt_legacy_folders`
  moves its `GameLog` folders over once.
- The `velopack` crate and the `vpk` tool (`package.ps1`, `build.yml`) have the same version.

## Configuration and secrets

- In `%APPDATA%\Uroboros`: `config.json` with the theme, how each game opens, the emulators, the
  folder of the downloads, the place of the friends window, the closed shelves and the profiles,
  whose chosen picture is copied into `profile\`; `sessions.json`
  with the sessions still running or not recorded yet; `downloads.json` with the queue of downloads;
  `uroboros.db`, the catalogue; and `backups\`, the copies the app makes once a day and around a
  restore (`backup.rs`, the last 14 kept), never of an empty catalogue.
- The keys of the providers, `ProviderSettings`, are one JSON in Windows Credential Manager
  (`Uroboros`, `providers`), edited in **Configurações > Integrações**, which can also import the
  `.env` the keys used to live in. They are never in a backup.
- `UROBOROS_CONFIG_DIR` overrides the directory for tests, in which case the keys are read from
  `providers.json` there and Credential Manager is left alone.
- Never commit `.env`, keys or database files.
