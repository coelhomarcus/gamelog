<p align="center">
  <img src="crates/desktop/assets/logo.svg" width="112" alt="Uroboros">
</p>

<h1 align="center">Uroboros</h1>

<p align="center">
  A personal game catalogue for Windows, written in Rust.<br>
  Everything runs and stays on your computer.
</p>

<p align="center">
  <a href="https://github.com/coelhomarcus/uroboros/releases/latest">Download</a> ·
  <a href="CLAUDE.md">Architecture</a>
</p>

---

Uroboros keeps every game you own, play, want and finished in one place.
It is a native app built with [GPUI](https://www.gpui.rs), with its catalogue in a SQLite file on
this computer: no account, no server, no cloud.

## What it does

Each tab at the top is a part of the app:

- **Backlog**: your catalogue, on one wall of covers: every game by shelf (playing, backlog, paused,
  dropped), and every finished game by year with dates, platform, rating and notes. Finished games
  are only ever edited by hand; no sync writes to them.
- **Wishlist**: your wishlists of Steam, PlayStation and VNDB on one page, with what is on sale and
  what comes out soon.
- **Contas**, from the icon beside the gear: the games of your Steam, PlayStation and VNDB accounts, ready to add.

The page of a game is laid out as in the library of Steam: its banner and logo, which you can change
and place, its shelf in your diary and the button to record it finished where Steam has "Jogar",
your achievements, its news and the play time your accounts report.

The title bar adds a game to the Wishlist or to the Backlog, and opens **Amigos**, a small window with
who is online on Steam and PlayStation and what they are playing.


## What it supports

Support grows one piece at a time: a service joins the table when it works as it
should, not before. Every integration is optional and is set up in **Configurações > Integrações**.

### Accounts

| Service     | What it brings                                             | How it signs in                         |
| ----------- | ---------------------------------------------------------- | --------------------------------------- |
| Steam       | Games, Steam Family, playtime, wishlist, friends, achievements | Steam API key and SteamID64; profile, game details and friends list visibility apply |
| PlayStation | Games, playtime, trophies, wishlist, friends               | The `npsso` of playstation.com (expires in about two months) |
| VNDB        | Your visual novel list, progress and wishlist              | User name, and a token for a private list |

### Information and images

| Service       | What it brings                                       | Needs      |
| ------------- | ---------------------------------------------------- | ---------- |
| IGDB          | Covers, details and time to beat of most games       | A free Twitch app (recommended) |
| SteamGridDB   | Other covers, banners and logos                      | A free key |
| RAWG          | Other banners: page art and screenshots              | A free key |
| HowLongToBeat | Time to beat when IGDB has none                      | Nothing    |
| DeepL         | Descriptions in Portuguese, on request               | A key (the free plan is enough) |
| Steam, VNDB   | Screenshots, descriptions and covers of their games; from Steam, banners, logos and news too | Nothing |

### Optional 3D boxes

Turn on **Visualização 3D** in **Configurações** to download the LaunchBox index.
Uroboros also checks VNDB for visual novels and [GameTDB](https://www.gametdb.com/)
for GameCube and Wii front covers and disc images. These lookups need no account.
The 3D image cache can be cleared independently.

Choose **Personalizar** in the viewer to switch editions. Press **Esc** to dismiss the
picker and **Esc** again to close the viewer.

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
| Theme and profile        | `%LOCALAPPDATA%\Uroboros\config.json`           |
| Covers                   | `%LOCALAPPDATA%\Uroboros\images`                |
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
