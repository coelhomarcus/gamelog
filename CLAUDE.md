# CLAUDE.md

> **Do not change this file on your own.** No AI agent edits, adds to or removes anything from
> `CLAUDE.md` without asking the owner first and getting a yes, every time, for that very change,
> even when the change seems to follow from the work at hand.

**Uroboros**: a personal game catalogue and launcher ("my own Backloggd") for Windows. **Single
user, forever**: no accounts, no multi-tenancy, no social features. Do not add abstractions for
users that will never exist.

The one exception is the profile (`profile.rs`): a name and a picture over the connected accounts,
kept in the config. There is one, but the config keeps a list and everything reads it through
`profile::current`, so more can come without moving what is saved. It never reaches the catalogue.
The window of friends only shows what Steam and PlayStation say friends are doing: nothing is stored
or sent.

## Stack

| Part    | Technology                                                |
| ------- | --------------------------------------------------------- |
| Desktop | Rust + **GPUI** (through `gpui-kit`), native Windows app  |
| Backend | Rust library + SQLx + SQLite, run inside the desktop app  |
| Shared  | Plain Rust crate with the DTOs both sides speak           |

Hard constraints:

- The desktop app is GPUI only. **No Tauri, Electron, webview, HTML, CSS or JavaScript.**
- Everything is Rust.
- There is no server. The backend is a library the desktop runs in its own process, on a SQLite
  file of this computer. Its Axum routes are answered in memory (`Backend::call`), never on a
  socket: no port, no token. The keys of the providers are typed in the app.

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
    src/showcase.rs      Screenshots and description of a game, read from the stores when opened.
    src/storefront.rs    The shelves of the stores, without what the user already has.
    src/sync.rs          Account syncs: on request, and every 2 hours for each configured account.
    src/integrations/    One module per provider, each with an overridable base URL.
  desktop/   GPUI application.
    src/api.rs           The calls to the backend, run on a Tokio runtime, awaited from GPUI tasks.
    src/backup.rs        The copies of the catalogue the app makes by itself.
    src/downloads/       The queue of downloads from JAST Store: `mod.rs` the queue, `transfer.rs`
                         one file over HTTP with resume, `unpack.rs` its archive (zip directly,
                         other formats with 7-Zip or Windows tar), `install.rs` where an installer
                         put the game.
    src/emulators.rs     The supported emulators (see "Emulators") and the options of each.
    src/grow.rs          A block that eases to the height of its content when the content changes.
    src/hint.rs          The tooltips of what is not a button of the kit, centred on their element.
    src/images.rs        Cover download, downscale and disk cache. Memory is limited by size, and
                         emptied when the window is out of sight.
    src/index.rs         Where each game and what belongs to it is in the library, by id.
    src/instance.rs      One Uroboros at a time; a later one hands over `--play <id>` and quits.
    src/jump_list.rs     The games played last, in the menu of the icon in the taskbar.
    src/launcher.rs      How this computer starts each game: Steam's own files, or a program,
                         shortcut or emulator the user chose.
    src/logos.rs         The logos of the integrations and emulators, as app icons.
    src/menu.rs          Our menus (the gear of a page, a right click, the order of a list), drawn
                         as Steam draws its own: the kit's lines are too small.
    src/nav.rs           The pages, the tab each one belongs to and the history of the arrows.
    src/owned.rs         The library: what this computer starts and what its PC accounts install.
    src/pcsx2.rs         Where PCSX2 is, its version, its BIOS and its folders of games, read as
                         Hydra Launcher does.
    src/playing.rs       Where each game stands, from "Jogar" to "Parar de jogar" and its end.
    src/profile.rs       Who uses the app: a name and a picture over the accounts.
    src/roms.rs          The games in a folder of ROMs: tracks, discs and the names consoles keep.
    src/sessions.rs      Play sessions, measured from the processes of the games.
    src/shell.rs         The window: tabs at the top, sidebar, page and the bar at the foot.
    src/shortcut.rs      Windows shortcuts: those put on the desktop, and those the user chose.
    src/state.rs         `AppState` entity: the in-memory copy of the library.
    src/systems.rs       The systems games are played on, and their icons.
    src/theme.rs         The themes (`Palette`) and typography. Colours come from here, never inline.
    src/update.rs        Updates from the releases on GitHub, installed when the app closes.
    src/widgets.rs       Covers, stars, chips and other pieces the screens share.
    src/views/           One module per screen or dialog. `sidebar/` has the bar of each tab but the
                         diary (`diary.rs`) and the wishes (`wishlist.rs`), which have none and share
                         the head of their walls (`page_head.rs`),
                         `game_page/` the page of a game (`layout.rs` lays it out, `banner.rs` its
                         banner and logo),
                         `friends.rs` a window of its own, `manage.rs` the menu of a game (its gear
                         and a right click: what is done now and then goes there, not on the page),
                         `personalize.rs` its art, `artwork_picker.rs` the images of one kind and
                         `path_field.rs` the field of a file or a folder.
    assets/              `logo.svg` and `logo_24.svg` (pixel art of 16 and 24 pixels) and the
                         `icon.ico` made from them by `examples/render_icon.rs`; `systems/` the icons
                         we drew for the consoles; `platforms/` the logos of the accounts, one colour
                         (Simple Icons, CC0, and JAST Store's from its site); `integrations/` the
                         logos as app icons (from each site, or Simple Icons on the brand colour);
                         `fonts/` Figtree and its licence.
packaging/   `package.ps1` builds the app and packs its installer with Velopack;
             `test-installer.ps1` installs and uninstalls it, only in the CI.
.github/     `workflows/build.yml`: checks every push to `main` and publishes the tags `vX.Y.Z`.
             Lint and tests use the `ci` profile of `Cargo.toml`; the release build runs beside them.
docs/        The owner's source data. Read-only, and never committed: the repository is public.
```

Dependency direction: `desktop -> backend -> shared`, and `desktop -> shared`. Only the backend
talks to game providers; the views reach it through `api.rs`, never directly. Provider keys are the
backend's to use: the desktop only stores them (Credential Manager) and hands them over.

Two exceptions, both of this computer:

- The desktop reads the manifests Steam keeps on disk, starts or installs games through `steam://`
  addresses, starts the programs and emulators the user chose, and reads which processes run to
  measure play sessions. Only the sessions (a game, a start and an end) reach the catalogue; paths,
  processes and what Steam has installed stay in the local config.
- For a file bought on JAST Store the backend asks the store for a signed, short-lived address, and
  the desktop downloads from it with resume, as its own queue.
  An installer runs only when the user clicks "Instalar". The app compares the installation
  folders before and after to find the program that "Jogar" should open.

## Screens

The desktop is divided as Steam is: the tab at the top decides what the sidebar lists, but for the
wishes and the diary, which take the whole window. A new page goes in `nav::Route`, with its tab.

- **Loja**: each store has a page of its own (`Route::Shop(Store)`), whose name never leaves the
  screen. The sidebar has the stores and the wishes on sale. Two stores
  never share a page. No shelf shows a game the user has in any account (`storefront.rs`: on Steam
  by app id, across accounts by title), nor one on another shelf of the page. How a shelf is laid
  out (`tiles::Display`) goes by what it is for. A new store is a variant of `Store`, a `shelves()`
  in its integration answering in the kinds of `ShelfKind`, and what the compiler then asks for.
- **Desejados**: the wishlists of every account and the wishes of the catalogue, on one page without
  a sidebar (`views/wishlist.rs`), laid out as the diary: the tabs "Todos", "Em promoção" and
  "Lançamentos" (`Route::Wishlist`), the filters and a wall of covers. A game is there once, with the
  logos of the wishlists it is on, and when it comes out or what it costs. One of the catalogue opens
  its page in this tab (`Route::Wished`), with a button back; any other, the dialog of its store.
- **Biblioteca**: only what this computer plays: the games it starts and those the Steam and JAST
  Store accounts can install, listed beside the page of the one chosen (`Route::Owned`). It has no
  page of its own: it opens on the game played last (`Route::Home` only waits for one), and a button
  beside the filter shows only what is installed, as Steam's does. A game in
  both accounts offers the two wherever it can be brought from (`views/sources.rs`). A DLC or patch
  of JAST Store (`is_addition`) is never the game it is for, even when linked to it: it is in
  "Conteúdo adicional" on that game's page, downloaded on its own into a folder apart
  (`Config::additions_dir`), and its program never becomes what "Jogar" opens.
- **Diário**: the catalogue, on one page without a sidebar (`views/diary.rs`), as Backloggd shows the
  games of a profile: who it is of, a tab for each shelf (`Route::Shelf`) beside "Todos", the filters
  and a wall of covers, which all scroll together. A cover has only the rating or where the game
  stands under it; its name shows under the pointer. "Zerados" is one of the tabs, with a cover for
  each time a game was finished, by year. There is no page for the log nor for statistics. The page of
  a game has a button back to the shelf it was opened on. "Jogando" is a shelf, and never means the
  game is open: in the library it is "Em andamento", and only a game that runs is "Aberto agora".
- **Contas**: the games of each account, ready to add.

The library and the diary are never mixed, and a game opens in the tab it was clicked in.

The page of a game is one and the same in every tab (`game_page/layout.rs`), laid out as that of the
library of Steam: the banner with the logo over it, "Jogar" or how to install it with what matters
most beside it, and two columns, what is read on the left and the cards on the right, which become one
in a narrow window. Scrolled past, the line of "Jogar" stays at the top. A game of the catalogue
(`mod.rs`) and one only in an account (`account.rs`) each fill in a `Page`, and neither lays anything
out by itself. "Novidades" is what the developer announced on Steam, opened in the browser; nothing of
it is stored.

Adding a game says where it goes (the PC, the diary or the wishes), and recording a finished game
stays one click away from the diary and from the page of the game. Each has a dialog of its own that
asks only what matters there (`game_form::Purpose`): the diary where the user stands with the game,
"Zerados" how it went, a wish neither. Editing a game changes what it is, not where it stands: its
shelf changes on its page, its art in "Personalizar". The dialog of the PC (`views/add_pc_game.rs`)
starts from the file that opens the game, and teaches a game of the catalogue how to open instead
of adding it twice. So does importing a folder of ROMs (`views/rom_import.rs`), which keeps nothing
until the user confirms; the folder is then read again every 30 minutes (`Config::rom_folders`), and
what the import would have marked enters by itself, never what the user left out. What a dialog
shows takes its whole width.

Images:

- An account game has `image_url`, what its store shows it with, and `cover()`, its box art. The user
  may replace its cover, banner and logo in the library (`account_artwork`, which syncs never touch);
  they go with it into the diary, where those of the `Game` count from then on.
- The page of a game shows the banner and the logo the user chose, else those of the library of Steam,
  else those of SteamGridDB, kept in `page_art` for 30 days. The art of IGDB and screenshots only
  stand in for a banner found nowhere, and then the cover, blurred. Without a logo, the name of the
  game is written.
- "Ajustar logotipo" puts the logo at one of nine places of the banner, in the size the user wants
  (`LogoPlace`). It is saved with the art of the game, and the usual place is kept as none.
- The list of the library shows icons: those Steam gives (`icon_url`), else what SteamGridDB has for
  that very title, looked up once and kept in `icons`; else the cover.
- In tiles, the banners of Steam are only for `Loja` (`Shape::in_store`); every other wall shows the
  cover.

A theme is a `Scheme` of the config and its `Palette`, chosen in **Configurações > Aparência**, where
the name of the app in the title bar is also turned off; "Carbon Dark" is the default. Text over
`theme::PRIMARY` is `theme::ON_PRIMARY`: a theme may have a white primary colour.

## Domain rules

1. **"Zerados" (finished games) is curated by hand.** Rows in `finished_entries` are created, edited
   and deleted only by an explicit user action. Syncs, metadata matching and any future automation
   never write to that table. Restoring a backup (`POST /api/restore`) is such an action: it
   replaces every table in one transaction. `GameStatus` has no `Finished` variant on purpose: do
   not add one. `tests/api.rs` guards this rule.
2. A game may be finished many times (replays, other platforms): one `Game`, many `FinishedEntry`.
3. Account syncs (Steam, PlayStation, VNDB, JAST Store) write only to `platform_games`. A synced game
   enters the catalogue only when the user clicks to add it. `AccountList::Finished` is what VNDB
   says; it may prefill the form for "Zerados", which the user still has to save. A sync may link
   what it recognises without doubt (`matching::recognize`): `game_id` is the game and `finished_id`
   the playthrough. What the user linked or unlinked is never changed. The scheduled sync ignores an
   empty account: it is more likely a failure of the provider. One exception to "only
   `platform_games`": a game that leaves the wishlist of an account loses the status `Wishlist`,
   unless another account wishes for it. It stays in the catalogue, and an empty wishlist only
   counts when the user asked for the sync.
4. Automatic metadata matching accepts a single unambiguous title match. When in doubt it does
   nothing and lets the user choose.
5. Play sessions are measured while a game's processes run, however it was started, and written to
   `play_sessions` without asking. They never touch `finished_entries` or the status of a game: when
   a game starts, the desktop only offers to move it to "Jogando".
6. "Parar de jogar" asks the windows of the game to close. Ending its processes loses what was not
   saved, so it is only offered when the game stays open, and only done when the user accepts.

## Database

- A SQLite file, `%LOCALAPPDATA%\Uroboros\uroboros.db`, in WAL mode. Only this app opens it.
- Migrations are embedded in the binary and run every time the app opens the file. A failed
  migration leaves the catalogue unopened, with the error on screen. A database migrated by a newer
  build does not open in an older one.
- To change the schema, add `crates/backend/migrations/NNNN_description.sql` with the next number.
  Never edit or delete one that was applied: sqlx checks their hashes. `0001_initial.sql` is the
  PostgreSQL schema of the old server, folded into one.
- A transaction that writes starts with `BEGIN IMMEDIATE` (`Db::write`): one that read first would
  fail, not wait, when a sync wrote in between. Timestamps are RFC 3339 text in UTC, so they compare
  as text.
- Data comes and goes as backups (`GET /api/backup`, `POST /api/restore`), JSON in the shape of
  `uroboros_shared::Backup`. That is also how the catalogue of GameLog, its old server, came over.
- `tests/api.rs` drives the routes against a database in memory, one per test: no setup needed.

## Integrations

| Provider      | Used for                                                     | Settings                                  |
| ------------- | ------------------------------------------------------------ | ----------------------------------------- |
| IGDB          | Metadata, covers, screenshots, time to beat                  | `IGDB_CLIENT_ID`, `IGDB_CLIENT_SECRET`    |
| VNDB          | Metadata, covers, screenshots, the user's list               | `VNDB_USER`, `VNDB_TOKEN` (private list)  |
| Steam         | Store, prices, screenshots, reviews, banners and logos, news, games, family, wishlist, achievements, friends | `STEAM_API_KEY` and `STEAM_ID` for account data; profile, game details and friends list visibility apply |
| PlayStation   | Games, trophies, wishlist, friends                           | `PSN_NPSSO` (unofficial API, ~60 days)    |
| JAST Store    | Store (public), games bought there and their files           | `JAST_EMAIL`, `JAST_PASSWORD` (unofficial API) |
| SteamGridDB   | Alternative covers, heroes and logos, icons of shortcuts and of the library | `STEAMGRIDDB_API_KEY`      |
| RAWG          | Alternative heroes: page art and screenshots (no covers, logos or icons) | `RAWG_API_KEY`                |
| HowLongToBeat | Time to beat when IGDB has none                              | None (private site API, renamed at times) |
| DeepL         | Descriptions in Portuguese, on request                       | `DEEPL_API_KEY`                           |

Every integration is optional. A missing key disables that provider with a clear error; it never
stops the app. Saving the keys takes effect at once (`Providers::reconfigure`). The page of each one
in **Configurações > Integrações** says what it brings and which of its fields are optional.

## Emulators

Only emulators in `emulators::SUPPORTED` open games, one added at a time once it works well: for now
**PCSX2** (PlayStation 2). Each opens its games as Hydra Launcher does, with fixed arguments and
nothing for the user to switch: PCSX2 gets `-batch -fullscreen -- {rom}`, and a game does not start
without a BIOS (`pcsx2.rs`), which the app never brings or copies. **Configurações > Emuladores**
has, for each system, a setup in steps (emulator, BIOS, folders of ROMs) and a page with the tabs
Emulador, Pastas de ROM and Biblioteca.

## Conventions

- **Code, comments, identifiers, docs, logs, API errors and commits are in English.** The only
  Portuguese (pt-BR) in the repository is text shown in the desktop UI and the owner's data in
  `docs/`.
- Comments explain *why*, not *what*.
- `cargo fmt` and `cargo clippy --workspace --all-targets -- -D warnings` must be clean.
- No `unwrap()`/`expect()` outside tests and startup code.
- Never block the GPUI main thread: I/O goes through `api.rs` or `images.rs`.
- Text takes a step of `theme::TypeScale` by what it is (`theme.rs` lists them): GPUI's `text_xs`
  and the rest are refused by clippy (`crates/desktop/clippy.toml`). Titles have three steps: the
  section of a page (`section_title`), a part of a section, card or dialog (`block_title`), and
  every dialog has `dialog_title`.
- No button is left bare: one with text is `.soft()` (`widgets::Soft`), one with an icon only
  `.secondary()`. Only those of the title bar (the arrows, the gear and reloading the catalogue) and
  of the bar at the foot (adding a game and the friends) are ghosts. Buttons have two sizes: the kit's
  own in pages, cards and dialogs, and `.small()` only where room is short (the title bar, toasts,
  the bar at the foot, tiles and the window of friends). No `.xsmall()`.
- A setting that is a file or a folder is a `PathField`: typed, pasted or looked for, the same everywhere.
- A tooltip on anything but a button of the kit is `.hint()` (`hint::Hint`): GPUI's `.tooltip()`
  opens at the pointer, not on the element.
- What scrolls keeps `theme::SCROLL_GUTTER` free on its right, where its bar shows.
- What waits for content is that content laid out in blocks, at the same sizes (`Display::waiting`,
  `section::waiting`): nothing may move when it arrives. Lines of text it replaces have a fixed
  height. What cannot know its height ahead, such as a description or a card that may not come,
  goes in `grow::grow`, which eases to the new height instead of jumping.
- A page that lists the catalogue or an account goes through `tiles::wall`, which builds only the
  lines in sight and so needs lines of a known height, the head of the wall too.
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
cargo run -p uroboros-desktop                # The app, with its backend and catalogue
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo build --release -p uroboros-desktop    # target/release/uroboros-desktop.exe
./packaging/package.ps1 -Installer           # target/dist/velopack, needs the vpk of .NET
```

Building needs the MSVC toolchain (Visual Studio Build Tools with the Windows SDK).

## Releases

- The installed app looks for the latest release of this repository when it opens and every 6
  hours, downloads it and installs it when it closes. A build run from anywhere else never updates.
- To publish one: set `version` in the root `Cargo.toml`, run any cargo command to update
  `Cargo.lock`, commit, and push an annotated tag `vX.Y.Z`. Its message becomes the release notes:
  write it to a file and tag with `git tag -a vX.Y.Z --cleanup=verbatim -F notes.md`, or git drops
  every line that starts with `#`, the Markdown headings with them. **Everything in a release is in
  English.** Only tag when the user asks.
- A release holds only what installing and updating need: `Uroboros.App-win-Setup.exe`, the
  `.nupkg` packages and `releases.win.json`. No portable zip (`--noPortable`), no checksum file
  (GitHub shows the SHA-256 of each asset); the legacy `RELEASES` vpk writes for Squirrel is deleted
  from the draft before it is published.
- The package is `Uroboros.App` because uninstalling removes `%LOCALAPPDATA%\Uroboros.App`, and
  `%LOCALAPPDATA%\Uroboros` already holds the covers. Never rename it: installed apps would not find
  their updates. The app was called GameLog; `config::adopt_legacy_folders` moves its folders over
  once.
- The `velopack` crate and the `vpk` tool (`package.ps1`, `build.yml`) have the same version.

## Configuration and secrets

- Everything is in `%LOCALAPPDATA%\Uroboros`, beside `images\` and `icons\`: `config.json` (theme,
  how each game opens, emulators, folders of ROMs, folders of the downloads and of the DLC, friends window, profiles, whose picture is copied into
  `profile\`); `sessions.json`, the sessions still running or not recorded; `downloads.json`, the
  queue of downloads; `uroboros.db`, the catalogue; and `backups\`, the copies made once a day and
  around a restore (`backup.rs`, the last 14), never of an empty catalogue.
  `config::adopt_roaming_folder` brings over, once, what older versions kept in `%APPDATA%\Uroboros`.
- The keys of the providers, `ProviderSettings`, are one JSON in Windows Credential Manager
  (`Uroboros`, `providers`), edited in **Configurações > Integrações**. Provider settings are
  excluded from backups.
- `UROBOROS_CONFIG_DIR` overrides the directory for tests, in which case the keys are read from
  `providers.json` there and Credential Manager is left alone.
- Never commit `.env`, keys or database files.
