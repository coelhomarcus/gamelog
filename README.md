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

The tab at the top decides what the sidebar lists:

- **Loja**: the stores, each on a page of its own: the best sellers, releases, deals, most awaited
  and free games of Steam, and the highlights of JAST Store, without the games you already have.
  Beside them, your wishlists of Steam, PlayStation and VNDB, what is on sale in them, what comes
  out soon and what friends are playing.
- **Biblioteca**: what this computer plays: the games it starts, from Steam, JAST Store or any
  program or emulator you choose, and those your accounts can install.
- **Diário**: your catalogue. Every game by shelf (playing, backlog, paused, dropped), what was
  played, finished and added day by day, every finished game by year with dates, platform, rating
  and notes, and the statistics. Finished games are only ever edited by hand; no sync writes to
  them.
- **Contas**: the games of your Steam, PlayStation, VNDB and JAST Store accounts, ready to add.

The time you play is measured while a game runs, however it was started. The bar at the foot
follows the downloads of the games bought on JAST Store and opens **Amigos**, a small window with
who is online on Steam and PlayStation and what they are playing.

Metadata, covers and screenshots come from IGDB, VNDB, Steam, SteamGridDB and iiDB; time to beat
from IGDB and HowLongToBeat; translations of descriptions, on request, from DeepL.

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
| The catalogue            | `%APPDATA%\Uroboros\uroboros.db` (SQLite)      |
| Daily copies of it       | `%APPDATA%\Uroboros\backups` (the last 14)     |
| Theme, how games open    | `%APPDATA%\Uroboros\config.json`               |
| Keys of the integrations | Windows Credential Manager                     |
| Covers and icons         | `%LOCALAPPDATA%\Uroboros`                      |

- **Configurações > Integrações** has one section per service, with where to get each key. Every
  integration is optional: one without its key is simply off.
- **Configurações > Backup** saves the whole catalogue as JSON and restores it. The app also saves a
  copy by itself once a day, and before and after every restore.

### Coming from GameLog

Uroboros was called GameLog. Its local settings move over by themselves the first time Uroboros
opens. The catalogue comes over as a backup:

1. In GameLog, open **Configurações > Backup** and click **Salvar backup**.
2. In Uroboros, open **Configurações > Backup**, click **Escolher arquivo** and pick that file.
3. In **Configurações > Integrações**, click **Importar .env** to fill in the keys from an old
   `.env` file, or type them in.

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
git tag -a v0.4.0 --cleanup=verbatim -F notes.md   # keeps the Markdown headings
git push origin main v0.4.0
```

A release has the installer and the update packages the installed apps read: `Setup.exe`, the
`.nupkg` files and `releases.win.json`.
