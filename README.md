<img src="crates/desktop/assets/logo.svg" width="96" alt="">

# GameLog

A personal game catalogue and launcher: a native Windows app in Rust (GPUI) and a Rust backend meant to
run on a private server. One user, no accounts.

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

## Run locally

Needs Rust, the Visual Studio Build Tools (C++ tools and Windows SDK) and a PostgreSQL to
connect to.

```powershell
Copy-Item .env.example .env    # then set API_TOKEN and DATABASE_URL
cargo run -p gamelog-server
cargo run -p gamelog-desktop   # in another terminal
```

In the app, open **Configurações** and enter `http://127.0.0.1:8080` and the `API_TOKEN`.

The tests also need `TEST_DATABASE_URL` in `.env`. They only create temporary tables.

## Deploy with Dokploy

1. Create an **Application** from this repository. Build type: **Dockerfile**, path
   `Dockerfile`.
2. Environment: set `API_TOKEN` to a long random value and `DATABASE_URL` to the PostgreSQL
   address, plus the keys of the integrations you want (see [.env.example](.env.example)).
   Do not set `BIND_ADDR`.
3. Domains: add your domain with container port **8080** and HTTPS on. The app refuses plain
   HTTP outside the local network.
4. Deploy, check `https://your-domain/health`, then connect the app.

Pending database migrations run every time the server starts, before it accepts requests. The
container keeps no data of its own: back up the PostgreSQL database, or use **Salvar backup** in
**Configurações** to download the whole catalogue as JSON, which **Restaurar backup** loads back.

## Build the app

```powershell
cargo build --release -p gamelog-desktop
```

The result is `target\release\gamelog-desktop.exe`, a single file that can be copied anywhere.
