<p align="center">
  <img src="crates/desktop/assets/logo.svg" width="112" alt="Uroboros">
</p>

<h1 align="center">Uroboros</h1>

<p align="center">
  A personal game catalogue and launcher for Windows, written in Rust.<br>
  Everything runs and stays on your computer.
</p>

<p align="center">
  <a href="https://github.com/coelhomarcus/uroboros/releases/latest">Download</a> ·
  <a href="CLAUDE.md">Architecture</a>
</p>

---

Uroboros keeps every game you own, play, want and finished in one place, and starts them for you.
It is a native app built with [GPUI](https://www.gpui.rs), with its catalogue in a SQLite file on
this computer: no account, no server, no cloud.

## What it does

Each tab at the top is a part of the app:

- **Loja**: the stores, each on a page of its own: the best sellers, releases, deals, most awaited
  and free games of Steam, and the highlights of JAST Store, without the games you already have.
- **Desejados**: your wishlists of Steam, PlayStation and VNDB on one page, with what is on sale and
  what comes out soon.
- **Biblioteca**: what this computer plays: the games it starts, from Steam, JAST Store, a program
  you choose or PCSX2, and those your accounts can install.
- **Diário**: your catalogue, on one wall of covers: every game by shelf (playing, backlog, paused,
  dropped), and every finished game by year with dates, platform, rating and notes. Finished games
  are only ever edited by hand; no sync writes to them.
- **Contas**: the games of your Steam, PlayStation, VNDB and JAST Store accounts, ready to add.

The page of a game is laid out as in the library of Steam: its banner and logo, which you can change
and place, "Jogar", your achievements, its news and where it stands in your diary.

The time you play is measured while a game runs, however it was started. The bar at the foot
follows the downloads of the games bought on JAST Store and opens **Amigos**, a small window with
who is online on Steam and PlayStation and what they are playing.


## What it supports

Support grows one piece at a time: a service or emulator joins the table when it works as it
should, not before. Every integration is optional and is set up in **Configurações > Integrações**.

### Accounts

| Service     | What it brings                                             | How it signs in                         |
| ----------- | ---------------------------------------------------------- | --------------------------------------- |
| Steam       | Games, Steam Family, playtime, wishlist, friends, achievements | Steam API key and SteamID64; profile, game details and friends list visibility apply |
| PlayStation | Games, playtime, trophies, wishlist, friends               | The `npsso` of playstation.com (expires in about two months) |
| JAST Store  | Games bought there, downloaded and installed by the app    | E-mail and password                     |
| VNDB        | Your visual novel list, progress and wishlist              | User name, and a token for a private list |

### Stores

| Store      | Shelves                                                     |
| ---------- | ----------------------------------------------------------- |
| Steam      | Best sellers, new releases, deals, most awaited, highly rated, free games |
| JAST Store | Featured, deals, hot this week, best sellers, new releases, upcoming, highly rated |

Neither shows a game you already have in any account.

### Information and images

| Service       | What it brings                                       | Needs      |
| ------------- | ---------------------------------------------------- | ---------- |
| IGDB          | Covers, details and time to beat of most games       | A free Twitch app (recommended) |
| SteamGridDB   | Other covers, banners, logos and icons               | A free key |
| RAWG          | Other banners: page art and screenshots              | A free key |
| HowLongToBeat | Time to beat when IGDB has none                      | Nothing    |
| DeepL         | Descriptions in Portuguese, on request               | A key (the free plan is enough) |
| Steam, VNDB   | Screenshots, descriptions and covers of their games; from Steam, banners, logos and news too | Nothing |

### Starting games

| How                    | What                                                                 |
| ---------------------- | -------------------------------------------------------------------- |
| Steam                  | Games Steam has installed, read from its own files                   |
| JAST Store             | Games downloaded by the app, with resume, and their DLC apart        |
| Programs and shortcuts | Any `.exe` or `.lnk`, with arguments, folder and administrator      |
| PCSX2 2.x              | PlayStation 2: `.iso`, `.bin`, `.img`, `.mdf`, `.gz`, `.cso`, `.zso`, `.chd`, in full screen and closing with the game. It needs your own BIOS |

Folders of ROMs are imported once and then read again every 30 minutes, so new games come in by
themselves. Play time is measured however a game was started.

## Install

Download `Uroboros.App-win-Setup.exe` from the
[latest release](https://github.com/coelhomarcus/uroboros/releases/latest) and open it. It needs no
administrator. The installer is not signed, so Windows may ask to confirm it the first time.

From then on the app updates itself: it downloads a new release while it is open and installs it
when it closes. **Configurações > Geral** shows the version and turns this off. Uninstalling keeps
your catalogue and settings.

## Your data

| What                     | Where                                          |
| ------------------------ | ---------------------------------------------- |
| The catalogue            | `%LOCALAPPDATA%\Uroboros\uroboros.db` (SQLite) |
| Daily copies of it       | `%LOCALAPPDATA%\Uroboros\backups` (the last 14) |
| Theme, how games open    | `%LOCALAPPDATA%\Uroboros\config.json`           |
| Covers and icons         | `%LOCALAPPDATA%\Uroboros\images`, `icons`       |
| Keys of the integrations | Windows Credential Manager                     |

Everything the app keeps is in that one folder; the app itself is installed beside it, in
`%LOCALAPPDATA%\Uroboros.App`. Older versions kept the catalogue in `%APPDATA%\Uroboros`: it moves
over by itself the first time a newer one opens.

- **Configurações > Integrações** has one card per service, with where to get each key. Every
  integration is optional: one without its key is simply off.
- **Configurações > Backup** saves the whole catalogue as JSON and restores it. The app also saves a
  copy by itself once a day, and before and after every restore.

### Coming from GameLog

Uroboros was called GameLog. Its local settings move over by themselves the first time Uroboros
opens. The catalogue comes over as a backup:

1. In GameLog, open **Configurações > Backup** and click **Salvar backup**.
2. In Uroboros, open **Configurações > Backup**, click **Escolher arquivo** and pick that file.
3. In **Configurações > Integrações**, type the keys in again: they never travel in a backup.

## Build from source

Needs Rust and the Visual Studio Build Tools (C++ tools and Windows SDK).

```powershell
cargo run -p uroboros-desktop                # run the app
cargo test --workspace                       # no setup: the tests use SQLite in memory
cargo build --release -p uroboros-desktop    # target\release\uroboros-desktop.exe
```

The release build is a single file that can be copied anywhere. Run like this, it does not update
itself. `.\packaging\package.ps1 -Installer` makes the installer, with
`dotnet tool install -g vpk --version 1.2.161`.

## Release a version

Set `version` in `Cargo.toml`, commit it with `Cargo.lock` and push an annotated tag with the same
number. GitHub Actions lints and tests on one runner while another builds and packs the installer,
then publishes the release with the message of the tag, in English, as its notes:

```powershell
git tag -a v0.5.0 --cleanup=verbatim -F notes.md   # keeps the Markdown headings
git push origin main v0.5.0
```

A release has the installer and the update packages the installed apps read: `Setup.exe`, the
`.nupkg` files and `releases.win.json`.
