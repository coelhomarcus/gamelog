<img src="crates/desktop/assets/logo.svg" width="96" alt="">

# GameLog

A personal game catalogue and launcher: a native Windows app in Rust (GPUI), with its backend and
its SQLite catalogue inside it. One user, no accounts, no server.

The tab at the top decides what the sidebar lists:

- **Biblioteca**: every game by shelf (playing, backlog, paused, finished, dropped), what this
  computer can start now, from Steam, JAST Store or any program you choose, and the downloads.
- **Loja**: the wishlists of Steam, PlayStation and VNDB, what is on sale, what comes out soon and
  what friends are playing.
- **Diário**: the log. What was played, finished and added day by day, every finished game by year
  with dates, platform, rating and notes, and the statistics. Finished games are only edited by
  hand; no sync ever writes to them.
- **Contas**: the games of Steam, PlayStation, VNDB and JAST Store.

The bar at the foot follows the downloads of the games bought on JAST Store and opens **Amigos**, a
small window with who is online on Steam and PlayStation and what they are playing.

- **Integrations**: IGDB, VNDB, Steam, PlayStation, JAST Store, SteamGridDB, iiDB and HowLongToBeat.

Architecture and conventions are in [CLAUDE.md](CLAUDE.md).

## Install

Download `GameLog.App-win-Setup.exe` from the
[latest release](https://github.com/coelhomarcus/gamelog/releases/latest) and open it. It needs no
administrator. The installer is not signed, so Windows may ask to confirm it the first time.

From then on the app updates itself: it downloads a new release while it is open and installs it
when it closes. **Configurações > Geral** shows the version and turns this off. Uninstalling keeps the
configuration.

## Your data

Everything lives on this computer: the catalogue is a SQLite file in `%APPDATA%\GameLog`, and the
keys of the integrations are kept in Windows Credential Manager. There is no server to run.

- **Configurações > Integrações** has one section per service, with where to get each key. Whoever
  used the old server can bring all of them at once with **Importar .env**.
- **Configurações > Backup** saves the whole catalogue as JSON and restores it. The app also saves a
  copy by itself once a day, and before every restore, keeping the last 14.

### Coming from the server

The catalogue of the old server comes over as a backup:

1. In the last version that talked to the server (0.1.x), open **Configurações > Backup** and click
   **Salvar backup**.
2. Install this version, open **Configurações > Backup**, click **Escolher arquivo** and pick that
   file.
3. In **Configurações > Integrações**, click **Importar .env** and pick the `.env` of the server.

## Run locally

Needs Rust and the Visual Studio Build Tools (C++ tools and Windows SDK).

```powershell
cargo run -p gamelog-desktop
cargo test --workspace         # no database to set up: the tests use SQLite in memory
```

## Build the app

```powershell
cargo build --release -p gamelog-desktop
```

The result is `target\release\gamelog-desktop.exe`, a single file that can be copied anywhere. Run like
this, it does not update itself.

`.\packaging\package.ps1 -Installer` makes the installer, with
`dotnet tool install -g vpk --version 1.2.161`.

## Release a version

Set `version` in `Cargo.toml`, commit it with `Cargo.lock` and push an annotated tag with the same
number. GitHub Actions lints and tests on one runner while another builds and packs the installer,
then publishes the release, with the
message of the tag as its notes:

```powershell
git tag -a v0.2.0 -m "O que mudou"
git push origin main v0.2.0
```
