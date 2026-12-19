//! End-to-end tests of the API, against mocked providers and a SQLite database in memory.

use std::{
    collections::HashMap,
    io::{Cursor, Write as _},
};

use axum::{
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use uroboros_backend::{
    Backend,
    config::{
        Credentials, IgdbCredentials, PlayStationCredentials, ProviderSettings, SteamCredentials,
        VndbAccount,
    },
    db::Db,
    integrations::Endpoints,
    routes::{AppState, Providers},
    sync::{self, BoxPhase},
};
use uroboros_shared::{
    AccountFriends, AccountList, AccountProfile, AchievementReport, Artwork, ArtworkGame, Backup,
    BoxArt, Collection, DatePrecision, FinishedEntry, FriendOwner, FriendsProblem, GalleryImage,
    Game, GameStatus, IntegrationStatus, Library, LogoPlace, LogoPosition, MatchReport, NewsItem,
    NewsKind, PageArt, Platform, PlatformGame, Presence, SearchResult, Showcase, StorePrice,
    SyncReport, TimeSource, TimeToBeat, Translation, TrophyGrade,
};
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{
        body_partial_json, body_string_contains, header as has_header, method, path, query_param,
    },
};

use zip::{ZipWriter, write::SimpleFileOptions};

struct TestApp {
    backend: Backend,
    state: AppState,
    providers: MockServer,
}

impl TestApp {
    async fn new() -> Self {
        Self::with_credentials(Credentials {
            igdb: Some(IgdbCredentials {
                client_id: "id".into(),
                client_secret: "secret".into(),
            }),
            vndb: Some(VndbAccount {
                user: "Reader".into(),
                token: Some("vndb-token".into()),
            }),
            steam: Some(SteamCredentials {
                api_key: "steam-key".into(),
                steam_id: "76561190000000001".into(),
            }),
            playstation: Some(PlayStationCredentials {
                npsso: "npsso-value".into(),
                locale: "pt-BR".into(),
            }),
            steamgriddb_key: Some("sgdb-key".into()),
            rawg_key: Some("rawg-key".into()),
            deepl_key: Some("deepl-key:fx".into()),
            steam_country: None,
        })
        .await
    }

    async fn with_credentials(credentials: Credentials) -> Self {
        let providers = MockServer::start().await;
        let backend = Backend::new(
            Db::temporary().await.unwrap(),
            Providers::new(credentials, Endpoints::all_at(&providers.uri())).unwrap(),
        );
        Self {
            state: backend.state().clone(),
            backend,
            providers,
        }
    }

    async fn send(&self, method: Method, uri: &str, body: Body) -> (StatusCode, Vec<u8>) {
        let request = Request::builder()
            .method(method)
            .uri(uri)
            .header(header::CONTENT_TYPE, "application/json")
            .body(body)
            .unwrap();
        let (status, bytes) = self.backend.call(request).await;
        (status, bytes.to_vec())
    }

    async fn ok<T: DeserializeOwned>(&self, method: Method, uri: &str, body: Value) -> T {
        let (status, bytes) = self.send(method, uri, Body::from(body.to_string())).await;
        assert!(
            status.is_success(),
            "{uri}: {status} {}",
            String::from_utf8_lossy(&bytes)
        );
        serde_json::from_slice(&bytes).unwrap()
    }

    async fn library(&self) -> Library {
        self.ok(Method::GET, "/api/library", Value::Null).await
    }

    /// A small catalogue: one game being played, one finished twice and a few finished once.
    async fn seed(&self) {
        let space: Game = self
            .ok(
                Method::POST,
                "/api/games",
                json!({ "title": "Space Courier", "status": "playing", "platform": "PC",
                        "started_on": "2026-03-10" }),
            )
            .await;
        assert_eq!(space.data.status, Some(GameStatus::Playing));
        let playthroughs = [
            (
                "Iron Lighthouse",
                "PS5",
                Some("2026-02-01"),
                "2026-02-09",
                "Final A, com a DLC",
            ),
            ("Echoes of Dust", "PC", Some("2026-01-05"), "2026-01-12", ""),
            (
                "Echoes of Dust",
                "PS4",
                Some("2019-06-02"),
                "2019-06-20",
                "Primeira vez",
            ),
            ("Backwards Clock", "PC", None, "2023-05-05", ""),
            ("幽霊の家", "PC", Some("2025-06-08"), "2025-06-08", ""),
        ];
        let mut games: HashMap<&str, i64> = HashMap::new();
        for (title, platform, started_on, finished_on, notes) in playthroughs {
            let game_id = match games.get(title) {
                Some(id) => *id,
                None => {
                    let game: Game = self
                        .ok(
                            Method::POST,
                            "/api/games",
                            json!({ "title": title, "platform": platform }),
                        )
                        .await;
                    games.insert(title, game.id);
                    game.id
                }
            };
            let _: FinishedEntry = self
                .ok(
                    Method::POST,
                    "/api/finished",
                    json!({ "game_id": game_id, "started_on": started_on,
                            "finished_on": finished_on, "platform": platform, "notes": notes }),
                )
                .await;
        }
    }

    async fn mock(&self, verb: &str, at: &str, reply: Value) {
        Mock::given(method(verb))
            .and(path(at))
            .respond_with(ResponseTemplate::new(200).set_body_json(reply))
            .mount(&self.providers)
            .await;
    }

    async fn mock_steam(&self, owned: Value, wishlist: Value) {
        for (endpoint, reply) in [
            (
                "/steam_api/IPlayerService/GetOwnedGames/v1/",
                json!({ "response": { "games": owned } }),
            ),
            (
                "/steam_api/IWishlistService/GetWishlist/v1/",
                json!({ "response": wishlist }),
            ),
        ] {
            Mock::given(method("GET"))
                .and(path(endpoint))
                .and(query_param("key", "steam-key"))
                .and(query_param("steamid", "76561190000000001"))
                .respond_with(ResponseTemplate::new(200).set_body_json(reply))
                .mount(&self.providers)
                .await;
        }
    }

    async fn mock_vndb_list(&self) {
        self.mock(
            "GET",
            "/vndb/user",
            json!({ "Reader": { "id": "u2", "username": "Reader" } }),
        )
        .await;
        let entry = |id: &str, title: &str, label: i64| {
            json!({ "id": id, "vote": null, "added": 1700000000, "started": null,
                    "finished": null, "labels": [{ "id": label }, { "id": 12 }],
                    "vn": { "title": title, "image": null } })
        };
        let mut finished = entry("v1", "Echoes of Dust", 2);
        finished["vote"] = json!(85);
        finished["started"] = json!("2020-01-01");
        finished["finished"] = json!("2020-01-09");
        for (page, results, more) in [
            (1, vec![finished, entry("v2", "Wanted", 5)], true),
            (
                2,
                vec![entry("v3", "Hidden", 6), entry("v4", "Reading", 1)],
                false,
            ),
        ] {
            Mock::given(method("POST"))
                .and(path("/vndb/ulist"))
                .and(has_header("authorization", "Token vndb-token"))
                .and(body_partial_json(json!({ "user": "u2", "page": page })))
                .respond_with(
                    ResponseTemplate::new(200)
                        .set_body_json(json!({ "results": results, "more": more })),
                )
                .mount(&self.providers)
                .await;
        }
    }

    async fn mock_psn(&self) {
        Mock::given(method("GET"))
            .and(path("/psn_auth/authorize"))
            .and(has_header("cookie", "npsso=npsso-value"))
            .respond_with(ResponseTemplate::new(302).insert_header(
                "location",
                "com.scee.psxandroid.scecompcall://redirect/?code=v3.code&cid=x",
            ))
            .mount(&self.providers)
            .await;
        Mock::given(method("POST"))
            .and(path("/psn_auth/token"))
            .and(body_string_contains("code=v3.code"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({ "access_token": "jwt" })),
            )
            .mount(&self.providers)
            .await;
        self.mock(
            "GET",
            "/psn_api/gamelist/v2/users/me/titles",
            json!({ "titles": [{
                "titleId": "PPSA1", "name": "ASTRO BOT", "localizedName": "ASTRO BOT",
                "imageUrl": "https://image.example/astro.png", "category": "ps5_native_game",
                "playDuration": "PT20H30M1S", "lastPlayedDateTime": "2026-06-20T10:00:00Z"
            }]}),
        )
        .await;
        self.mock(
            "GET",
            "/psn_api/trophy/v1/users/me/trophyTitles",
            json!({ "trophyTitles": [
                { "npCommunicationId": "N1", "trophyTitleName": "Astro Bot",
                  "trophyTitlePlatform": "PS5", "progress": 100 },
                { "npCommunicationId": "N2", "trophyTitleName": "Old Game",
                  "trophyTitlePlatform": "PS3", "progress": 12 }
            ]}),
        )
        .await;
    }
}

#[tokio::test]
async fn saved_settings_take_effect_without_a_restart() {
    let app = TestApp::with_credentials(Credentials::default()).await;
    let status: IntegrationStatus = app.ok(Method::GET, "/api/integrations", Value::Null).await;
    assert!(!status.igdb && !status.steam);

    let mut settings = ProviderSettings::default();
    settings.igdb.client_id = "id".into();
    settings.igdb.client_secret = "secret".into();
    // Half of the Steam settings is not enough to sync.
    settings.steam.api_key = "steam-key".into();
    app.backend.reconfigure(&settings).unwrap();
    let status: IntegrationStatus = app.ok(Method::GET, "/api/integrations", Value::Null).await;
    assert!(status.igdb && !status.steam);

    app.backend
        .reconfigure(&ProviderSettings::default())
        .unwrap();
    let (status, _) = app
        .send(
            Method::POST,
            "/api/platform-games/sync/steam",
            Body::empty(),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn finishing_is_explicit_and_editable() {
    let app = TestApp::new().await;
    let game: Game = app
        .ok(
            Method::POST,
            "/api/games",
            json!({ "title": " Stray ", "status": "playing", "started_on": "2026-01-01" }),
        )
        .await;
    assert_eq!(game.data.title, "Stray");
    assert!(app.library().await.finished.is_empty());

    let entry: FinishedEntry = app
        .ok(
            Method::POST,
            "/api/finished",
            json!({ "game_id": game.id, "finished_on": "2026-01-05", "rating": 9 }),
        )
        .await;
    let library = app.library().await;
    assert_eq!(library.finished, std::slice::from_ref(&entry));
    assert_eq!(library.games[0].data.status, None);

    let uri = format!("/api/finished/{}", entry.id);
    let edited: FinishedEntry = app
        .ok(
            Method::PUT,
            &uri,
            json!({ "game_id": game.id, "finished_on": "2026-01-06" }),
        )
        .await;
    assert_eq!(edited.data.rating, None);

    let (status, _) = app.send(Method::DELETE, &uri, Body::empty()).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let library = app.library().await;
    assert!(library.finished.is_empty());
    assert_eq!(library.games.len(), 1);
}

#[tokio::test]
async fn rejects_invalid_input() {
    let app = TestApp::new().await;
    let game: Game = app
        .ok(Method::POST, "/api/games", json!({ "title": "Game" }))
        .await;
    let cases = [
        ("/api/games", json!({ "title": "  " })),
        (
            "/api/games",
            json!({ "title": "x", "cover_url": "file:///c:/x" }),
        ),
        (
            "/api/finished",
            json!({ "game_id": game.id, "started_on": "2026-02-01", "finished_on": "2026-01-01" }),
        ),
        ("/api/finished", json!({ "game_id": game.id, "rating": 11 })),
    ];
    for (uri, body) in cases {
        let (status, _) = app
            .send(Method::POST, uri, Body::from(body.to_string()))
            .await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
    }
    let (status, _) = app
        .send(
            Method::POST,
            "/api/finished",
            Body::from(json!({ "game_id": 999 }).to_string()),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// Domain rule 1: nothing automatic may touch the finished list.
#[tokio::test]
async fn syncs_and_matching_never_touch_finished_games() {
    let app = TestApp::new().await;
    app.seed().await;
    let before = app.library().await;

    app.mock_steam(
        json!([{ "appid": 1332010, "name": "Echoes of Dust", "playtime_forever": 420 }]),
        json!({}),
    )
    .await;
    app.mock_psn().await;
    app.mock_vndb_list().await;
    app.mock(
        "POST",
        "/twitch/token",
        json!({ "access_token": "t", "expires_in": 3600 }),
    )
    .await;
    app.mock(
        "POST",
        "/igdb/games",
        json!([{ "id": 7, "name": "Echoes of Dust", "cover": { "image_id": "co1" },
                 "artworks": [{ "image_id": "poster", "width": 1500, "height": 2000 },
                              { "image_id": "banner", "width": 3840, "height": 2160 }] }]),
    )
    .await;

    for platform in ["steam", "playstation", "vndb"] {
        let uri = format!("/api/platform-games/sync/{platform}");
        let _: Value = app.ok(Method::POST, &uri, Value::Null).await;
    }
    let echoes = before
        .games
        .iter()
        .find(|game| game.data.title == "Echoes of Dust")
        .unwrap();
    let uri = format!("/api/games/{}/match", echoes.id);
    let matched: MatchReport = app.ok(Method::POST, &uri, Value::Null).await;
    let matched = matched.game.unwrap().data;
    assert_eq!(matched.igdb_id, Some(7));
    assert!(matched.hero_url.unwrap().ends_with("/banner.jpg"));

    let after = app.library().await;
    assert_eq!(after.finished, before.finished);
    assert_eq!(after.games.len(), before.games.len());
    assert_eq!(after.platform_games.len(), 6);
}

#[tokio::test]
async fn scheduled_sync_reads_every_account_and_ignores_empty_ones() {
    let app = TestApp::new().await;
    app.seed().await;
    let before = app.library().await;
    app.mock_steam(
        json!([{ "appid": 1332010, "name": "Echoes of Dust", "playtime_forever": 420 }]),
        json!({}),
    )
    .await;
    app.mock_psn().await;
    app.mock_vndb_list().await;
    sync::all(&app.state).await;
    let synced = app.library().await;
    assert_eq!(synced.platform_games.len(), 6);
    assert_eq!(synced.finished, before.finished);
    assert_eq!(synced.games, before.games);

    // Steam answers with an empty account and the others do not answer at all.
    app.providers.reset().await;
    app.mock_steam(json!([]), json!({})).await;
    sync::all(&app.state).await;
    assert_eq!(app.library().await.platform_games, synced.platform_games);
}

#[tokio::test]
async fn an_expired_playstation_sign_in_is_reported_until_it_works_again() {
    let app = TestApp::new().await;
    let expired = async || {
        let status: IntegrationStatus = app.ok(Method::GET, "/api/integrations", Value::Null).await;
        status.playstation_expired
    };
    let refuse = ResponseTemplate::new(302).insert_header(
        "location",
        "com.scee.psxandroid.scecompcall://redirect/?error=login_required&error_code=4165",
    );
    assert!(!expired().await);

    // An outage says nothing about the cookie.
    sync::all(&app.state).await;
    assert!(!expired().await);

    Mock::given(path("/psn_auth/authorize"))
        .respond_with(refuse)
        .mount(&app.providers)
        .await;
    sync::all(&app.state).await;
    assert!(expired().await);

    app.providers.reset().await;
    app.mock_psn().await;
    sync::all(&app.state).await;
    assert!(!expired().await);
}

#[tokio::test]
async fn playstation_merges_play_time_and_trophies() {
    let app = TestApp::new().await;
    app.mock_psn().await;
    let _: Value = app
        .ok(
            Method::POST,
            "/api/platform-games/sync/playstation",
            Value::Null,
        )
        .await;
    let games = app.library().await.platform_games;
    let astro = games.iter().find(|g| g.name == "ASTRO BOT").unwrap();
    assert_eq!(astro.playtime_minutes, 20 * 60 + 30);
    assert_eq!(astro.trophy_progress, Some(100));
    assert_eq!(astro.system.as_deref(), Some("PS5"));
    let old = games.iter().find(|g| g.name == "Old Game").unwrap();
    assert_eq!(old.system.as_deref(), Some("PS3"));
}

#[tokio::test]
async fn adding_a_platform_game_links_it_and_survives_a_sync() {
    let app = TestApp::new().await;
    app.mock_steam(json!([{ "appid": 10, "name": "Control" }]), json!({}))
        .await;
    app.mock(
        "GET",
        "/steam_api/IStoreBrowseService/GetItems/v1",
        json!({ "response": { "store_items": [{
            "appid": 10, "name": "Control",
            "assets": { "asset_url_format": "steam/apps/10/${FILENAME}?t=1",
                        "library_capsule": "library_600x900.jpg" },
            "release": { "steam_release_date": 1598486400, "original_release_date": 1566864000 }
        }]}}),
    )
    .await;
    let sync = "/api/platform-games/sync/steam";
    let _: Value = app.ok(Method::POST, sync, Value::Null).await;
    assert!(app.library().await.games.is_empty());

    let game: Game = app
        .ok(
            Method::POST,
            "/api/platform-games/add",
            json!({ "platform": "steam", "external_id": "10", "status": "backlog" }),
        )
        .await;
    assert_eq!(game.data.steam_app_id, Some(10));
    assert_eq!(game.data.status, Some(GameStatus::Backlog));
    assert!(
        game.data
            .cover_url
            .unwrap()
            .ends_with("/steam/apps/10/library_600x900.jpg?t=1")
    );
    assert_eq!(game.data.release_date.unwrap().to_string(), "2019-08-27");

    let _: Value = app.ok(Method::POST, sync, Value::Null).await;
    assert_eq!(app.library().await.platform_games[0].game_id, Some(game.id));
}

#[tokio::test]
async fn account_games_link_to_playthroughs_and_links_survive_syncs() {
    let app = TestApp::new().await;
    app.seed().await;
    let before = app.library().await;
    let game = |title: &str| {
        let found = before.games.iter().find(|game| game.data.title == title);
        found.unwrap().id
    };
    let (ghosts, echoes) = (game("幽霊の家"), game("Echoes of Dust"));
    let entries = |id| before.finished.iter().filter(move |e| e.data.game_id == id);

    app.mock(
        "GET",
        "/vndb/user",
        json!({ "Reader": { "id": "u2", "username": "Reader" } }),
    )
    .await;
    let finished = |id: &str, title: &str, original: &str| {
        json!({ "id": id, "vote": null, "added": 1700000000, "started": null, "finished": null,
                "labels": [{ "id": 2 }],
                "vn": { "title": title, "titles": [{ "title": original, "latin": null }],
                        "image": null } })
    };
    app.mock(
        "POST",
        "/vndb/ulist",
        json!({ "more": false, "results": [
            finished("v10", "Yuurei no Ie", "幽霊の家"),
            finished("v11", "Echoes of Dust", "Echoes of Dust"),
            finished("v12", "Never Played", "Never Played"),
        ]}),
    )
    .await;
    let sync = async || {
        let uri = "/api/platform-games/sync/vndb";
        let _: Value = app.ok(Method::POST, uri, Value::Null).await;
        let found = app.library().await.platform_games;
        ["v10", "v11", "v12"].map(|id| {
            let item = found.iter().find(|item| item.external_id == id).unwrap();
            (item.game_id, item.finished_id)
        })
    };
    let only = entries(ghosts).next().unwrap().id;
    assert_eq!(
        sync().await,
        [
            (Some(ghosts), Some(only)),
            // Finished twice, so the user has to say which time this was.
            (Some(echoes), None),
            (None, None),
        ]
    );

    let link = "/api/platform-games/link";
    let body = |id: &str, game: Option<i64>, finished: Option<i64>| json!({ "platform": "vndb", "external_id": id, "game_id": game, "finished_id": finished });
    let wrong = body("v11", Some(echoes), Some(only)).to_string();
    let (status, _) = app.send(Method::PUT, link, wrong.into()).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let first_time = entries(echoes).next_back().unwrap().id;
    let _: Value = app
        .ok(
            Method::PUT,
            link,
            body("v11", Some(echoes), Some(first_time)),
        )
        .await;
    let _: Value = app.ok(Method::PUT, link, body("v10", None, None)).await;
    assert_eq!(
        sync().await,
        [(None, None), (Some(echoes), Some(first_time)), (None, None)]
    );

    let uri = format!("/api/finished/{first_time}");
    app.send(Method::DELETE, &uri, Body::empty()).await;
    assert_eq!(sync().await[1], (Some(echoes), None));
    assert_eq!(
        app.library().await.finished.len(),
        before.finished.len() - 1
    );
}

#[tokio::test]
async fn reads_the_vndb_list_with_progress_dates_and_votes() {
    let app = TestApp::new().await;
    app.mock_vndb_list().await;
    let sync = "/api/platform-games/sync/vndb";
    let _: Value = app.ok(Method::POST, sync, Value::Null).await;
    let library = app.library().await;
    let find = |id: &str| library.platform_games.iter().find(|g| g.external_id == id);

    let finished = find("v1").unwrap();
    assert_eq!(finished.list, AccountList::Finished);
    assert_eq!(finished.rating, Some(9));
    assert_eq!(finished.finished_on.unwrap().to_string(), "2020-01-09");
    assert_eq!(find("v2").unwrap().list, AccountList::Wishlist);
    assert_eq!(find("v4").unwrap().list, AccountList::Playing);
    assert!(find("v3").is_none(), "blacklisted");
    assert!(library.games.is_empty());

    app.mock(
        "POST",
        "/vndb/vn",
        json!({ "results": [{ "id": "v2", "title": "Wanted", "description": "About" }] }),
    )
    .await;
    let game: Game = app
        .ok(
            Method::POST,
            "/api/platform-games/add",
            json!({ "platform": "vndb", "external_id": "v2", "status": "wishlist" }),
        )
        .await;
    assert_eq!(game.data.vndb_id.as_deref(), Some("v2"));
    assert_eq!(game.data.summary.as_deref(), Some("About"));
    assert_eq!(game.data.status, Some(GameStatus::Wishlist));
}

#[tokio::test]
async fn reads_the_steam_wishlist_without_owned_games() {
    let app = TestApp::new().await;
    app.mock_steam(
        json!([{ "appid": 10, "name": "Owned" }]),
        json!({ "items": [
            { "appid": 10, "date_added": 1700000000 },
            { "appid": 20, "date_added": 1700000000 }
        ]}),
    )
    .await;
    app.mock(
        "GET",
        "/steam_api/IStoreBrowseService/GetItems/v1",
        json!({ "response": { "store_items": [
            { "appid": 10, "name": "Owned" },
            { "appid": 20, "name": "Wanted", "assets": {
                "asset_url_format": "steam/apps/20/${FILENAME}", "header": "abc/header.jpg" } }
        ]}}),
    )
    .await;
    let sync = "/api/platform-games/sync/steam";
    let _: Value = app.ok(Method::POST, sync, Value::Null).await;
    let games = app.library().await.platform_games;
    assert_eq!(games.len(), 2);
    let wanted = games.iter().find(|g| g.external_id == "20").unwrap();
    assert_eq!(
        (wanted.name.as_str(), wanted.list),
        ("Wanted", AccountList::Wishlist)
    );
    let image = wanted.image_url.as_deref().unwrap();
    assert!(image.ends_with("/steam/apps/20/abc/header.jpg"));
    assert!(wanted.added_at.is_some());
    let owned = games.iter().find(|g| g.external_id == "10").unwrap();
    assert_eq!(owned.list, AccountList::Library);

    app.providers.reset().await;
    app.mock_steam(json!([{ "appid": 10, "name": "Owned" }]), json!({}))
        .await;
    let report: SyncReport = app.ok(Method::POST, sync, Value::Null).await;
    assert!(report.wishlist_error.is_some());
    assert!(
        app.library()
            .await
            .platform_games
            .iter()
            .any(|game| { game.external_id == "20" && game.list == AccountList::Wishlist })
    );
}

#[tokio::test]
async fn wished_games_keep_only_as_much_of_the_release_date_as_the_store_shows() {
    let app = TestApp::new().await;
    app.mock_steam(
        json!([]),
        json!({ "items": [
            { "appid": 1 }, { "appid": 2 }, { "appid": 3 }, { "appid": 4 }, { "appid": 5 }
        ]}),
    )
    .await;
    // 2027-05-20 and 2026-03-01, in seconds.
    let (may, march) = (1_810_771_200, 1_772_323_200);
    app.mock(
        "GET",
        "/steam_api/IStoreBrowseService/GetItems/v1",
        json!({ "response": { "store_items": [
            { "appid": 1, "name": "Out", "release": { "steam_release_date": march } },
            { "appid": 2, "name": "Quarter", "release": { "steam_release_date": may,
                "is_coming_soon": true, "coming_soon_display": "date_quarter" } },
            { "appid": 3, "name": "Day", "release": { "steam_release_date": may,
                "is_coming_soon": true, "coming_soon_display": "date_full" } },
            { "appid": 4, "name": "Someday", "release": { "steam_release_date": may,
                "is_coming_soon": true, "coming_soon_display": "text_tba" } },
            { "appid": 5, "name": "Unknown" }
        ]}}),
    )
    .await;
    let _: Value = app
        .ok(Method::POST, "/api/platform-games/sync/steam", Value::Null)
        .await;

    Mock::given(method("GET"))
        .and(path("/vndb/user"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "Reader": { "id": "u2" } })))
        .mount(&app.providers)
        .await;
    let entry = |id: &str, released: Value| {
        json!({ "id": id, "vote": null, "added": 1700000000, "started": null, "finished": null,
                "labels": [{ "id": 5 }], "vn": { "title": id, "image": null, "released": released } })
    };
    Mock::given(method("POST"))
        .and(path("/vndb/ulist"))
        .and(body_string_contains("vn.released"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "results": [
            entry("v1", json!("2027-03")),
            entry("v2", json!("2028")),
            entry("v3", json!("TBA")),
            entry("v4", Value::Null),
        ], "more": false })),
        )
        .mount(&app.providers)
        .await;
    let _: Value = app
        .ok(Method::POST, "/api/platform-games/sync/vndb", Value::Null)
        .await;

    let games = app.library().await.platform_games;
    let release = |id: &str| {
        let game = games.iter().find(|game| game.external_id == id).unwrap();
        game.release
            .map(|release| (release.date.map(|date| date.to_string()), release.precision))
    };
    let on = |date: &str, precision| Some((Some(date.to_owned()), precision));
    assert_eq!(release("1"), on("2026-03-01", DatePrecision::Day));
    assert_eq!(release("2"), on("2027-04-01", DatePrecision::Quarter));
    assert_eq!(release("3"), on("2027-05-20", DatePrecision::Day));
    assert_eq!(release("4"), Some((None, DatePrecision::Day)));
    assert_eq!(release("5"), None);
    assert_eq!(release("v1"), on("2027-03-01", DatePrecision::Month));
    assert_eq!(release("v2"), on("2028-01-01", DatePrecision::Year));
    assert_eq!(release("v3"), Some((None, DatePrecision::Day)));
    assert_eq!(release("v4"), None);
}

#[tokio::test]
async fn reads_the_playstation_wishlist_and_keeps_it_when_the_store_fails() {
    let app = TestApp::new().await;
    app.mock_psn().await;
    let sync = "/api/platform-games/sync/playstation";
    // Nothing answers for the store yet.
    let report: SyncReport = app.ok(Method::POST, sync, Value::Null).await;
    assert!(report.wishlist_error.is_some());
    let played = report.total;
    assert!(played > 0, "played games survive a wishlist failure");

    let store = |operation: &str, times: u64, body: Value| {
        Mock::given(method("GET"))
            .and(path("/psn_store/op"))
            .and(query_param("operationName", operation))
            .and(has_header("authorization", "Bearer jwt"))
            .and(has_header("x-psn-store-locale-override", "pt-BR"))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .up_to_n_times(times)
            .mount(&app.providers)
    };
    store(
        "wcaRetrieveWishlist",
        1,
        json!({ "data": { "storeWishlist": [
            { "id": "UP1-PPSA2_00-WANTED" }, { "id": "10001" }
        ]}}),
    )
    .await;
    store(
        "productRetrieveForMedia",
        1,
        json!({ "data": { "productRetrieve": { "name": "Wanted", "media": [
            { "type": "VIDEO", "role": "PREVIEW", "url": "https://image.example/v.mp4" },
            { "type": "IMAGE", "role": "BACKGROUND", "url": "https://image.example/b.png" },
            { "type": "IMAGE", "role": "MASTER", "url": "https://image.example/m.png" }
        ]}}}),
    )
    .await;
    store(
        "conceptRetrieveForMedia",
        1,
        json!({ "data": { "conceptRetrieve": { "name": "Announced", "media": null } } }),
    )
    .await;
    let report: SyncReport = app.ok(Method::POST, sync, Value::Null).await;
    assert_eq!(report.wishlist_error, None);
    assert_eq!(report.total, played + 2);
    let games = app.library().await.platform_games;
    let wanted = games.iter().find(|g| g.name == "Wanted").unwrap();
    assert_eq!(wanted.list, AccountList::Wishlist);
    assert_eq!(
        wanted.image_url.as_deref(),
        Some("https://image.example/m.png")
    );
    assert!(games.iter().any(|g| g.name == "Announced"));

    store(
        "wcaRetrieveWishlist",
        1,
        json!({ "data": { "storeWishlist": null },
                "errors": [{ "message": "Insufficient scope" }] }),
    )
    .await;
    let report: SyncReport = app.ok(Method::POST, sync, Value::Null).await;
    assert!(
        report
            .wishlist_error
            .unwrap()
            .contains("Insufficient scope")
    );
    let games = app.library().await.platform_games;
    assert!(games.iter().any(|g| g.name == "Wanted"), "kept");
}

#[tokio::test]
async fn searches_vndb_and_flags_explicit_covers() {
    let app = TestApp::new().await;
    app.mock(
        "POST",
        "/vndb/vn",
        json!({ "results": [{
            "id": "v97", "title": "Saya no Uta", "alttitle": "沙耶の唄", "released": "2003-12-26",
            "image": { "url": "https://t.vndb.org/cv/1.jpg", "sexual": 0.1, "violence": 1.9 },
            "description": "[b]Text[/b]", "developers": [{ "name": "Nitroplus" }]
        }]}),
    )
    .await;
    let results: Vec<SearchResult> = app
        .ok(Method::GET, "/api/search?provider=vndb&q=saya", Value::Null)
        .await;
    assert_eq!(results[0].external_id, "v97");
    assert_eq!(results[0].summary.as_deref(), Some("Text"));
    assert!(results[0].cover_explicit);
}

#[tokio::test]
async fn finds_artwork_by_title() {
    let app = TestApp::new().await;
    app.mock(
        "GET",
        "/steamgriddb/search/autocomplete/What%3F%20A%2FB",
        json!({ "success": true, "data": [{ "id": 5, "name": "x" }] }),
    )
    .await;
    Mock::given(method("GET"))
        .and(path("/steamgriddb/grids/game/5"))
        .and(query_param("types", "static"))
        .and(has_header("authorization", "Bearer sgdb-key"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "success": true, "data": [
            { "url": "https://cdn.example/a.png", "thumb": "https://cdn.example/a.jpg", "nsfw": false }
        ]})))
        .mount(&app.providers)
        .await;
    let images: Vec<Artwork> = app
        .ok(
            Method::GET,
            "/api/artwork?kind=cover&title=What%3F%20A%2FB",
            Value::Null,
        )
        .await;
    assert_eq!(images.len(), 1);
}

#[tokio::test]
async fn offers_the_games_of_steamgriddb_to_choose_from() {
    let app = TestApp::new().await;
    app.mock(
        "GET",
        "/steamgriddb/search/autocomplete/Ys",
        json!({ "success": true, "data": [
            { "id": 1, "name": "Ys Origin", "release_date": 1166745600 },
            { "id": 2, "name": "Ys I" },
        ]}),
    )
    .await;
    app.mock(
        "GET",
        "/steamgriddb/grids/game/2",
        json!({ "success": true, "data": [
            { "url": "https://cdn.example/a.png", "thumb": "https://cdn.example/a.jpg" }
        ]}),
    )
    .await;
    let games: Vec<ArtworkGame> = app
        .ok(Method::GET, "/api/artwork/games?title=Ys", Value::Null)
        .await;
    assert_eq!(games.len(), 2);
    assert_eq!(games[0].year, Some(2006));
    assert_eq!(games[1].year, None);

    // The game picked wins over the Steam app the catalogue knows.
    let images: Vec<Artwork> = app
        .ok(
            Method::GET,
            "/api/artwork?kind=cover&title=Ys&steam_app_id=9&game=2",
            Value::Null,
        )
        .await;
    assert_eq!(images.len(), 1);

    // A Steam app SteamGridDB does not know is looked up by title. The mock answers 404 to it.
    app.mock(
        "GET",
        "/steamgriddb/grids/game/1",
        json!({ "success": true, "data": [] }),
    )
    .await;
    let images: Vec<Artwork> = app
        .ok(
            Method::GET,
            "/api/artwork?kind=cover&title=Ys&steam_app_id=9",
            Value::Null,
        )
        .await;
    assert!(images.is_empty());
}

#[tokio::test]
async fn finds_banners_on_rawg() {
    let app = TestApp::new().await;
    Mock::given(method("GET"))
        .and(path("/rawg/games"))
        .and(query_param("search", "Hades"))
        .and(query_param("key", "rawg-key"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "count": 1,
            "results": [{ "id": 274755, "name": "Hades", "released": "2020-09-17",
                          "background_image": "https://media.rawg.io/media/games/1f4/bg.jpg" }]
        })))
        .mount(&app.providers)
        .await;
    Mock::given(method("GET"))
        .and(path("/rawg/games/274755"))
        .and(query_param("key", "rawg-key"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "id": 274755,
            "background_image": "https://media.rawg.io/media/games/1f4/bg.jpg",
            "background_image_additional": "https://media.rawg.io/media/screenshots/a/more.jpg"
        })))
        .mount(&app.providers)
        .await;
    Mock::given(method("GET"))
        .and(path("/rawg/games/274755/screenshots"))
        .and(query_param("key", "rawg-key"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "results": [
            // The art of the page again, which is not offered twice.
            { "id": 1, "image": "https://media.rawg.io/media/games/1f4/bg.jpg" },
            { "id": 2, "image": "https://media.rawg.io/media/screenshots/b/shot.jpg" },
            { "id": 3, "image": "https://media.rawg.io/media/screenshots/c/gone.jpg",
              "is_deleted": true }
        ] })),
        )
        .mount(&app.providers)
        .await;

    let games: Vec<ArtworkGame> = app
        .ok(
            Method::GET,
            "/api/artwork/games?source=rawg&title=Hades",
            Value::Null,
        )
        .await;
    assert_eq!((games[0].id, games[0].year), (274755, Some(2020)));
    let images: Vec<Artwork> = app
        .ok(
            Method::GET,
            "/api/artwork?source=rawg&kind=hero&title=x&game=274755",
            Value::Null,
        )
        .await;
    let urls: Vec<&str> = images.iter().map(|image| image.url.as_str()).collect();
    assert_eq!(
        urls,
        [
            "https://media.rawg.io/media/games/1f4/bg.jpg",
            "https://media.rawg.io/media/screenshots/a/more.jpg",
            "https://media.rawg.io/media/screenshots/b/shot.jpg",
        ]
    );
    assert_eq!(
        images[0].thumb_url,
        "https://media.rawg.io/media/resize/640/-/games/1f4/bg.jpg"
    );
    // No box art on RAWG: a cover is asked of SteamGridDB.
    let covers: Vec<Artwork> = app
        .ok(
            Method::GET,
            "/api/artwork?source=rawg&kind=cover&title=x&game=274755",
            Value::Null,
        )
        .await;
    assert!(covers.is_empty());
}

#[tokio::test]
async fn provider_problems_are_reported_without_leaking_credentials() {
    let app = TestApp::with_credentials(Credentials::default()).await;
    let (status, body) = app
        .send(Method::GET, "/api/search?provider=igdb&q=x", Body::empty())
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(String::from_utf8_lossy(&body).contains("IGDB is not configured"));

    let app = TestApp::new().await;
    Mock::given(method("GET"))
        .respond_with(ResponseTemplate::new(200).set_body_string("not json"))
        .mount(&app.providers)
        .await;
    let (status, body) = app
        .send(
            Method::POST,
            "/api/platform-games/sync/steam",
            Body::empty(),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    assert!(!String::from_utf8_lossy(&body).contains("steam-key"));
}

impl TestApp {
    async fn create_game(&self, input: Value) -> Game {
        self.ok(Method::POST, "/api/games", input).await
    }

    async fn find_time_to_beat(&self, id: i64) -> Game {
        let uri = format!("/api/games/{id}/time-to-beat");
        self.ok(Method::POST, &uri, Value::Null).await
    }

    async fn mock_igdb_times(&self, game_id: i64, reply: Value) {
        self.mock(
            "POST",
            "/twitch/token",
            json!({ "access_token": "t", "expires_in": 3600 }),
        )
        .await;
        Mock::given(method("POST"))
            .and(path("/igdb/game_time_to_beats"))
            .and(body_string_contains(format!("where game_id = {game_id};")))
            .respond_with(ResponseTemplate::new(200).set_body_json(reply))
            .mount(&self.providers)
            .await;
    }

    /// The search of HowLongToBeat under `api`, such as `/api/search/site`.
    async fn mock_hltb(&self, api: &str, results: Value) {
        self.mock(
            "GET",
            &format!("/hltb{api}/init"),
            json!({ "token": "hltb-token", "hpKey": "hp-k", "hpVal": "hp-v" }),
        )
        .await;
        Mock::given(method("POST"))
            .and(path(format!("/hltb{api}")))
            .and(has_header("x-auth-token", "hltb-token"))
            .and(has_header("x-hp-key", "hp-k"))
            .and(body_partial_json(
                json!({ "searchTerms": ["Echoes", "of", "Dust"], "hp-k": "hp-v" }),
            ))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": results })))
            .mount(&self.providers)
            .await;
    }
}

fn hltb_game(id: i64, name: &str, year: i64) -> Value {
    json!({ "game_id": id, "game_name": name, "game_alias": "", "release_world": year,
            "comp_main": 36000, "comp_plus": 54000, "comp_100": 0, "comp_all_count": 120 })
}

#[tokio::test]
async fn time_to_beat_comes_from_igdb_and_is_forgotten_with_another_game() {
    let app = TestApp::new().await;
    let game = app
        .create_game(json!({ "title": "Echoes of Dust", "igdb_id": 7 }))
        .await;
    app.mock_igdb_times(
        7,
        json!([{ "hastily": 30000, "normally": 45000, "completely": 0, "count": 12 }]),
    )
    .await;

    let found = app.find_time_to_beat(game.id).await;
    let times = found.time_to_beat.unwrap();
    assert_eq!(times.source, TimeSource::Igdb);
    assert_eq!(
        (times.main, times.extra, times.complete, times.submissions),
        (Some(30000), Some(45000), None, Some(12))
    );
    assert_eq!(found.updated_at, game.updated_at);

    let mut input = serde_json::to_value(&found.data).unwrap();
    input["notes"] = json!("still the same game");
    let uri = format!("/api/games/{}", game.id);
    let kept: Game = app.ok(Method::PUT, &uri, input.clone()).await;
    assert!(kept.time_to_beat.is_some());
    input["igdb_id"] = json!(8);
    let changed: Game = app.ok(Method::PUT, &uri, input).await;
    assert_eq!(changed.time_to_beat, None);
}

#[tokio::test]
async fn time_to_beat_falls_back_to_howlongtobeat() {
    let app = TestApp::new().await;
    let game = app
        .create_game(json!({ "title": "Echoes of Dust", "igdb_id": 7 }))
        .await;
    app.mock_igdb_times(7, json!([])).await;
    app.mock_hltb(
        "/api/search/site",
        json!([
            hltb_game(1, "Echoes of Dust", 2020),
            hltb_game(2, "Echoes of Dust: Prologue", 2019)
        ]),
    )
    .await;

    let times = app.find_time_to_beat(game.id).await.time_to_beat.unwrap();
    assert_eq!(times.source, TimeSource::Howlongtobeat);
    assert_eq!(times.external_id, "1");
    assert_eq!((times.main, times.complete), (Some(36000), None));
}

#[tokio::test]
async fn howlongtobeat_is_followed_when_it_moves_its_api() {
    let app = TestApp::with_credentials(Credentials::default()).await;
    let game = app.create_game(json!({ "title": "Echoes of Dust" })).await;
    Mock::given(method("GET"))
        .and(path("/hltb/"))
        .respond_with(ResponseTemplate::new(200).set_body_string(
            r#"<script src="/_next/static/chunks/main.js"></script>
               <script src="/_next/static/chunks/search.js"></script>"#,
        ))
        .mount(&app.providers)
        .await;
    app.mock_hltb(
        "/api/finder/v2",
        json!([hltb_game(1, "Echoes of Dust", 2020)]),
    )
    .await;
    Mock::given(method("GET"))
        .and(path("/hltb/_next/static/chunks/search.js"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_string("fetch(`/api/finder/v2/init?t=${Date.now()}`)"),
        )
        .mount(&app.providers)
        .await;

    let times = app.find_time_to_beat(game.id).await.time_to_beat.unwrap();
    assert_eq!(times.source, TimeSource::Howlongtobeat);
}

#[tokio::test]
async fn time_to_beat_stays_empty_when_in_doubt() {
    let app = TestApp::with_credentials(Credentials::default()).await;
    let game = app.create_game(json!({ "title": "Echoes of Dust" })).await;
    app.mock_hltb(
        "/api/search/site",
        json!([
            hltb_game(1, "Echoes of Dust", 2020),
            hltb_game(2, "Echoes of Dust", 2024)
        ]),
    )
    .await;
    assert_eq!(app.find_time_to_beat(game.id).await.time_to_beat, None);
}

#[tokio::test]
async fn hidden_account_games_stay_hidden_across_syncs() {
    let app = TestApp::new().await;
    app.mock_steam(
        json!([{ "appid": 10, "name": "Control" }, { "appid": 20, "name": "Demo" }]),
        json!({}),
    )
    .await;
    let sync = "/api/platform-games/sync/steam";
    let _: Value = app.ok(Method::POST, sync, Value::Null).await;

    let hide = |external_id: &str, hidden: bool| json!({ "platform": "steam", "external_id": external_id, "hidden": hidden });
    let hidden: PlatformGame = app
        .ok(Method::PUT, "/api/platform-games/hidden", hide("20", true))
        .await;
    assert!(hidden.hidden);

    let _: Value = app.ok(Method::POST, sync, Value::Null).await;
    let hidden_now = |library: Library| -> Vec<String> {
        library
            .platform_games
            .into_iter()
            .filter(|game| game.hidden)
            .map(|game| game.external_id)
            .collect()
    };
    assert_eq!(hidden_now(app.library().await), ["20"]);

    let shown: PlatformGame = app
        .ok(Method::PUT, "/api/platform-games/hidden", hide("20", false))
        .await;
    assert!(!shown.hidden);
    assert!(hidden_now(app.library().await).is_empty());

    let (status, _) = app
        .send(
            Method::PUT,
            "/api/platform-games/hidden",
            Body::from(hide("99", true).to_string()),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// Chosen in the library, the images outlive the syncs and go with the game into the catalogue.
#[tokio::test]
async fn images_of_an_account_game_survive_syncs_and_enter_the_catalogue() {
    let app = TestApp::new().await;
    app.mock_steam(json!([{ "appid": 10, "name": "Control" }]), json!({}))
        .await;
    let sync = "/api/platform-games/sync/steam";
    let _: Value = app.ok(Method::POST, sync, Value::Null).await;
    let artwork = "/api/platform-games/artwork";
    let give = |id: &str, cover: Option<&str>, hero: Option<&str>| {
        json!({ "platform": "steam", "external_id": id, "cover_url": cover,
                "cover_explicit": cover.is_some(), "hero_url": hero })
    };
    let (cover, hero) = (Some("https://cdn/cover.png"), Some("https://cdn/hero.png"));

    let game: PlatformGame = app.ok(Method::PUT, artwork, give("10", cover, hero)).await;
    assert_eq!((game.cover(), game.cover_explicit()), (cover, true));
    assert!(!game.image_explicit, "what the store says stays");

    let reset: PlatformGame = app.ok(Method::PUT, artwork, give("10", None, None)).await;
    assert!(reset.artwork.is_empty());
    assert_ne!(reset.cover(), cover);

    let _: PlatformGame = app.ok(Method::PUT, artwork, give("10", cover, hero)).await;
    let _: Value = app.ok(Method::POST, sync, Value::Null).await;
    assert_eq!(app.library().await.platform_games[0].cover(), cover);

    let added: Game = app
        .ok(
            Method::POST,
            "/api/platform-games/add",
            json!({ "platform": "steam", "external_id": "10" }),
        )
        .await;
    assert_eq!(added.data.cover_url.as_deref(), cover);
    assert!(added.data.cover_explicit);
    assert_eq!(added.data.hero_url.as_deref(), hero);

    // Changed in the catalogue, they change in the account, which keeps them once the game leaves.
    let uri = format!("/api/games/{}", added.id);
    let other = Some("https://cdn/other.png");
    let mut edited = added.data;
    edited.cover_url = other.map(str::to_owned);
    let _: Game = app.ok(Method::PUT, &uri, json!(edited)).await;
    let (status, _) = app.send(Method::DELETE, &uri, Body::empty()).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let left = app.library().await.platform_games.remove(0);
    assert_eq!((left.game_id, left.cover()), (None, other));

    for (body, expected) in [
        (give("99", cover, None), StatusCode::NOT_FOUND),
        (
            give("10", Some("file:///c:/x"), None),
            StatusCode::UNPROCESSABLE_ENTITY,
        ),
    ] {
        let (status, _) = app
            .send(Method::PUT, artwork, Body::from(body.to_string()))
            .await;
        assert_eq!(status, expected);
    }
}

#[tokio::test]
async fn steam_prices_come_in_reais_and_are_kept_for_a_while() {
    let app = TestApp::new().await;
    Mock::given(method("GET"))
        .and(path("/steam_store/appdetails"))
        .and(query_param("cc", "br"))
        .and(query_param("filters", "price_overview"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "10": { "success": true, "data": { "price_overview": {
                "currency": "BRL", "initial": 19990, "final": 9995, "discount_percent": 50,
                "initial_formatted": "R$ 199,90", "final_formatted": "R$ 99,95" } } },
            "20": { "success": true, "data": [] },
            "30": { "success": false }
        })))
        // A second request would mean the cache did not work.
        .expect(1)
        .mount(&app.providers)
        .await;

    for _ in 0..2 {
        let prices: Vec<StorePrice> = app
            .ok(Method::POST, "/api/prices/steam", json!([10, 20, 30]))
            .await;
        assert_eq!(prices.len(), 1);
        assert_eq!(prices[0].steam_app_id, 10);
        assert_eq!(prices[0].current_formatted, "R$ 99,95");
        assert_eq!(prices[0].discount_percent, 50);
    }
}

#[tokio::test]
async fn steam_prices_survive_a_part_the_store_refuses() {
    let app = TestApp::new().await;
    // The first 100 ids go together, the 101st alone.
    Mock::given(method("GET"))
        .and(path("/steam_store/appdetails"))
        .and(query_param("appids", "101"))
        .respond_with(ResponseTemplate::new(500))
        .with_priority(1)
        .mount(&app.providers)
        .await;
    Mock::given(method("GET"))
        .and(path("/steam_store/appdetails"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "10": { "success": true, "data": { "price_overview": {
                "currency": "BRL", "initial": 19990, "final": 19990, "discount_percent": 0,
                "initial_formatted": "R$ 199,90", "final_formatted": "R$ 199,90" } } }
        })))
        .mount(&app.providers)
        .await;

    let ids: Vec<i64> = (1..=101).collect();
    let prices: Vec<StorePrice> = app.ok(Method::POST, "/api/prices/steam", json!(ids)).await;
    assert_eq!(prices.len(), 1);
    assert_eq!(prices[0].steam_app_id, 10);

    // With every part refused, the failure is the answer.
    let (status, _) = app
        .send(
            Method::POST,
            "/api/prices/steam",
            Body::from(json!([101]).to_string()),
        )
        .await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
}

impl TestApp {
    /// What Steam answers when asked with the family licences.
    async fn mock_family(&self, games: Value) {
        Mock::given(method("GET"))
            .and(path("/steam_api/IPlayerService/GetOwnedGames/v1/"))
            .and(query_param("include_family_licenses", "1"))
            .and(query_param("key", "steam-key"))
            .respond_with(
                ResponseTemplate::new(200).set_body_json(json!({ "response": { "games": games } })),
            )
            .with_priority(1)
            .mount(&self.providers)
            .await;
    }
}

#[tokio::test]
async fn steam_family_games_are_synced_and_kept_when_the_family_fails() {
    let app = TestApp::new().await;
    app.mock_steam(json!([{ "appid": 10, "name": "Control" }]), json!({}))
        .await;
    app.mock_family(json!([
        { "appid": 10, "name": "Control" },
        { "appid": 20, "name": "Resident Evil Requiem", "playtime_forever": 95 }
    ]))
    .await;
    let sync = "/api/platform-games/sync/steam";
    let report: SyncReport = app.ok(Method::POST, sync, Value::Null).await;
    assert_eq!(report.family_error, None);
    let steam = |library: Library| -> Vec<(String, bool, i64)> {
        let mut games: Vec<_> = library
            .platform_games
            .into_iter()
            .map(|game| (game.external_id, game.shared, game.playtime_minutes))
            .collect();
        games.sort();
        games
    };
    let expected = [("10".to_owned(), false, 0), ("20".to_owned(), true, 95)];
    assert_eq!(steam(app.library().await), expected);

    app.providers.reset().await;
    app.mock_steam(json!([{ "appid": 10, "name": "Control" }]), json!({}))
        .await;
    Mock::given(method("GET"))
        .and(path("/steam_api/IPlayerService/GetOwnedGames/v1/"))
        .and(query_param("include_family_licenses", "1"))
        .respond_with(ResponseTemplate::new(500))
        .with_priority(1)
        .mount(&app.providers)
        .await;
    let report: SyncReport = app.ok(Method::POST, sync, Value::Null).await;
    assert!(report.family_error.unwrap().contains("Steam family"));
    assert_eq!(steam(app.library().await), expected);
}

#[tokio::test]
async fn achievements_come_from_steam_and_playstation() {
    let app = TestApp::new().await;
    app.mock_steam(json!([{ "appid": 10, "name": "Astro Bot" }]), json!({}))
        .await;
    app.mock_psn().await;
    for platform in ["steam", "playstation"] {
        let uri = format!("/api/platform-games/sync/{platform}");
        let _: Value = app.ok(Method::POST, &uri, Value::Null).await;
    }
    let game = app.create_game(json!({ "title": "Astro Bot" })).await;
    for (platform, external_id) in [("steam", "10"), ("playstation", "PPSA1")] {
        let link = json!({ "platform": platform, "external_id": external_id,
                           "game_id": game.id, "finished_id": null });
        let _: PlatformGame = app.ok(Method::PUT, "/api/platform-games/link", link).await;
    }

    app.mock(
        "GET",
        "/steam_api/ISteamUserStats/GetSchemaForGame/v2/",
        json!({ "game": { "availableGameStats": { "achievements": [
            { "name": "A1", "displayName": "Primeiro passo", "description": "Comece",
              "icon": "https://cdn/a1.jpg", "icongray": "https://cdn/a1g.jpg", "hidden": 0 },
            { "name": "A2", "displayName": "Segredo", "icon": "https://cdn/a2.jpg",
              "icongray": "https://cdn/a2g.jpg", "hidden": 1 }
        ] } } }),
    )
    .await;
    app.mock(
        "GET",
        "/steam_api/ISteamUserStats/GetPlayerAchievements/v1/",
        json!({ "playerstats": { "success": true, "achievements": [
            { "apiname": "A1", "achieved": 1, "unlocktime": 1700000000 },
            { "apiname": "A2", "achieved": 0, "unlocktime": 0 }
        ] } }),
    )
    .await;
    app.mock(
        "GET",
        "/steam_api/ISteamUserStats/GetGlobalAchievementPercentagesForApp/v2/",
        json!({ "achievementpercentages": { "achievements": [
            { "name": "A1", "percent": "81.5" }, { "name": "A2", "percent": 3.25 }
        ] } }),
    )
    .await;
    Mock::given(method("GET"))
        .and(path(
            "/psn_api/trophy/v1/npCommunicationIds/N1/trophyGroups/all/trophies",
        ))
        .and(query_param("npServiceName", "trophy2"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "trophies": [
            { "trophyId": 0, "trophyHidden": false, "trophyType": "platinum",
              "trophyName": "Platina", "trophyDetail": "Tudo", "trophyIconUrl": "https://psn/0.png" }
        ] })))
        .mount(&app.providers)
        .await;
    Mock::given(method("GET"))
        .and(path(
            "/psn_api/trophy/v1/users/me/npCommunicationIds/N1/trophyGroups/all/trophies",
        ))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "trophies": [
            { "trophyId": 0, "earned": true, "earnedDateTime": "2026-06-20T10:00:00Z",
              "trophyEarnedRate": "12.5" }
        ] })),
        )
        .mount(&app.providers)
        .await;

    let uri = format!("/api/games/{}/achievements", game.id);
    let report: AchievementReport = app.ok(Method::GET, &uri, Value::Null).await;
    assert_eq!(report.errors, Vec::<String>::new());
    let steam = report
        .sets
        .iter()
        .find(|set| set.platform == Platform::Steam)
        .unwrap();
    let first = &steam.achievements[0];
    assert!(first.unlocked && first.unlocked_at.is_some());
    assert_eq!(first.rarity, Some(81.5));
    let secret = &steam.achievements[1];
    assert!(secret.hidden && !secret.unlocked);
    assert_eq!(secret.icon_url.as_deref(), Some("https://cdn/a2g.jpg"));
    let psn = report
        .sets
        .iter()
        .find(|set| set.platform == Platform::Playstation)
        .unwrap();
    assert_eq!(psn.achievements[0].grade, Some(TrophyGrade::Platinum));
    assert!(psn.achievements[0].unlocked);

    // Of one account alone, for a game that is not in the catalogue.
    let uri = "/api/platform-games/achievements?platform=steam&external_id=10";
    let alone: AchievementReport = app.ok(Method::GET, uri, Value::Null).await;
    assert_eq!(alone.sets, vec![steam.clone()]);
}

#[tokio::test]
async fn trophies_are_found_by_title_id_when_the_names_differ() {
    let app = TestApp::new().await;
    app.mock_psn().await;
    // The trophy list carries another name, so the sync cannot pair them.
    Mock::given(method("GET"))
        .and(path("/psn_api/trophy/v1/users/me/trophyTitles"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "trophyTitles": [] })))
        .with_priority(1)
        .mount(&app.providers)
        .await;
    let sync = "/api/platform-games/sync/playstation";
    let _: Value = app.ok(Method::POST, sync, Value::Null).await;
    let game = app.create_game(json!({ "title": "Astro Bot" })).await;
    let link = json!({ "platform": "playstation", "external_id": "PPSA1",
                       "game_id": game.id, "finished_id": null });
    let _: PlatformGame = app.ok(Method::PUT, "/api/platform-games/link", link).await;

    Mock::given(method("GET"))
        .and(path("/psn_api/trophy/v1/users/me/titles/trophyTitles"))
        .and(query_param("npTitleIds", "PPSA1"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "titles": [{
            "npTitleId": "PPSA1",
            "trophyTitles": [{ "npCommunicationId": "N7", "npServiceName": "trophy2" }]
        }] })),
        )
        .mount(&app.providers)
        .await;
    for (prefix, body) in [
        (
            "",
            json!({ "trophies": [{ "trophyId": 3, "trophyType": "gold",
                                     "trophyName": "Ouro", "trophyHidden": false }] }),
        ),
        (
            "users/me/",
            json!({ "trophies": [{ "trophyId": 3, "earned": false }] }),
        ),
    ] {
        Mock::given(method("GET"))
            .and(path(format!(
                "/psn_api/trophy/v1/{prefix}npCommunicationIds/N7/trophyGroups/all/trophies"
            )))
            .and(query_param("npServiceName", "trophy2"))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(&app.providers)
            .await;
    }

    let uri = format!("/api/games/{}/achievements", game.id);
    let report: AchievementReport = app.ok(Method::GET, &uri, Value::Null).await;
    assert_eq!(report.errors, Vec::<String>::new());
    let trophy = &report.sets[0].achievements[0];
    assert_eq!(trophy.grade, Some(TrophyGrade::Gold));
    assert!(!trophy.unlocked);
}

#[tokio::test]
async fn steam_images_follow_the_store_paths() {
    let app = TestApp::new().await;
    app.mock_steam(
        json!([
            { "appid": 10, "name": "PEAK" },
            { "appid": 20, "name": "Old" },
            { "appid": 30, "name": "No Box" },
        ]),
        json!({}),
    )
    .await;
    app.mock(
        "GET",
        "/steam_api/IStoreBrowseService/GetItems/v1",
        json!({ "response": { "store_items": [{ "appid": 10, "assets": {
            "asset_url_format": "steam/apps/10/abc123/${FILENAME}?t=7",
            "header": "header.jpg",
            "library_capsule": "box.jpg",
            "library_capsule_2x": "box_2x.jpg"
        } }, { "appid": 30, "assets": {
            "asset_url_format": "steam/apps/30/${FILENAME}",
            "header": "header.jpg"
        } }] } }),
    )
    .await;
    let _: Value = app
        .ok(Method::POST, "/api/platform-games/sync/steam", Value::Null)
        .await;
    let games: HashMap<String, PlatformGame> = app
        .library()
        .await
        .platform_games
        .into_iter()
        .map(|game| (game.external_id.clone(), game))
        .collect();
    let art = |id: &str| {
        let game = &games[id];
        let file = |url: &str| url.rsplit_once("/steam/apps/").unwrap().1.to_owned();
        (
            file(game.image_url.as_deref().unwrap()),
            file(game.cover().unwrap()),
        )
    };
    let pair = |banner: &str, cover: &str| (banner.to_owned(), cover.to_owned());
    assert_eq!(
        art("10"),
        pair("10/abc123/header.jpg?t=7", "10/abc123/box_2x.jpg?t=7")
    );
    assert_eq!(
        art("20"),
        pair("20/header.jpg", "20/library_600x900_2x.jpg"),
        "the plain addresses, when the store says nothing"
    );
    assert_eq!(
        art("30"),
        pair("30/header.jpg", "30/header.jpg"),
        "the banner, when there is no box art"
    );
}

/// Steam lists the software the user owns among the games. What the store sells as something
/// else is left out; what it no longer lists is kept, as most of it is old games.
#[tokio::test]
async fn steam_sync_leaves_software_out() {
    let app = TestApp::new().await;
    app.mock_steam(
        json!([
            { "appid": 10, "name": "PEAK" },
            { "appid": 431960, "name": "Wallpaper Engine" },
            { "appid": 20, "name": "Delisted" }
        ]),
        json!({}),
    )
    .await;
    app.mock(
        "GET",
        "/steam_api/IStoreBrowseService/GetItems/v1",
        json!({ "response": { "store_items": [
            { "appid": 10, "type": 0 },
            { "appid": 431960, "type": 6 }
        ] } }),
    )
    .await;
    let _: Value = app
        .ok(Method::POST, "/api/platform-games/sync/steam", Value::Null)
        .await;
    let mut names: Vec<String> = app
        .library()
        .await
        .platform_games
        .into_iter()
        .map(|game| game.name)
        .collect();
    names.sort();
    assert_eq!(names, ["Delisted", "PEAK"]);
}

#[tokio::test]
async fn steam_sync_asks_for_free_licences_and_unvetted_apps() {
    let app = TestApp::new().await;
    app.mock_steam(json!([{ "appid": 10, "name": "Control" }]), json!({}))
        .await;
    Mock::given(method("GET"))
        .and(path("/steam_api/IPlayerService/GetOwnedGames/v1/"))
        .and(query_param("include_free_sub", "1"))
        .and(query_param("skip_unvetted_apps", "0"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "response": {
            "games": [{ "appid": 10, "name": "Control" }, { "appid": 30, "name": "Katawa Shoujo" }]
        } })),
        )
        .with_priority(1)
        .mount(&app.providers)
        .await;
    let _: Value = app
        .ok(Method::POST, "/api/platform-games/sync/steam", Value::Null)
        .await;
    let names: Vec<String> = app
        .library()
        .await
        .platform_games
        .into_iter()
        .map(|game| game.name)
        .collect();
    assert!(names.contains(&"Katawa Shoujo".to_owned()));
}

/// Exported, restored into another database and exported again, a catalogue comes back the
/// same: ids, links, playthroughs, hidden account games and times included.
#[tokio::test]
async fn backup_round_trips_through_restore() {
    let app = TestApp::new().await;
    app.seed().await;
    app.mock_psn().await;
    let sync = "/api/platform-games/sync/playstation";
    let _: SyncReport = app.ok(Method::POST, sync, Value::Null).await;
    let library = app.library().await;
    let echoes = library
        .games
        .iter()
        .find(|game| game.data.title == "Echoes of Dust")
        .unwrap()
        .id;
    let playthrough = library
        .finished
        .iter()
        .find(|entry| entry.data.game_id == echoes)
        .unwrap()
        .id;
    let account_game = |name: &str| {
        let found = library.platform_games.iter().find(|game| game.name == name);
        found.unwrap().external_id.clone()
    };
    let (astro, old) = (account_game("ASTRO BOT"), account_game("Old Game"));
    let _: PlatformGame = app
        .ok(
            Method::PUT,
            "/api/platform-games/link",
            json!({ "platform": "playstation", "external_id": astro, "game_id": echoes,
                    "finished_id": playthrough }),
        )
        .await;
    let _: PlatformGame = app
        .ok(
            Method::PUT,
            "/api/platform-games/hidden",
            json!({ "platform": "playstation", "external_id": old, "hidden": true }),
        )
        .await;
    let _: PlatformGame = app
        .ok(
            Method::PUT,
            "/api/platform-games/artwork",
            json!({ "platform": "playstation", "external_id": old,
                    "cover_url": "https://cdn/cover.png", "hero_url": null }),
        )
        .await;

    let souls: Collection = app
        .ok(
            Method::POST,
            "/api/collections",
            json!({ "name": "Soulslike" }),
        )
        .await;
    for game in [echoes, library.games[0].id] {
        let uri = format!("/api/collections/{}/games/{game}", souls.id);
        let _: Collection = app.ok(Method::PUT, &uri, Value::Null).await;
    }

    let other = library.games.iter().find(|game| game.id != echoes).unwrap();
    let queue = [other.id, echoes];
    let _: Vec<i64> = app.ok(Method::PUT, "/api/up-next", json!(queue)).await;
    for (game, digit) in [(echoes, "a"), (other.id, "b"), (echoes, "c")] {
        let uri = format!("/api/games/{game}/gallery");
        let image = json!({ "hash": digit.repeat(64), "format": "png" });
        let image: GalleryImage = app.ok(Method::POST, &uri, image).await;
        let note = format!("/api/gallery/{}", image.id);
        let _: GalleryImage = app.ok(Method::PUT, &note, json!({ "note": digit })).await;
    }

    let mut backup: Backup = app.ok(Method::GET, "/api/backup", Value::Null).await;
    assert_eq!((backup.games.len(), backup.finished.len()), (5, 5));
    assert_eq!(backup.up_next, queue);
    assert_eq!(backup.gallery.len(), 3);
    assert!(backup.gallery.iter().all(|image| !image.note.is_empty()));
    assert_eq!(backup.collections.len(), 1);
    assert_eq!(backup.collections[0].game_ids.len(), 2);
    assert_eq!(backup.hidden_platform_games.len(), 1);
    assert_eq!(backup.account_artwork.len(), 1);
    // What the API cannot set without more mocks.
    backup.games[0].time_to_beat = Some(TimeToBeat {
        source: TimeSource::Igdb,
        external_id: "7".into(),
        main: Some(36_000),
        extra: None,
        complete: Some(90_000),
        submissions: Some(12),
        fetched_at: "2026-05-01T12:00:00Z".parse().unwrap(),
    });
    let old_game = backup
        .platform_games
        .iter_mut()
        .find(|game| game.external_id == old)
        .unwrap();
    old_game.shared = true;
    old_game.unlinked = true;

    let other = TestApp::new().await;
    let leftover = other
        .create_game(json!({ "title": "Leftover", "status": "backlog" }))
        .await;
    let body = serde_json::to_string(&backup).unwrap();
    let (status, _) = other.send(Method::POST, "/api/restore", body.into()).await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    let mut restored: Backup = other.ok(Method::GET, "/api/backup", Value::Null).await;
    restored.created_at = backup.created_at;
    assert_eq!(restored, backup);
    assert!(
        restored
            .games
            .iter()
            .all(|g| g.data.title != leftover.data.title)
    );

    // New rows get ids after the restored ones.
    let max_game = backup.games.iter().map(|game| game.id).max().unwrap();
    let max_entry = backup.finished.iter().map(|entry| entry.id).max().unwrap();
    let game = other.create_game(json!({ "title": "After" })).await;
    assert!(game.id > max_game);
    let entry: FinishedEntry = other
        .ok(Method::POST, "/api/finished", json!({ "game_id": game.id }))
        .await;
    assert!(entry.id > max_entry);
}

#[tokio::test]
async fn collections_are_named_filled_and_emptied_by_hand() {
    let app = TestApp::new().await;
    app.seed().await;
    let games = app.library().await.games;
    let (first, second) = (games[0].id, games[1].id);

    let made: Collection = app
        .ok(
            Method::POST,
            "/api/collections",
            json!({ "name": "  Resident Evil " }),
        )
        .await;
    assert_eq!(made.name, "Resident Evil");
    assert!(made.game_ids.is_empty());
    // One name, one collection, whatever the case.
    let (status, _) = app
        .send(
            Method::POST,
            "/api/collections",
            json!({ "name": "resident evil" }).to_string().into(),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, _) = app
        .send(
            Method::POST,
            "/api/collections",
            json!({ "name": " " }).to_string().into(),
        )
        .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    // Games keep the order they came in, and come in once.
    let games_of = |id: i64| format!("/api/collections/{}/games/{id}", made.id);
    for game in [second, first, second] {
        let _: Collection = app.ok(Method::PUT, &games_of(game), Value::Null).await;
    }
    let (status, _) = app
        .send(Method::PUT, &games_of(999_999), Body::empty())
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let library = app.library().await;
    assert_eq!(library.collections.len(), 1);
    assert_eq!(library.collections[0].game_ids, [second, first]);

    let renamed: Collection = app
        .ok(
            Method::PUT,
            &format!("/api/collections/{}", made.id),
            json!({ "name": "Survival horror" }),
        )
        .await;
    assert_eq!(renamed.game_ids, [second, first]);
    let out: Collection = app.ok(Method::DELETE, &games_of(second), Value::Null).await;
    assert_eq!(out.game_ids, [first]);

    // A game removed from the catalogue leaves its collections.
    let (status, _) = app
        .send(
            Method::DELETE,
            &format!("/api/games/{first}"),
            Body::empty(),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert!(app.library().await.collections[0].game_ids.is_empty());

    // Deleting a collection leaves its games in the catalogue.
    let _: Collection = app.ok(Method::PUT, &games_of(second), Value::Null).await;
    let (status, _) = app
        .send(
            Method::DELETE,
            &format!("/api/collections/{}", made.id),
            Body::empty(),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let library = app.library().await;
    assert!(library.collections.is_empty());
    assert!(library.games.iter().any(|game| game.id == second));
}

#[tokio::test]
async fn the_queue_of_what_to_play_next_keeps_the_order_given() {
    let app = TestApp::new().await;
    app.seed().await;
    let games: Vec<i64> = app.library().await.games.iter().map(|g| g.id).collect();
    let (a, b, c) = (games[0], games[1], games[2]);
    assert!(app.library().await.up_next.is_empty());

    let order: Vec<i64> = app.ok(Method::PUT, "/api/up-next", json!([c, a, b])).await;
    assert_eq!(order, [c, a, b]);
    let order: Vec<i64> = app.ok(Method::PUT, "/api/up-next", json!([a, c])).await;
    assert_eq!(order, [a, c]);
    assert_eq!(app.library().await.up_next, [a, c]);

    for refused in [json!([a, a]), json!([a, 999_999])] {
        let (status, _) = app
            .send(Method::PUT, "/api/up-next", refused.to_string().into())
            .await;
        assert!(status.is_client_error(), "{refused}");
    }
    assert_eq!(app.library().await.up_next, [a, c]);

    // A game removed from the catalogue leaves the queue.
    let (status, _) = app
        .send(Method::DELETE, &format!("/api/games/{a}"), Body::empty())
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(app.library().await.up_next, [c]);
}

#[tokio::test]
async fn the_gallery_names_the_files_of_the_user_in_the_order_they_came() {
    let app = TestApp::new().await;
    app.seed().await;
    let games = app.library().await.games;
    let (first, second) = (games[0].id, games[1].id);
    let app = &app;
    let add = |game: i64, hash: String, format: &str| {
        let body = json!({ "hash": hash, "format": format }).to_string();
        let uri = format!("/api/games/{game}/gallery");
        async move { app.send(Method::POST, &uri, body.into()).await }
    };
    let digest = |digit: &str| digit.repeat(64);
    for (hash, format) in [
        (digest("1"), "png"),
        (digest("f"), "jpg"),
        (digest("1"), "png"),
    ] {
        let (status, _) = add(first, hash, format).await;
        assert_eq!(status, StatusCode::CREATED);
    }
    // The same file in another game is one more image, and the store keeps it once.
    let (status, _) = add(second, digest("1"), "png").await;
    assert_eq!(status, StatusCode::CREATED);

    for (hash, format) in [
        (digest("1"), "bmp"),
        ("1".repeat(63), "png"),
        (digest("F"), "png"),
        ("../../x".into(), "png"),
    ] {
        let (status, _) = add(first, hash.clone(), format).await;
        assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{hash}.{format}");
    }
    let (status, _) = add(999_999, digest("2"), "png").await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let gallery = app.library().await.gallery;
    let of_first: Vec<&GalleryImage> = gallery.iter().filter(|i| i.game_id == first).collect();
    assert_eq!(of_first.len(), 3);
    assert_eq!(of_first[1].file_name(), format!("{}.jpg", digest("f")));

    let uri = format!("/api/gallery/{}", of_first[1].id);
    let noted: GalleryImage = app
        .ok(
            Method::PUT,
            &uri,
            json!({ "note": "  Boss final, sem dano  " }),
        )
        .await;
    assert_eq!(noted.note, "Boss final, sem dano");
    assert_eq!(noted.added_at, of_first[1].added_at);
    let (status, _) = app
        .send(
            Method::PUT,
            "/api/gallery/999999",
            json!({ "note": "x" }).to_string().into(),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let (status, _) = app
        .send(
            Method::DELETE,
            &format!("/api/gallery/{}", of_first[0].id),
            Body::empty(),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, _) = app
        .send(
            Method::DELETE,
            &format!("/api/gallery/{}", of_first[0].id),
            Body::empty(),
        )
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    // Its images leave with a game.
    let (status, _) = app
        .send(
            Method::DELETE,
            &format!("/api/games/{first}"),
            Body::empty(),
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let gallery = app.library().await.gallery;
    assert_eq!(gallery.len(), 1);
    assert_eq!(gallery[0].game_id, second);
}

/// Backups of the app that still read JAST Store and measured sessions restore without them.
#[tokio::test]
async fn restores_an_older_backup_without_what_the_app_no_longer_keeps() {
    let app = TestApp::new().await;
    app.seed().await;
    let backup: Backup = app.ok(Method::GET, "/api/backup", Value::Null).await;
    let game_id = backup.games[0].id;
    let mut older = serde_json::to_value(&backup).unwrap();
    let mut jast = serde_json::to_value(PlatformGame::new(
        Platform::Steam,
        "79".into(),
        "Lighthouse of Glass".into(),
    ))
    .unwrap();
    jast["platform"] = json!("jast");
    jast["game_id"] = json!(game_id);
    jast["is_addition"] = json!(false);
    older["platform_games"].as_array_mut().unwrap().push(jast);
    older["hidden_platform_games"] = json!([
        { "platform": "jast", "external_id": "80", "hidden_at": "2026-11-20T19:00:00Z" }
    ]);
    older["account_artwork"] = json!([
        { "platform": "jast", "external_id": "79", "cover_url": "https://cdn/cover.png" }
    ]);
    older["play_sessions"] = json!([{ "id": 1, "game_id": game_id,
        "started_at": "2026-11-20T19:00:00Z", "ended_at": "2026-11-20T20:10:00Z" }]);

    let other = TestApp::new().await;
    let (status, _) = other
        .send(Method::POST, "/api/restore", older.to_string().into())
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let mut restored: Backup = other.ok(Method::GET, "/api/backup", Value::Null).await;
    restored.created_at = backup.created_at;
    assert_eq!(restored, backup);

    // Any other account it does not know is still a broken backup.
    let mut unknown = serde_json::to_value(&backup).unwrap();
    unknown["hidden_platform_games"] = json!([
        { "platform": "gog", "external_id": "1", "hidden_at": "2026-11-20T19:00:00Z" }
    ]);
    let (status, _) = other
        .send(Method::POST, "/api/restore", unknown.to_string().into())
        .await;
    assert!(status.is_client_error());
}

#[tokio::test]
async fn rejects_a_broken_backup_and_keeps_the_catalogue() {
    let app = TestApp::new().await;
    app.seed().await;
    let backup: Backup = app.ok(Method::GET, "/api/backup", Value::Null).await;

    let mut newer = backup.clone();
    newer.version += 1;
    let mut orphan = backup.clone();
    orphan.finished[0].data.game_id = 999_999;
    let mut wrong_playthrough = backup.clone();
    let mut account = PlatformGame::new(Platform::Steam, "10".into(), "Control".into());
    account.game_id = Some(backup.games[0].id);
    account.finished_id = backup
        .finished
        .iter()
        .find(|entry| entry.data.game_id != backup.games[0].id)
        .map(|entry| entry.id);
    wrong_playthrough.platform_games.push(account);
    let mut empty_title = backup.clone();
    empty_title.games[0].data.title = " ".into();
    let collection = |name: &str, game_ids: Vec<i64>| Collection {
        id: 1,
        name: name.into(),
        game_ids,
        created_at: backup.created_at,
    };
    let mut lost_game = backup.clone();
    lost_game.collections = vec![collection("Exclusivos", vec![999_999])];
    let mut same_names = backup.clone();
    same_names.collections = vec![collection("Exclusivos", vec![]), {
        let mut other = collection("EXCLUSIVOS", vec![]);
        other.id = 2;
        other
    }];

    let mut queued_twice = backup.clone();
    queued_twice.up_next = vec![backup.games[0].id, backup.games[0].id];
    let mut queued_missing = backup.clone();
    queued_missing.up_next = vec![999_999];
    let image = |game_id: i64, hash: String| GalleryImage {
        id: 1,
        game_id,
        hash,
        format: "png".into(),
        added_at: backup.created_at,
        note: String::new(),
    };
    let mut image_without_game = backup.clone();
    image_without_game.gallery = vec![image(999_999, "a".repeat(64))];
    let mut image_without_file = backup.clone();
    image_without_file.gallery = vec![image(backup.games[0].id, "../secrets".into())];

    for broken in [
        newer,
        orphan,
        wrong_playthrough,
        empty_title,
        lost_game,
        same_names,
        queued_twice,
        queued_missing,
        image_without_game,
        image_without_file,
    ] {
        let body = serde_json::to_string(&broken).unwrap();
        let (status, bytes) = app.send(Method::POST, "/api/restore", body.into()).await;
        assert_eq!(
            status,
            StatusCode::UNPROCESSABLE_ENTITY,
            "{}",
            String::from_utf8_lossy(&bytes)
        );
    }
    let (status, _) = app
        .send(Method::POST, "/api/restore", "{\"games\": []}".into())
        .await;
    assert!(status.is_client_error());

    let mut after: Backup = app.ok(Method::GET, "/api/backup", Value::Null).await;
    after.created_at = backup.created_at;
    assert_eq!(after, backup);
}

#[tokio::test]
async fn account_profiles_come_from_steam_and_playstation() {
    let app = TestApp::new().await;
    app.mock_psn().await;
    Mock::given(method("GET"))
        .and(path("/steam_api/ISteamUser/GetPlayerSummaries/v2/"))
        .and(query_param("key", "steam-key"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "response": {
            "players": [{ "personaname": "marcus", "avatarfull": "https://avatars/steam.jpg" }]
        } })),
        )
        .expect(1)
        .mount(&app.providers)
        .await;
    Mock::given(method("GET"))
        .and(path("/psn_account/v1/devices/accounts/me"))
        .and(has_header("authorization", "Bearer jwt"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "accountId": "123456789" })))
        .mount(&app.providers)
        .await;
    app.mock(
        "GET",
        "/psn_api/userProfile/v1/internal/users/123456789/profiles",
        json!({ "onlineId": "marcus_psn", "avatars": [
            { "size": "s", "url": "https://avatars/psn-s.png" },
            { "size": "xl", "url": "https://avatars/psn-xl.png" }
        ] }),
    )
    .await;

    let profiles: Vec<AccountProfile> = app
        .ok(Method::GET, "/api/accounts/profiles", Value::Null)
        .await;
    assert_eq!(
        profiles,
        [
            AccountProfile {
                platform: Platform::Steam,
                name: "marcus".into(),
                avatar_url: Some("https://avatars/steam.jpg".into()),
            },
            AccountProfile {
                platform: Platform::Playstation,
                name: "marcus_psn".into(),
                avatar_url: Some("https://avatars/psn-xl.png".into()),
            },
        ]
    );
    // Kept for a while: Steam is asked once.
    let _: Vec<AccountProfile> = app
        .ok(Method::GET, "/api/accounts/profiles", Value::Null)
        .await;
}

#[tokio::test]
async fn games_taken_off_a_wishlist_stop_being_wished_for() {
    let app = TestApp::new().await;
    let sync = "/api/platform-games/sync/steam";
    // Answers for one sync: what is owned, what is wished for and what the store describes.
    let steam = async |owned: &[i64], wished: &[i64], described: &[i64]| {
        let named = |ids: &[i64]| -> Vec<Value> {
            ids.iter()
                .map(|id| json!({ "appid": id, "name": format!("Game {id}") }))
                .collect()
        };
        app.providers.reset().await;
        app.mock_steam(json!(named(owned)), json!({ "items": named(wished) }))
            .await;
        app.mock(
            "GET",
            "/steam_api/IStoreBrowseService/GetItems/v1",
            json!({ "response": { "store_items": named(described) } }),
        )
        .await;
    };
    // Statuses in the catalogue, then the ids on the wishlist of the account.
    let wishes = async || {
        let library = app.library().await;
        let mut statuses: Vec<_> = library
            .games
            .iter()
            .map(|game| (game.data.title.clone(), game.data.status))
            .collect();
        statuses.sort_by(|a, b| a.0.cmp(&b.0));
        let mut listed: Vec<String> = library
            .platform_games
            .into_iter()
            .filter(|game| game.list == AccountList::Wishlist)
            .map(|game| game.external_id)
            .collect();
        listed.sort();
        let statuses: Vec<_> = statuses.into_iter().map(|(_, status)| status).collect();
        (statuses, listed)
    };
    const WISHED: Option<GameStatus> = Some(GameStatus::Wishlist);

    steam(&[1], &[2, 3, 4, 5], &[2, 3, 4, 5]).await;
    let _: Value = app.ok(Method::POST, sync, Value::Null).await;
    for (id, status) in [(2, "wishlist"), (3, "wishlist"), (4, "backlog")] {
        let _: Game = app
            .ok(
                Method::POST,
                "/api/platform-games/add",
                json!({ "platform": "steam", "external_id": id.to_string(), "status": status }),
            )
            .await;
    }

    // Still wished for, though the store says nothing about 2.
    steam(&[1], &[2, 3, 4, 5], &[3, 4, 5]).await;
    let _: Value = app.ok(Method::POST, sync, Value::Null).await;
    let backlog = Some(GameStatus::Backlog);
    let all = ["2", "3", "4", "5"].map(String::from).to_vec();
    assert_eq!(wishes().await, (vec![WISHED, WISHED, backlog], all.clone()));

    // Nobody asked for this sync, and Steam says the same of a wishlist it does not show.
    steam(&[1], &[], &[]).await;
    sync::all(&app.state).await;
    assert_eq!(wishes().await, (vec![WISHED, WISHED, backlog], all));

    // 2 was bought, 4 and 5 were taken off.
    steam(&[1, 2], &[3], &[3]).await;
    sync::all(&app.state).await;
    assert_eq!(
        wishes().await,
        (vec![None, WISHED, backlog], vec!["3".to_owned()])
    );

    steam(&[1, 2], &[], &[]).await;
    let _: Value = app.ok(Method::POST, sync, Value::Null).await;
    assert_eq!(wishes().await, (vec![None, None, backlog], vec![]));
    assert_eq!(app.library().await.games.len(), 3, "kept in the catalogue");
}

#[tokio::test]
async fn shows_a_steam_game_with_screenshots_and_reviews() {
    let app = TestApp::new().await;
    app.mock(
        "GET",
        "/steam_api/IStoreBrowseService/GetItems/v1",
        json!({ "response": { "store_items": [{
            "appid": 20, "name": "Wanted",
            "basic_info": { "short_description": "Um jogo.",
                "developers": [{ "name": "Studio" }], "publishers": [{ "name": "House" }] },
            "release": { "steam_release_date": 1733443200 },
            "reviews": { "summary_filtered": { "review_count": 431299, "percent_positive": 74,
                "review_score_label": "Bem positivas" } },
            "tags": [{ "tagid": 19, "weight": 5 }, { "tagid": 7, "weight": 2 }],
            "screenshots": {
                "all_ages_screenshots": [
                    { "filename": "steam/apps/20/a/ss_a.jpg?t=1", "ordinal": 1 },
                    { "filename": "steam/apps/20/c/ss_c.jpg?t=1", "ordinal": 3 }
                ],
                "mature_content_screenshots": [
                    { "filename": "steam/apps/20/b/ss_b.jpg?t=1", "ordinal": 2 }
                ]
            }
        }]}}),
    )
    .await;
    app.mock(
        "GET",
        "/steam_api/IStoreService/GetTagList/v1/",
        json!({ "response": { "tags": [{ "tagid": 19, "name": "Ação" }] } }),
    )
    .await;
    let game: Game = app
        .ok(
            Method::POST,
            "/api/games",
            json!({ "title": "Wanted", "steam_app_id": 20 }),
        )
        .await;
    let uri = format!("/api/games/{}/showcase", game.id);
    let showcase: Showcase = app.ok(Method::GET, &uri, Value::Null).await;
    assert_eq!(showcase.summary.as_deref(), Some("Um jogo."));
    assert_eq!(showcase.developers, ["Studio"]);
    assert_eq!(showcase.publishers, ["House"]);
    assert_eq!(showcase.tags, ["Ação"]);
    assert_eq!(showcase.release_date.unwrap().to_string(), "2024-12-06");
    let reviews = showcase.reviews.unwrap();
    assert_eq!(
        (
            reviews.label.as_str(),
            reviews.percent_positive,
            reviews.count
        ),
        ("Bem positivas", 74, 431_299)
    );
    let shots: Vec<(&str, bool)> = showcase
        .screenshots
        .iter()
        .map(|shot| (shot.url.rsplit('/').next().unwrap(), shot.explicit))
        .collect();
    assert_eq!(
        shots,
        [
            ("ss_a.jpg?t=1", false),
            ("ss_b.jpg?t=1", true),
            ("ss_c.jpg?t=1", false)
        ]
    );
    assert!(
        showcase.screenshots[0]
            .thumb_url
            .ends_with("/ss_a.600x338.jpg?t=1")
    );
}

#[tokio::test]
async fn says_the_languages_the_requirements_and_the_content_of_a_steam_game() {
    let app = TestApp::new().await;
    // One reply for the game and for its content, which are asked for apart.
    app.mock(
        "GET",
        "/steam_api/IStoreBrowseService/GetItems/v1",
        json!({ "response": { "store_items": [
            { "appid": 20, "name": "Wanted", "type": 0,
              "supported_languages": [
                { "elanguage": 0, "supported": true, "full_audio": true, "subtitles": true },
                { "elanguage": 22, "supported": true, "full_audio": false, "subtitles": true }
              ] },
            { "appid": 21, "name": "Wanted: Overture", "type": 4,
              "best_purchase_option": { "formatted_final_price": "R$124,95" } },
            { "appid": 22, "name": "Wanted Soundtrack", "type": 11 }
        ]}}),
    )
    .await;
    app.mock(
        "GET",
        "/steam_store/appdetails",
        json!({ "20": { "success": true, "data": {
            "dlc": [21, 22],
            "pc_requirements": {
                "minimum": "<strong>Mínimos:</strong><br><ul><li><strong>SO:</strong> Windows 10</li></ul>",
                "recommended": "<strong>Recomendados:</strong><br><ul><li><strong>Memória:</strong> 16 GB de RAM</li></ul>"
            }
        }}}),
    )
    .await;
    let game: Game = app
        .ok(
            Method::POST,
            "/api/games",
            json!({ "title": "Wanted", "steam_app_id": 20 }),
        )
        .await;
    let uri = format!("/api/games/{}/showcase", game.id);
    let showcase: Showcase = app.ok(Method::GET, &uri, Value::Null).await;
    let brazil = (showcase.languages.iter())
        .find(|language| language.tag == "pt-BR")
        .unwrap();
    assert!(brazil.interface && brazil.subtitles && !brazil.audio);
    let requirements = showcase.requirements.unwrap();
    assert_eq!(requirements.minimum[0].label.as_deref(), Some("SO"));
    assert_eq!(requirements.recommended[0].value, "16 GB de RAM");
    let content: Vec<(i64, &str, Option<&str>)> = showcase
        .dlcs
        .iter()
        .map(|dlc| (dlc.steam_app_id, dlc.name.as_str(), dlc.price.as_deref()))
        .collect();
    assert_eq!(content, [(21, "Wanted: Overture", Some("R$124,95"))]);
}

#[tokio::test]
async fn a_playstation_wish_gets_its_description_from_igdb() {
    let app = TestApp::new().await;
    app.mock_psn().await;
    for (operation, body) in [
        (
            "wcaRetrieveWishlist",
            json!({ "data": { "storeWishlist": [{ "id": "UP1-PPSA2_00-WANTED" }] } }),
        ),
        (
            "productRetrieveForMedia",
            json!({ "data": { "productRetrieve": { "name": "Wanted", "media": [
                { "type": "IMAGE", "role": "MASTER", "url": "https://image.example/m.png" },
                { "type": "IMAGE", "role": "SCREENSHOT", "url": "https://image.example/s.png" }
            ]}}}),
        ),
    ] {
        Mock::given(method("GET"))
            .and(path("/psn_store/op"))
            .and(query_param("operationName", operation))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(&app.providers)
            .await;
    }
    let sync = "/api/platform-games/sync/playstation";
    let _: Value = app.ok(Method::POST, sync, Value::Null).await;
    app.mock(
        "POST",
        "/twitch/token",
        json!({ "access_token": "token", "expires_in": 3600 }),
    )
    .await;
    app.mock(
        "POST",
        "/igdb/games",
        json!([{ "id": 5, "name": "Wanted", "summary": "About",
                 "platforms": [{ "name": "PlayStation 5", "abbreviation": "PS5" }],
                 "involved_companies": [
                     { "company": { "name": "Studio" }, "developer": true },
                     { "company": { "name": "House" }, "publisher": true }
                 ],
                 "screenshots": [{ "image_id": "other" }] }]),
    )
    .await;
    let uri = "/api/platform-games/showcase?platform=playstation&external_id=UP1-PPSA2_00-WANTED";
    let showcase: Showcase = app.ok(Method::GET, uri, Value::Null).await;
    assert_eq!(showcase.summary.as_deref(), Some("About"));
    assert_eq!(showcase.developers, ["Studio"]);
    assert_eq!(showcase.publishers, ["House"]);
    let urls: Vec<&str> = showcase
        .screenshots
        .iter()
        .map(|shot| shot.url.as_str())
        .collect();
    assert_eq!(
        urls,
        ["https://image.example/s.png"],
        "the store comes first"
    );

    let unknown = "/api/platform-games/showcase?platform=steam&external_id=1";
    let (status, _) = app.send(Method::GET, unknown, Body::empty()).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_visual_novel_flags_its_explicit_screenshots() {
    let app = TestApp::new().await;
    app.mock(
        "POST",
        "/vndb/vn",
        json!({ "results": [{
            "id": "v97", "title": "Saya no Uta", "description": "[b]Text[/b]",
            "screenshots": [
                { "url": "https://t.vndb.org/sf/1.jpg", "sexual": 0, "violence": 0.2,
                  "thumbnail": "https://t.vndb.org/sf.t/1.jpg" },
                { "url": "https://t.vndb.org/sf/2.jpg", "sexual": 2, "violence": 0,
                  "thumbnail": "https://t.vndb.org/sf.t/2.jpg" }
            ]
        }]}),
    )
    .await;
    let game: Game = app
        .ok(
            Method::POST,
            "/api/games",
            json!({ "title": "Saya no Uta", "vndb_id": "v97" }),
        )
        .await;
    let uri = format!("/api/games/{}/showcase", game.id);
    let showcase: Showcase = app.ok(Method::GET, &uri, Value::Null).await;
    assert_eq!(showcase.summary.as_deref(), Some("Text"));
    let shots = &showcase.screenshots;
    assert_eq!(shots[0].thumb_url, "https://t.vndb.org/sf.t/1.jpg");
    assert!(!shots[0].explicit && shots[1].explicit);
}

#[tokio::test]
async fn tells_which_friends_own_a_game_and_skips_private_profiles() {
    let app = TestApp::new().await;
    app.mock(
        "GET",
        "/steam_api/ISteamUser/GetFriendList/v1/",
        json!({ "friendslist": { "friends": [
            { "steamid": "1" }, { "steamid": "2" }, { "steamid": "3" }, { "steamid": "4" }
        ] } }),
    )
    .await;
    for (id, reply, status) in [
        (
            "1",
            json!({ "response": { "game_count": 2, "games": [
                { "appid": 10, "playtime_forever": 90 }, { "appid": 30, "playtime_forever": 5 }
            ] } }),
            200,
        ),
        // A profile that hides its games.
        ("2", json!({ "response": {} }), 200),
        (
            "3",
            json!({ "response": { "games": [{ "appid": 10, "playtime_forever": 600 }] } }),
            200,
        ),
        ("4", json!({}), 500),
    ] {
        Mock::given(method("GET"))
            .and(path("/steam_api/IPlayerService/GetOwnedGames/v1/"))
            .and(query_param("steamid", id))
            .respond_with(ResponseTemplate::new(status).set_body_json(reply))
            // Read once, then kept in memory; the one that failed is asked again.
            .expect(if status == 200 { 1 } else { 3 })
            .mount(&app.providers)
            .await;
    }
    Mock::given(method("GET"))
        .and(path("/steam_api/ISteamUser/GetPlayerSummaries/v2/"))
        .and(query_param("steamids", "1,3"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "response": { "players": [
                { "steamid": "1", "personaname": "Ana" },
                { "steamid": "3", "personaname": "Caio", "avatarfull": "https://a/c.jpg" }
            ] } })),
        )
        .mount(&app.providers)
        .await;
    Mock::given(method("GET"))
        .and(path("/steam_api/ISteamUser/GetPlayerSummaries/v2/"))
        .and(query_param("steamids", "1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({ "response": { "players": [{ "steamid": "1", "personaname": "Ana" }] } }),
        ))
        .mount(&app.providers)
        .await;

    let owners: Vec<FriendOwner> = app
        .ok(Method::GET, "/api/steam/apps/10/friends", Value::Null)
        .await;
    let owners: Vec<(&str, i64)> = owners
        .iter()
        .map(|owner| (owner.name.as_str(), owner.playtime_minutes))
        .collect();
    assert_eq!(owners, [("Caio", 600), ("Ana", 90)]);
    let owners: Vec<FriendOwner> = app
        .ok(Method::GET, "/api/steam/apps/30/friends", Value::Null)
        .await;
    assert_eq!(owners.len(), 1);
    let none: Vec<FriendOwner> = app
        .ok(Method::GET, "/api/steam/apps/99/friends", Value::Null)
        .await;
    assert!(none.is_empty());
}

#[tokio::test]
async fn shows_what_the_friends_are_doing() {
    let app = TestApp::new().await;
    app.mock_psn().await;
    app.mock(
        "GET",
        "/steam_api/ISteamUser/GetFriendList/v1/",
        json!({ "friendslist": { "friends": [
            { "steamid": "1" }, { "steamid": "2" }, { "steamid": "3" }
        ] } }),
    )
    .await;
    Mock::given(method("GET"))
        .and(path("/steam_api/ISteamUser/GetPlayerSummaries/v2/"))
        .and(query_param("steamids", "1,2,3"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "response": { "players": [
                { "steamid": "1", "personaname": "Ana", "personastate": 1,
                  "gameextrainfo": "Space Courier", "gameid": "20" },
                { "steamid": "2", "personaname": "Bia", "personastate": 3 },
                { "steamid": "3", "personaname": "Caio", "personastate": 0,
                  "lastlogoff": 1700000000 }
            ] } })),
        )
        .expect(1)
        .mount(&app.providers)
        .await;
    app.mock(
        "GET",
        "/psn_api/userProfile/v1/internal/users/me/friends",
        json!({ "friends": ["10", "11"], "totalItemCount": 2 }),
    )
    .await;
    Mock::given(method("GET"))
        .and(path(
            "/psn_api/userProfile/v2/internal/users/basicPresences",
        ))
        .and(query_param("accountIds", "10,11"))
        .and(has_header("authorization", "Bearer jwt"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "basicPresences": [
                { "accountId": "10", "availability": "unavailable",
                  "primaryPlatformInfo": { "onlineStatus": "offline", "platform": "PS4",
                                           "lastOnlineDate": "2025-04-06T18:36:00.377Z" } },
                { "accountId": "11", "availability": "availableToPlay",
                  "primaryPlatformInfo": { "onlineStatus": "online", "platform": "ps5" },
                  "gameTitleInfoList": [{ "npTitleId": "CUSA1_00", "titleName": "Rust" }] }
            ] })),
        )
        .mount(&app.providers)
        .await;
    for (id, name) in [("10", "davi_psn"), ("11", "eva_psn")] {
        app.mock(
            "GET",
            &format!("/psn_api/userProfile/v1/internal/users/{id}/profiles"),
            json!({ "onlineId": name, "avatars": [] }),
        )
        .await;
    }

    let uri = "/api/accounts/friends";
    let accounts: Vec<AccountFriends> = app.ok(Method::GET, uri, Value::Null).await;
    let [steam, playstation] = &accounts[..] else {
        panic!("two accounts: {accounts:?}");
    };
    assert_eq!((&steam.problem, &playstation.problem), (&None, &None));
    let doing = |account: &AccountFriends| -> Vec<(String, Presence, Option<String>)> {
        let friends = account.friends.iter().cloned();
        friends
            .map(|f| (f.name, f.presence, f.game.map(|game| game.name)))
            .collect()
    };
    assert_eq!(
        doing(steam),
        [
            ("Ana".into(), Presence::Online, Some("Space Courier".into())),
            ("Bia".into(), Presence::Away, None),
            ("Caio".into(), Presence::Offline, None),
        ]
    );
    let game = steam.friends[0].game.as_ref().unwrap();
    assert_eq!(game.steam_app_id, Some(20));
    assert!(steam.friends[2].last_seen.is_some());
    assert_eq!(
        doing(playstation),
        [
            ("eva_psn".into(), Presence::Online, Some("Rust".into())),
            ("davi_psn".into(), Presence::Offline, None),
        ]
    );
    assert_eq!(playstation.friends[0].system.as_deref(), Some("PS5"));

    // Kept for a while: Steam is asked once.
    let again: Vec<AccountFriends> = app.ok(Method::GET, uri, Value::Null).await;
    assert_eq!(again, accounts);
}

#[tokio::test]
async fn tells_which_playstation_friends_played_a_game() {
    let app = TestApp::new().await;
    app.mock_psn().await;
    app.mock(
        "GET",
        "/psn_api/userProfile/v1/internal/users/me/friends",
        json!({ "friends": ["10", "11", "12"], "totalItemCount": 3 }),
    )
    .await;
    // 10 got far, 11 never played it, and 12 does not show its trophies.
    for (id, reply) in [
        (
            "10",
            json!({ "titles": [{ "npTitleId": "PPSA1_00",
            "trophyTitles": [{ "npCommunicationId": "NPWR1_00", "progress": 64 }] }] }),
        ),
        (
            "11",
            json!({ "titles": [{ "npTitleId": "PPSA1_00", "trophyTitles": [] }] }),
        ),
    ] {
        Mock::given(method("GET"))
            .and(path(format!(
                "/psn_api/trophy/v1/users/{id}/titles/trophyTitles"
            )))
            .and(query_param("npTitleIds", "PPSA1_00"))
            .respond_with(ResponseTemplate::new(200).set_body_json(reply))
            .expect(1)
            .mount(&app.providers)
            .await;
    }
    Mock::given(method("GET"))
        .and(path("/psn_api/trophy/v1/users/12/titles/trophyTitles"))
        .respond_with(ResponseTemplate::new(403))
        .mount(&app.providers)
        .await;
    app.mock(
        "GET",
        "/psn_api/userProfile/v1/internal/users/10/profiles",
        json!({ "onlineId": "davi_psn", "avatars": [] }),
    )
    .await;

    let uri = "/api/playstation/titles/PPSA1_00/friends";
    let friends: Vec<FriendOwner> = app.ok(Method::GET, uri, Value::Null).await;
    let found: Vec<(&str, Platform, Option<u8>)> = friends
        .iter()
        .map(|friend| {
            (
                friend.name.as_str(),
                friend.platform,
                friend.trophy_progress,
            )
        })
        .collect();
    assert_eq!(found, [("davi_psn", Platform::Playstation, Some(64))]);

    // Kept for a while: each friend is asked once.
    let again: Vec<FriendOwner> = app.ok(Method::GET, uri, Value::Null).await;
    assert_eq!(again, friends);
}

#[tokio::test]
async fn asks_playstation_about_a_limited_number_of_friends() {
    let app = TestApp::new().await;
    app.mock_psn().await;
    let ids: Vec<String> = (1000..1160).map(|id| id.to_string()).collect();
    app.mock(
        "GET",
        "/psn_api/userProfile/v1/internal/users/me/friends",
        json!({ "friends": ids, "totalItemCount": ids.len() }),
    )
    .await;
    Mock::given(method("GET"))
        .and(wiremock::matchers::path_regex(
            "^/psn_api/trophy/v1/users/1[0-9]{3}/titles/trophyTitles$",
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "titles": [] })))
        .expect(150)
        .mount(&app.providers)
        .await;

    // Sony blocks who asks too much: the second game finds no room left.
    for title in ["PPSA1_00", "PPSA2_00"] {
        let uri = format!("/api/playstation/titles/{title}/friends");
        let friends: Vec<FriendOwner> = app.ok(Method::GET, &uri, Value::Null).await;
        assert!(friends.is_empty());
    }
}

#[tokio::test]
async fn says_why_the_friends_of_an_account_are_missing() {
    let app = TestApp::new().await;
    Mock::given(method("GET"))
        .and(path("/steam_api/ISteamUser/GetFriendList/v1/"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&app.providers)
        .await;
    Mock::given(method("GET"))
        .and(path("/psn_auth/authorize"))
        .respond_with(ResponseTemplate::new(302).insert_header(
            "location",
            "com.scee.psxandroid.scecompcall://redirect/?error=login_required",
        ))
        .mount(&app.providers)
        .await;
    let accounts: Vec<AccountFriends> = app
        .ok(Method::GET, "/api/accounts/friends", Value::Null)
        .await;
    let problems: Vec<_> = accounts.into_iter().map(|a| a.problem).collect();
    assert_eq!(
        problems,
        [
            Some(FriendsProblem::PrivateList),
            Some(FriendsProblem::Expired)
        ]
    );
}

const KNIGHT: &str = "A knight explores a ruined kingdom.";
const CAVALEIRO: &str = "Um cavaleiro explora um reino em ruínas.";

#[tokio::test]
async fn translates_a_text_once_and_only_when_asked() {
    let app = TestApp::new().await;
    Mock::given(method("POST"))
        .and(path("/deepl/v2/translate"))
        .and(has_header("Authorization", "DeepL-Auth-Key deepl-key:fx"))
        .and(body_partial_json(
            json!({ "text": [KNIGHT], "target_lang": "PT-BR" }),
        ))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "translations": [{ "detected_source_language": "EN", "text": CAVALEIRO }]
        })))
        .expect(1)
        .mount(&app.providers)
        .await;
    let uri = "/api/translations";
    let cached_only = json!({ "text": KNIGHT, "cached_only": true });

    let before: Option<Translation> = app.ok(Method::POST, uri, cached_only.clone()).await;
    assert_eq!(before, None, "nothing goes to DeepL until the user asks");

    let asked = json!({ "text": format!("  {KNIGHT}\n") });
    for body in [asked.clone(), asked, cached_only] {
        let translated: Option<Translation> = app.ok(Method::POST, uri, body).await;
        assert_eq!(
            translated.map(|found| found.text).as_deref(),
            Some(CAVALEIRO)
        );
    }
}

#[tokio::test]
async fn keeps_nothing_when_the_translation_fails() {
    let app = TestApp::new().await;
    Mock::given(method("POST"))
        .and(path("/deepl/v2/translate"))
        .respond_with(ResponseTemplate::new(456))
        .mount(&app.providers)
        .await;
    let uri = "/api/translations";
    let body = json!({ "text": KNIGHT }).to_string();
    let (status, reply) = app.send(Method::POST, uri, body.into()).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    let reply = String::from_utf8_lossy(&reply);
    assert!(reply.contains("quota"), "{reply}");
    assert!(!reply.contains("deepl-key"), "{reply}");

    let cached_only = json!({ "text": KNIGHT, "cached_only": true });
    let kept: Option<Translation> = app.ok(Method::POST, uri, cached_only).await;
    assert_eq!(kept, None);

    let app = TestApp::with_credentials(Credentials::default()).await;
    let body = json!({ "text": KNIGHT }).to_string();
    let (status, reply) = app.send(Method::POST, uri, body.into()).await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(String::from_utf8_lossy(&reply).contains("DeepL is not configured"));
}

#[tokio::test]
async fn draws_the_page_with_the_art_of_steam_and_steamgriddb() {
    let app = TestApp::new().await;
    // Its own banner, and no logo.
    app.mock(
        "GET",
        "/steam_api/IStoreBrowseService/GetItems/v1",
        json!({ "response": { "store_items": [{
            "appid": 10, "name": "Control", "type": 0,
            "assets": {
                "asset_url_format": "steam/apps/10/${FILENAME}?t=1",
                "library_hero": "library_hero.jpg"
            }
        }]}}),
    )
    .await;
    Mock::given(method("GET"))
        .and(path("/steamgriddb/logos/steam/10"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": [
            { "url": "https://cdn/nsfw.png", "thumb": "https://cdn/t.png", "nsfw": true },
            { "url": "https://cdn/logo.png", "thumb": "https://cdn/t.png" }
        ]})))
        // Remembered from then on.
        .expect(1)
        .mount(&app.providers)
        .await;
    app.mock(
        "GET",
        "/steamgriddb/heroes/steam/10",
        json!({ "data": [{ "url": "https://cdn/hero.png", "thumb": "https://cdn/t.png" }] }),
    )
    .await;
    for _ in 0..2 {
        let uri = "/api/page-art?title=Control&steam_app_id=10";
        let art: PageArt = app.ok(Method::GET, uri, Value::Null).await;
        assert_eq!(art.logo_url.as_deref(), Some("https://cdn/logo.png"));
        let hero = art.hero_url.unwrap();
        assert!(
            hero.ends_with("steam/apps/10/library_hero.jpg?t=1"),
            "{hero}"
        );
    }
}

#[tokio::test]
async fn takes_the_logo_steam_has() {
    let app = TestApp::new().await;
    app.mock(
        "GET",
        "/steam_api/IStoreBrowseService/GetItems/v1",
        json!({ "response": { "store_items": [{
            "appid": 10, "name": "Control", "type": 0,
            "assets": {
                "asset_url_format": "steam/apps/10/${FILENAME}?t=1",
                "library_hero": "library_hero.jpg"
            }
        }]}}),
    )
    .await;
    app.mock("HEAD", "/steam_files/steam/apps/10/logo.png", Value::Null)
        .await;
    let uri = "/api/page-art?title=Control&steam_app_id=10";
    let art: PageArt = app.ok(Method::GET, uri, Value::Null).await;
    let logo = art.logo_url.unwrap();
    assert!(logo.starts_with("https://") && logo.ends_with("steam/apps/10/logo.png"));
}

#[tokio::test]
async fn keeps_where_the_logo_was_put() {
    let app = TestApp::new().await;
    let placed = |size: u8| {
        json!({ "title": "Control", "logo_url": "https://cdn/logo.png",
            "logo_place": { "position": "top_right", "size": size } })
    };
    let game: Game = app.ok(Method::POST, "/api/games", placed(140)).await;
    let place = LogoPlace {
        position: LogoPosition::TopRight,
        size: 140,
    };
    assert_eq!(game.data.logo_place, Some(place));
    let uri = format!("/api/games/{}", game.id);
    let game: Game = app.ok(Method::PUT, &uri, placed(60)).await;
    assert_eq!(game.data.logo_place.map(|place| place.size), Some(60));
    // A size the page could not draw.
    let body = Body::from(placed(20).to_string());
    let (status, _) = app.send(Method::PUT, &uri, body).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let backup: Value = app.ok(Method::GET, "/api/backup", Value::Null).await;
    let (status, _) = app
        .send(Method::POST, "/api/restore", Body::from(backup.to_string()))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(app.library().await.games[0].data, game.data);
}

/// A release on VNDB whose box has these sides.
fn boxed(id: u32, sides: &[&str]) -> Value {
    let images: Vec<_> = (sides.iter())
        .map(|side| {
            json!({ "type": side, "url": format!("https://vndb/{id}-{side}.jpg"),
                "thumbnail": format!("https://vndb/t/{id}-{side}.jpg"), "dims": [567, 800],
                "sexual": 0, "violence": 0, "photo": false })
        })
        .collect();
    json!({ "id": format!("r{id}"), "vns": [{ "id": "v97" }], "images": images })
}

#[tokio::test]
async fn offers_the_boxes_of_a_novel_the_most_complete_first() {
    let app = TestApp::new().await;
    let game: Game = app
        .ok(
            Method::POST,
            "/api/games",
            json!({ "title": "Narcissu", "vndb_id": "v97" }),
        )
        .await;
    let mut explicit = boxed(3, &["pkgfront", "pkgside", "pkgback"]);
    explicit["images"][2]["sexual"] = json!(2);
    Mock::given(method("POST"))
        .and(path("/vndb/release"))
        .and(body_partial_json(
            json!({ "filters": ["vn", "=", ["id", "=", "v97"]] }),
        ))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "results": [
                boxed(1, &["pkgfront", "pkgback", "pkgmed", "dig"]),
                // One without a back is no box to turn around.
                boxed(2, &["pkgfront", "pkgside"]),
                explicit,
                boxed(4, &["pkgcontent", "pkgfront", "pkgside", "pkgback"]),
                boxed(5, &["pkgfront", "pkgside", "pkgback"]),
            ]})),
        )
        // Remembered from then on.
        .expect(1)
        .mount(&app.providers)
        .await;
    let previews: HashMap<i64, BoxArt> =
        app.ok(Method::GET, "/api/box-previews", Value::Null).await;
    assert!(previews.is_empty());
    let uri = format!("/api/games/{}/boxes?novel=v97", game.id);
    for _ in 0..2 {
        let boxes: Vec<BoxArt> = app.ok(Method::GET, &uri, Value::Null).await;
        let fronts: Vec<_> = boxes.iter().map(|art| art.front.url.as_str()).collect();
        let expected = [4, 5, 3, 1].map(|id| format!("https://vndb/{id}-pkgfront.jpg"));
        assert_eq!(fronts, expected);
        let back = boxes[0].back.as_ref().map(|side| side.url.as_str());
        assert_eq!(back, Some("https://vndb/4-pkgback.jpg"));
        let spine = boxes[0].spine.as_ref().map(|side| side.url.as_str());
        assert_eq!(spine, Some("https://vndb/4-pkgside.jpg"));
        assert!(boxes[2].back.as_ref().unwrap().explicit && boxes[3].spine.is_none());
        let cached: HashMap<i64, BoxArt> =
            app.ok(Method::GET, "/api/box-previews", Value::Null).await;
        assert_eq!(cached.get(&game.id), boxes.first());
    }
}

/// The file LaunchBox publishes, with these games, each with the front and the back of its box and
/// the disc that came in it.
fn metadata(games: &[(u32, &str, &str, u32)]) -> Vec<u8> {
    let mut entries = String::new();
    for (id, name, system, year) in games {
        entries += &format!(
            "<Game><Name>{name}</Name><ReleaseDate>{year}-01-31</ReleaseDate>\
             <DatabaseID>{id}</DatabaseID><Platform>{system}</Platform></Game>"
        );
    }
    for (id, ..) in games {
        for side in ["Front", "Back"] {
            entries += &format!(
                "<GameImage><DatabaseID>{id}</DatabaseID><FileName>{id}-{side}.jpg</FileName>\
                 <Type>Box - {side}</Type><Region>Europe</Region></GameImage>"
            );
        }
        entries += &format!(
            "<GameImage><DatabaseID>{id}</DatabaseID><FileName>{id}-Disc.png</FileName>\
             <Type>Disc</Type><Region>Europe</Region></GameImage>"
        );
    }
    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    archive
        .start_file("Metadata.xml", SimpleFileOptions::default())
        .unwrap();
    write!(archive, "<LaunchBox>{entries}</LaunchBox>").unwrap();
    archive.finish().unwrap().into_inner()
}

#[tokio::test]
async fn counts_the_zip_with_and_without_a_length() {
    for chunked in [false, true] {
        let app = TestApp::new().await;
        let file = metadata(&[(1, "Control", "Windows", 2019)]);
        let size = file.len() as u64;
        let mut reply = ResponseTemplate::new(200).set_body_bytes(file);
        if chunked {
            reply = reply.insert_header("Transfer-Encoding", "chunked");
        }
        Mock::given(path("/launchbox/Metadata.zip"))
            .respond_with(reply)
            .mount(&app.providers)
            .await;
        // Watch may coalesce the last byte and the start of parsing in the same poll.
        let mut phases = Vec::new();
        app.state
            .integrations()
            .boxed_games(|phase| phases.push(phase))
            .await
            .unwrap();
        assert_eq!(phases.pop(), Some(BoxPhase::Reading));
        let total = (!chunked).then_some(size);
        assert_eq!(
            phases.pop(),
            Some(BoxPhase::Downloading {
                received: size,
                total
            })
        );
        assert_eq!(
            phases[0],
            BoxPhase::Downloading {
                received: 0,
                total: None
            }
        );
        assert!(
            phases
                .iter()
                .all(|phase| matches!(phase, BoxPhase::Downloading { .. }))
        );
    }
}

#[tokio::test]
async fn box_downloads_wait_for_opt_in_and_reuse_a_fresh_index() {
    use std::time::Duration;
    use tokio::time::timeout;
    let app = TestApp::with_credentials(Credentials::default()).await;
    Mock::given(path("/launchbox/Metadata.zip"))
        .respond_with(
            ResponseTemplate::new(200).set_body_bytes(metadata(&[(1, "Control", "Windows", 2019)])),
        )
        .expect(1)
        .mount(&app.providers)
        .await;
    let mut read = app.backend.boxes_read();
    let task = tokio::spawn(app.backend.clone().run_syncs());
    assert!(
        timeout(Duration::from_millis(100), read.changed())
            .await
            .is_err()
    );
    assert!(app.providers.received_requests().await.unwrap().is_empty());
    let limit = Duration::from_secs(5);
    for _ in 0..2 {
        app.backend.enable_boxes(true);
        let ready = timeout(limit, read.wait_for(|i| i.phase == BoxPhase::Ready))
            .await
            .unwrap()
            .unwrap()
            .clone();
        assert!(ready.last_read.is_some());
        app.backend.enable_boxes(false);
        timeout(limit, read.wait_for(|i| i.phase == BoxPhase::Idle))
            .await
            .unwrap()
            .unwrap();
        assert_eq!(
            app.state.db.launchbox_read_at().await.unwrap(),
            ready.last_read
        );
    }
    task.abort();
}

#[tokio::test]
async fn turning_boxes_off_cancels_the_download_in_progress() {
    use std::time::Duration;
    use tokio::time::timeout;
    let app = TestApp::with_credentials(Credentials::default()).await;
    Mock::given(path("/launchbox/Metadata.zip"))
        .respond_with(ResponseTemplate::new(200).set_delay(Duration::from_secs(30)))
        .mount(&app.providers)
        .await;
    let mut read = app.backend.boxes_read();
    app.backend.enable_boxes(true);
    let task = tokio::spawn(app.backend.clone().run_syncs());
    let limit = Duration::from_secs(5);
    timeout(
        limit,
        read.wait_for(|i| matches!(i.phase, BoxPhase::Downloading { .. })),
    )
    .await
    .unwrap()
    .unwrap();
    app.backend.enable_boxes(false);
    timeout(limit, read.wait_for(|i| i.phase == BoxPhase::Idle))
        .await
        .unwrap()
        .unwrap();
    assert!(app.state.db.launchbox_read_at().await.unwrap().is_none());
    task.abort();
}

#[tokio::test]
async fn reports_the_read_in_order_and_only_finishes_after_commit() {
    let app = TestApp::new().await;
    let file = metadata(&[(1, "Control", "Windows", 2019)]);
    Mock::given(path("/launchbox/Metadata.zip"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(file))
        .mount(&app.providers)
        .await;
    let mut read = app.backend.boxes_read();
    assert_eq!(read.borrow().phase, BoxPhase::Idle);
    let mut phases = Vec::new();
    let watch = async {
        loop {
            read.changed().await.unwrap();
            let phase = read.borrow_and_update().phase.clone();
            if !matches!(phase, BoxPhase::Downloading { .. }) || phases.is_empty() {
                phases.push(phase);
            }
            if matches!(
                phases.last(),
                Some(BoxPhase::Ready | BoxPhase::Failed { .. })
            ) {
                break;
            }
        }
    };
    let ((), result) = tokio::join!(biased; watch, sync::boxes(&app.state));
    assert_eq!(result.unwrap(), Some(1));
    assert!(
        matches!(
            phases.as_slice(),
            [
                BoxPhase::Downloading { .. },
                BoxPhase::Reading,
                BoxPhase::Writing,
                BoxPhase::Ready
            ]
        ),
        "{phases:?}"
    );
}

#[tokio::test]
async fn reports_a_failed_box_index_without_marking_it_read() {
    for status in [503, 200] {
        let app = TestApp::new().await;
        Mock::given(path("/launchbox/Metadata.zip"))
            .respond_with(ResponseTemplate::new(status).set_body_string("not a zip"))
            .mount(&app.providers)
            .await;
        let error = sync::boxes(&app.state).await.unwrap_err();
        let index = app.backend.boxes_read().borrow().clone();
        let during = if status == 503 {
            sync::BoxStep::Downloading
        } else {
            sync::BoxStep::Reading
        };
        assert_eq!(
            index.phase,
            BoxPhase::Failed {
                during,
                error: error.to_string()
            }
        );
        assert_eq!(index.last_read, None);
        assert_eq!(app.state.db.launchbox_read_at().await.unwrap(), None);
    }
}

#[tokio::test]
async fn finds_the_box_of_a_game_by_its_title() {
    let app = TestApp::new().await;
    let file = metadata(&[
        (1, "Threshold", "Windows", 1981),
        (2, "Control", "Sony Playstation 4", 2019),
        (3, "Control", "Windows", 2019),
        (4, "God of War", "Sony Playstation 4", 2018),
        (5, "God of War", "Sony Playstation 2", 2005),
    ]);
    Mock::given(method("GET"))
        .and(path("/launchbox/Metadata.zip"))
        .respond_with(ResponseTemplate::new(200).set_body_bytes(file))
        // Good for a month.
        .expect(1)
        .mount(&app.providers)
        .await;
    let state = &app.state;
    let mut read = app.backend.boxes_read();
    assert_eq!(sync::boxes(state).await.unwrap(), Some(5));
    // Who waits for them hears of it, once.
    assert!(read.has_changed().unwrap());
    let index = read.borrow_and_update().clone();
    assert_eq!(index.phase, BoxPhase::Ready);
    assert!(index.last_read.is_some());
    assert_eq!(index.last_read, state.db.launchbox_read_at().await.unwrap());
    assert_eq!(sync::boxes(state).await.unwrap(), None);
    assert!(!read.has_changed().unwrap());

    for (title, system, released, expected) in [
        ("Control", "PC", "2019-08-27", vec![3, 2]),
        ("Control", "PS4", "2019-08-27", vec![2, 3]),
        ("God of War (2018)", "PC", "2018-04-20", vec![4]),
        // Of its own system, whenever it says it came out.
        ("God of War", "PS2", "2005-03-22", vec![5]),
        // Another game, forty years older.
        ("Threshold", "PC", "2024-11-19", vec![]),
        ("Hades", "PC", "2020-09-17", vec![]),
        ("Control | Control", "PS4", "2019-08-27", vec![2, 3]),
    ] {
        let game = json!({ "title": title, "platform": system, "release_date": released });
        let game: Game = app.ok(Method::POST, "/api/games", game).await;
        let previews: HashMap<i64, BoxArt> =
            app.ok(Method::GET, "/api/box-previews", Value::Null).await;
        let uri = format!("/api/games/{}/boxes", game.id);
        let boxes: Vec<BoxArt> = app.ok(Method::GET, &uri, Value::Null).await;
        assert_eq!(previews.get(&game.id), boxes.first(), "{title} {system}");
        let discs: Vec<_> = (boxes.iter())
            .map(|art| art.disc.as_ref().map(|disc| disc.url.clone()))
            .collect();
        let fronts: Vec<_> = boxes.into_iter().map(|art| art.front.url).collect();
        let image = |id: &u32, side: &str| format!("https://images.launchbox-app.com/{id}-{side}");
        let expected_fronts: Vec<_> = expected.iter().map(|id| image(id, "Front.jpg")).collect();
        assert_eq!(fronts, expected_fronts, "{title} {system}");
        let expected_discs: Vec<_> = expected
            .iter()
            .map(|id| Some(image(id, "Disc.png")))
            .collect();
        assert_eq!(discs, expected_discs, "{title} {system}");
    }
}

#[tokio::test]
async fn keeps_the_box_the_user_chose() {
    let app = TestApp::new().await;
    let with = |back: &str| {
        json!({ "title": "Control", "box_art": {
            "front": { "url": "https://cdn/front.jpg" },
            "back": { "url": back, "explicit": true },
            "system": "PS4",
        }})
    };
    let game: Game = app
        .ok(Method::POST, "/api/games", with("https://cdn/a.jpg"))
        .await;
    let uri = format!("/api/games/{}", game.id);
    let game: Game = app.ok(Method::PUT, &uri, with("https://cdn/b.jpg")).await;
    let art = game.data.box_art.clone().unwrap();
    let back = art.back.unwrap();
    assert!(back.explicit && back.url == "https://cdn/b.jpg");
    assert!(art.spine.is_none());
    let body = Body::from(with("http://cdn/b.jpg").to_string());
    let (status, _) = app.send(Method::PUT, &uri, body).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);

    let backup: Value = app.ok(Method::GET, "/api/backup", Value::Null).await;
    let (status, _) = app
        .send(Method::POST, "/api/restore", Body::from(backup.to_string()))
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(app.library().await.games[0].data, game.data);
}

#[tokio::test]
async fn lists_what_a_steam_game_announced() {
    let app = TestApp::new().await;
    app.mock(
        "GET",
        "/steam_site/events/ajaxgetpartnereventspageable/",
        json!({ "events": [
            { "gid": "1", "clan_steamid": "103582791471145455", "event_name": "Hotfix",
              "event_type": 12, "rtime32_start_time": 100, "jsondata": "",
              "announcement_body": { "headline": "Hotfix 2", "body": "", "posttime": 100 } },
            { "gid": "2", "clan_steamid": "103582791471145455", "event_name": "Update",
              "event_type": 13, "rtime32_start_time": 200,
              "jsondata": "{\"localized_capsule_image\":[\"abc.jpg\",null]}",
              "announcement_body": { "headline": "", "body": "[p]New [b]map[/b][/p]", "posttime": 0 } }
        ]}),
    )
    .await;
    let news: Vec<NewsItem> = app
        .ok(Method::GET, "/api/steam/apps/10/news", Value::Null)
        .await;
    assert_eq!(news[0].title, "Update");
    assert_eq!(news[0].kind, NewsKind::Update);
    assert_eq!(news[0].summary.as_deref(), Some("New map"));
    let image = news[0].image_url.as_deref().unwrap();
    assert!(
        image.ends_with("/images/41624047/abc_400x225.jpg"),
        "{image}"
    );
    assert!(news[0].url.ends_with("/news/app/10/view/2"));
    assert_eq!(news[1].title, "Hotfix 2");
    assert_eq!(news[1].image_url, None);
}

#[tokio::test]
async fn clears_only_what_was_written() {
    let app = TestApp::new().await;
    let game = json!({ "title": "God of War", "platform": "PS2", "notes": "Comprar" });
    let game: Game = app.ok(Method::POST, "/api/games", game).await;
    let entry = json!({
        "game_id": game.id, "platform": "PS2", "played_on": " PC ", "notes": "Bom", "rating": 9,
    });
    let entry: FinishedEntry = app.ok(Method::POST, "/api/finished", entry).await;
    assert_eq!(entry.data.played_on.as_deref(), Some("PC"));

    let clear = async |uri| {
        let (status, _) = app.send(Method::DELETE, uri, Body::empty()).await;
        assert_eq!(status, StatusCode::NO_CONTENT);
        app.library().await
    };
    let library = clear("/api/finished/notes").await;
    let mut expected = entry.data.clone();
    expected.notes.clear();
    assert_eq!(library.finished[0].data, expected);
    assert_eq!(library.games[0].data.notes, "Comprar");
    let library = clear("/api/games/notes").await;
    assert_eq!(library.games[0].data.notes, "");
    assert_eq!(library.finished[0].data, expected);

    let backup: Value = app.ok(Method::GET, "/api/backup", Value::Null).await;
    let body = Body::from(backup.to_string());
    let (status, _) = app.send(Method::POST, "/api/restore", body).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(app.library().await.finished[0].data, expected);
}

#[tokio::test]
async fn gametdb_uses_the_right_platform_and_only_after_opt_in() {
    let app = TestApp::with_credentials(Credentials::default()).await;
    let game: Game = app
        .ok(
            Method::POST,
            "/api/games",
            json!({"title":"Super Mario Sunshine","platform":"GC"}),
        )
        .await;
    Mock::given(method("GET")).and(path("/gametdb/wiitdb.txt")).and(query_param("LANG","EN"))
        .respond_with(ResponseTemplate::new(200).set_body_string("RMGE01 = Super Mario Sunshine\r\nGMSE01 = Super Mario Sunshine\r\nGMSP01 = Super Mario Sunshine\r\n"))
        .expect(1).mount(&app.providers).await;
    for kind in ["cover", "disc"] {
        Mock::given(method("HEAD"))
            .and(path(format!("/gametdb-art/wii/{kind}/US/GMSE01.png")))
            .respond_with(ResponseTemplate::new(200).insert_header("Content-Type", "image/png"))
            .expect(1)
            .mount(&app.providers)
            .await;
    }
    assert!(app.backend.additional_boxes(game.id).await.is_empty());
    assert!(app.providers.received_requests().await.unwrap().is_empty());
    app.backend.enable_boxes(true);
    let boxes = app.backend.additional_boxes(game.id).await;
    assert_eq!(boxes.len(), 1);
    assert_eq!(
        boxes[0].front.url,
        "https://art.gametdb.com/wii/cover/US/GMSE01.png"
    );
    assert_eq!(
        boxes[0].disc.as_ref().unwrap().url,
        "https://art.gametdb.com/wii/disc/US/GMSE01.png"
    );
    assert_eq!(boxes, app.backend.additional_boxes(game.id).await);
    assert_eq!(app.providers.received_requests().await.unwrap().len(), 3);
    app.backend.enable_boxes(false);
    assert!(app.backend.additional_boxes(game.id).await.is_empty());
}
