<img src="crates/desktop/assets/logo.svg" width="96" alt="">

# GameLog

A personal game catalogue and launcher: a native Windows app in Rust (GPUI) and a Rust backend meant to
run on a private server. One user, no accounts.

- **Início**: what is being played, what could come next, wished games on sale and the last
  finished ones.
- **Biblioteca**: every game. The finished ones come first, by year, with dates, platform, rating
  and notes. Those are only edited by hand; no sync ever writes to them.
- **Backlog**: what is left to play.
- **Desejados**: the wishlists of Steam, PlayStation and VNDB, and the wished games on none of them.
- **Amigos**: a bar at the right with who is online on Steam and PlayStation, and what they are playing.
- **Instalados**: what this computer can start now, from Steam, JAST Store or any program you choose.
- **Downloads**: the games, patches and extras bought on JAST Store, downloaded one at a time, with
  pause and resume. The bar at the foot of the window follows them on every screen.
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
