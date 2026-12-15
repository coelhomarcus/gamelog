//! End-to-end tests of the API, against mocked providers and a SQLite database in memory.

use std::collections::HashMap;

use axum::{
    body::Body,
    http::{Method, Request, StatusCode, header},
};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use uroboros_backend::{
    Backend,
    config::{
        Credentials, IgdbCredentials, JastAccount, PlayStationCredentials, ProviderSettings,
        SteamCredentials, VndbAccount,
    },
    db::Db,
    integrations::Endpoints,
    routes::{AppState, Providers},
    sync,
};
use uroboros_shared::{
    AccountFriends, AccountList, AccountProfile, AchievementReport, Artwork, ArtworkGame, Backup,
    DatePrecision, DownloadLink, FinishedEntry, FriendOwner, FriendsProblem, Game, GameStatus,
    IntegrationStatus, Kinship, Library, LogoPlace, LogoPosition, MatchReport, NewsItem, NewsKind,
    PageArt, Platform, PlatformGame, PlaySession, Presence, Recommendation, SearchResult,
    ShelfKind, Showcase, SimilarGame, StoreFile, StoreFileKind, StorePrice, StoreSearch,
    StoreShelf, SyncReport, TimeSource, TimeToBeat, Translation, TrendingGame, TrophyGrade,
};
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{
        body_partial_json, body_string_contains, header as has_header, method, path, query_param,
    },
};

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
            jast: Some(JastAccount {
                email: "reader@example.com".into(),
                password: "jast-password".into(),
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
async fn finds_icons_for_a_steam_game() {
    let app = TestApp::new().await;
    Mock::given(method("GET"))
        .and(path("/steamgriddb/icons/steam/12210"))
        .and(query_param("mimes", "image/png,image/vnd.microsoft.icon"))
        .and(has_header("authorization", "Bearer sgdb-key"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "success": true, "data": [
                { "url": "https://cdn.example/gta.ico", "thumb": "https://cdn.example/gta.png" }
            ]})),
        )
        .mount(&app.providers)
        .await;
    let icons: Vec<Artwork> = app
        .ok(
            Method::GET,
            "/api/artwork?kind=icon&title=GTA%20IV&steam_app_id=12210",
            Value::Null,
        )
        .await;
    assert_eq!(icons.len(), 1);
    assert_eq!(icons[0].url, "https://cdn.example/gta.ico");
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

#[tokio::test]
async fn similar_games_come_from_the_catalogue_through_igdb() {
    let app = TestApp::new().await;
    let mut ids = HashMap::new();
    for (title, extra) in [
        ("Echoes of Dust", json!({ "igdb_id": 100 })),
        ("Echoes of Dust II", json!({ "igdb_id": 101 })),
        ("Night Courier", json!({ "steam_app_id": 555 })),
        ("Garden Story", json!({ "igdb_id": 103 })),
        ("Spreadsheet Sim", json!({ "igdb_id": 104 })),
        (
            "Echoes Wished",
            json!({ "igdb_id": 105, "status": "wishlist" }),
        ),
        ("Unknown to IGDB", json!({})),
    ] {
        let mut input = extra;
        input["title"] = json!(title);
        ids.insert(title, app.create_game(input).await.id);
    }
    app.mock(
        "POST",
        "/twitch/token",
        json!({ "access_token": "t", "expires_in": 3600 }),
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/igdb/external_games"))
        .and(body_string_contains("external_game_source = 1"))
        .and(body_string_contains("uid = (\"555\")"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!([{ "game": 102, "uid": "555" }])),
        )
        .expect(1)
        .mount(&app.providers)
        .await;
    Mock::given(method("POST"))
        .and(path("/igdb/games"))
        .and(body_string_contains("similar_games"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            { "id": 100, "similar_games": [102], "collections": [9], "genres": [1, 2, 3, 4] },
            { "id": 101, "collections": [9] },
            { "id": 102, "genres": [7] },
            { "id": 103, "genres": [3, 2, 1] },
            { "id": 104, "genres": [1, 2], "themes": [3] },
            { "id": 105, "collections": [9] }
        ])))
        // The second look is answered from memory.
        .expect(1)
        .mount(&app.providers)
        .await;

    let uri = format!("/api/games/{}/similar", ids["Echoes of Dust"]);
    let found: Vec<SimilarGame> = app.ok(Method::GET, &uri, Value::Null).await;
    let again: Vec<SimilarGame> = app.ok(Method::GET, &uri, Value::Null).await;
    assert_eq!(found, again);
    let found: Vec<(i64, Kinship)> = found.iter().map(|s| (s.game_id, s.kinship)).collect();
    assert_eq!(
        found,
        [
            (ids["Echoes of Dust II"], Kinship::Series),
            (ids["Night Courier"], Kinship::Similar),
            (ids["Garden Story"], Kinship::Kinds),
        ],
        "genres 1 and 2 with theme 3 are not genres 1, 2 and 3"
    );

    let uri = format!("/api/games/{}/similar", ids["Unknown to IGDB"]);
    let none: Vec<SimilarGame> = app.ok(Method::GET, &uri, Value::Null).await;
    assert!(none.is_empty());
}

#[tokio::test]
async fn recommendations_follow_the_best_rated_games_and_skip_the_catalogue() {
    let app = TestApp::new().await;
    let mut ids = HashMap::new();
    for (title, igdb, rating) in [
        ("Loved", Some(200), Some(10)),
        ("Liked", Some(201), Some(8)),
        ("Meh", Some(202), Some(5)),
        ("Owned Too", Some(300), None),
        ("Spare Copy", None, None),
    ] {
        let game = app
            .create_game(json!({ "title": title, "igdb_id": igdb }))
            .await;
        ids.insert(title, game.id);
        if let Some(rating) = rating {
            let _: FinishedEntry = app
                .ok(
                    Method::POST,
                    "/api/finished",
                    json!({ "game_id": game.id, "rating": rating }),
                )
                .await;
        }
    }
    app.mock(
        "POST",
        "/twitch/token",
        json!({ "access_token": "t", "expires_in": 3600 }),
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/igdb/games"))
        .and(body_string_contains("similar_games"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            { "id": 200, "similar_games": [300, 301, 302] },
            { "id": 201, "similar_games": [302, 303] },
            { "id": 202, "similar_games": [304] }
        ])))
        .mount(&app.providers)
        .await;
    Mock::given(method("POST"))
        .and(path("/igdb/games"))
        .and(body_string_contains("cover.image_id"))
        .and(body_string_contains("where id = (302,301,303)"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([
            { "id": 301, "name": "New One", "cover": { "image_id": "c301" } },
            { "id": 302, "name": "Both Point Here", "genres": [{ "name": "RPG" }] },
            { "id": 303, "name": "Another", "alternative_names": [{ "name": "Spare Copy" }] }
        ])))
        .mount(&app.providers)
        .await;

    let found: Vec<Recommendation> = app
        .ok(Method::GET, "/api/recommendations", Value::Null)
        .await;
    let found: Vec<(&str, Vec<i64>)> = found
        .iter()
        .map(|r| (r.game.title.as_str(), r.because.clone()))
        .collect();
    assert_eq!(
        found,
        [
            ("Both Point Here", vec![ids["Loved"], ids["Liked"]]),
            ("New One", vec![ids["Loved"]]),
        ]
    );
}

#[tokio::test]
async fn nothing_is_recommended_without_good_ratings() {
    let app = TestApp::new().await;
    app.create_game(json!({ "title": "Unrated", "igdb_id": 1 }))
        .await;
    let found: Vec<Recommendation> = app
        .ok(Method::GET, "/api/recommendations", Value::Null)
        .await;
    assert!(found.is_empty());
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

    let _: PlaySession = app
        .ok(
            Method::POST,
            "/api/sessions",
            json!({ "game_id": echoes, "started_at": "2026-11-20T19:00:00Z",
                    "ended_at": "2026-11-20T20:10:00Z" }),
        )
        .await;

    let mut backup: Backup = app.ok(Method::GET, "/api/backup", Value::Null).await;
    assert_eq!((backup.games.len(), backup.finished.len()), (5, 5));
    assert_eq!(backup.play_sessions.len(), 1);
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
    let session: PlaySession = other
        .ok(
            Method::POST,
            "/api/sessions",
            json!({ "game_id": game.id, "started_at": "2026-12-01T10:00:00Z",
                    "ended_at": "2026-12-01T11:00:00Z" }),
        )
        .await;
    assert!(session.id > backup.play_sessions[0].id);
}

#[tokio::test]
async fn play_sessions_are_kept_once_and_go_with_their_game() {
    let app = TestApp::new().await;
    let game = app.create_game(json!({ "title": "Hades" })).await;
    let session = |start: &str, end: &str| json!({ "game_id": game.id, "started_at": start, "ended_at": end });
    let first: PlaySession = app
        .ok(
            Method::POST,
            "/api/sessions",
            session("2026-12-01T20:00:00Z", "2026-12-01T21:30:00Z"),
        )
        .await;
    assert_eq!(first.data.minutes(), 90);
    // Sent again after a failure, later: still the one session.
    let again: PlaySession = app
        .ok(
            Method::POST,
            "/api/sessions",
            session("2026-12-01T20:00:00Z", "2026-12-01T22:00:00Z"),
        )
        .await;
    assert_eq!((again.id, again.data.minutes()), (first.id, 120));
    let other: PlaySession = app
        .ok(
            Method::POST,
            "/api/sessions",
            session("2026-12-02T10:00:00Z", "2026-12-02T10:45:00Z"),
        )
        .await;
    assert_eq!(app.library().await.sessions, [other.clone(), again]);

    for broken in [
        session("2026-12-03T10:00:00Z", "2026-12-03T10:00:00Z"),
        session("2026-12-03T10:00:00Z", "2026-12-06T10:00:00Z"),
        json!({ "game_id": 999_999, "started_at": "2026-12-03T10:00:00Z",
                "ended_at": "2026-12-03T11:00:00Z" }),
    ] {
        let (status, _) = app
            .send(Method::POST, "/api/sessions", broken.to_string().into())
            .await;
        assert!(status.is_client_error(), "{broken}: {status}");
    }

    let uri = format!("/api/sessions/{}", other.id);
    let (status, _) = app.send(Method::DELETE, &uri, Body::empty()).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    assert_eq!(app.library().await.sessions.len(), 1);
    let uri = format!("/api/games/{}", game.id);
    app.send(Method::DELETE, &uri, Body::empty()).await;
    assert!(app.library().await.sessions.is_empty());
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
    let mut orphan_session = backup.clone();
    orphan_session.play_sessions.push(PlaySession {
        id: 1,
        data: uroboros_shared::PlaySessionInput {
            game_id: 999_999,
            started_at: "2026-12-01T10:00:00Z".parse().unwrap(),
            ended_at: "2026-12-01T11:00:00Z".parse().unwrap(),
        },
    });

    for broken in [
        newer,
        orphan,
        wrong_playthrough,
        empty_title,
        orphan_session,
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
async fn shows_a_steam_game_that_is_in_no_account() {
    let app = TestApp::new().await;
    app.mock(
        "GET",
        "/steam_api/IStoreBrowseService/GetItems/v1",
        json!({ "response": { "store_items": [{
            "appid": 30, "name": "Played by friends",
            "basic_info": { "short_description": "Todos jogam.",
                "developers": [{ "name": "Studio" }] },
            "screenshots": { "all_ages_screenshots": [
                { "filename": "steam/apps/30/a/ss_a.jpg?t=1", "ordinal": 1 }
            ] }
        }]}}),
    )
    .await;
    app.mock(
        "GET",
        "/steam_api/IStoreService/GetTagList/v1/",
        json!({ "response": { "tags": [] } }),
    )
    .await;

    let uri = "/api/stores/steam/items/30/showcase?name=Played%20by%20friends";
    let showcase: Showcase = app.ok(Method::GET, uri, Value::Null).await;
    assert_eq!(showcase.summary.as_deref(), Some("Todos jogam."));
    assert_eq!(showcase.developers, ["Studio"]);
    assert_eq!(showcase.screenshots.len(), 1);
    assert!(
        app.library().await.platform_games.is_empty(),
        "looking at a game adds it to no account"
    );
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
async fn ranks_what_the_friends_played_in_the_last_two_weeks() {
    let app = TestApp::new().await;
    app.mock(
        "GET",
        "/steam_api/ISteamUser/GetFriendList/v1/",
        json!({ "friendslist": { "friends": [
            { "steamid": "1" }, { "steamid": "2" }, { "steamid": "3" }
        ] } }),
    )
    .await;
    for (id, reply) in [
        (
            "1",
            json!({ "response": { "total_count": 3, "games": [
                { "appid": 10, "name": "Solo", "playtime_2weeks": 60 },
                { "appid": 20, "name": "Together", "playtime_2weeks": 30 },
                // Software, which the store says is not a game.
                { "appid": 40, "name": "Wallpaper Engine", "playtime_2weeks": 900 }
            ] } }),
        ),
        // A profile that hides its games.
        ("2", json!({ "response": {} })),
        (
            "3",
            json!({ "response": { "total_count": 2, "games": [
                { "appid": 20, "name": "Together", "playtime_2weeks": 300 },
                { "appid": 30, "name": "Idle", "playtime_2weeks": 0 }
            ] } }),
        ),
    ] {
        Mock::given(method("GET"))
            .and(path("/steam_api/IPlayerService/GetRecentlyPlayedGames/v1/"))
            .and(query_param("steamid", id))
            .respond_with(ResponseTemplate::new(200).set_body_json(reply))
            // Kept in memory for the second look.
            .expect(1)
            .mount(&app.providers)
            .await;
    }
    Mock::given(method("GET"))
        .and(path("/steam_api/ISteamUser/GetPlayerSummaries/v2/"))
        .and(query_param("steamids", "1,3"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "response": { "players": [
                { "steamid": "1", "personaname": "Ana" },
                { "steamid": "3", "personaname": "Caio" }
            ] } })),
        )
        .mount(&app.providers)
        .await;
    app.mock(
        "GET",
        "/steam_api/IStoreBrowseService/GetItems/v1",
        json!({ "response": { "store_items": [
            { "appid": 20, "name": "Together", "type": 0, "assets": {
                "asset_url_format": "steam/apps/20/${FILENAME}", "header": "h/header.jpg" } },
            { "appid": 40, "name": "Wallpaper Engine", "type": 6 }
        ]}}),
    )
    .await;

    let uri = "/api/steam/friends/trending";
    let trending: Vec<TrendingGame> = app.ok(Method::GET, uri, Value::Null).await;
    let again: Vec<TrendingGame> = app.ok(Method::GET, uri, Value::Null).await;
    assert_eq!(trending, again);
    let summary: Vec<(&str, Vec<(&str, i64)>)> = trending
        .iter()
        .map(|game| {
            let players = game.players.iter();
            let players = players.map(|p| (p.name.as_str(), p.playtime_minutes));
            (game.name.as_str(), players.collect())
        })
        .collect();
    assert_eq!(
        summary,
        [
            ("Together", vec![("Caio", 300), ("Ana", 30)]),
            ("Solo", vec![("Ana", 60)]),
        ]
    );
    assert_eq!(trending[0].minutes(), 330);
    let image = |index: usize| trending[index].image_url.as_deref().unwrap();
    assert!(image(0).ends_with("/steam/apps/20/h/header.jpg"));
    assert!(image(1).ends_with("/steam/apps/10/header.jpg"));

    // Bought since: the friends still play it, but it is no news to the user.
    Mock::given(method("GET"))
        .and(path("/steam_api/ISteamUser/GetPlayerSummaries/v2/"))
        .and(query_param("steamids", "1"))
        .respond_with(ResponseTemplate::new(200).set_body_json(
            json!({ "response": { "players": [{ "steamid": "1", "personaname": "Ana" }] } }),
        ))
        .mount(&app.providers)
        .await;
    app.mock_steam(
        json!([{ "appid": 20, "name": "Together", "playtime_forever": 0 }]),
        json!({ "items": [{ "appid": 10, "date_added": 1700000000 }] }),
    )
    .await;
    let _: SyncReport = app
        .ok(Method::POST, "/api/platform-games/sync/steam", Value::Null)
        .await;
    let trending: Vec<TrendingGame> = app.ok(Method::GET, uri, Value::Null).await;
    let names: Vec<&str> = trending.iter().map(|game| game.name.as_str()).collect();
    assert_eq!(names, ["Solo"], "one only wished for is not owned");
}

/// The names on each shelf.
fn shelved(shelves: &[StoreShelf]) -> Vec<(ShelfKind, Vec<&str>)> {
    shelves
        .iter()
        .map(|shelf| {
            let names = shelf.items.iter().map(|item| item.name.as_str());
            (shelf.kind, names.collect())
        })
        .collect()
}

/// A list of the Steam site: only names and art, which says what app each one is.
async fn mock_steam_list(app: &TestApp, filter: (&str, &str), apps: &[i64]) {
    let items: Vec<Value> = apps
        .iter()
        .map(|id| {
            json!({ "name": "?", "logo":
                format!("https://cdn.example/steam/apps/{id}/h/capsule_sm_120.jpg?t=1") })
        })
        .collect();
    Mock::given(method("GET"))
        .and(path("/steam_site/search/results/"))
        .and(query_param("cc", "br"))
        .and(query_param(filter.0, filter.1))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "items": items })))
        // Kept for a while: the second look asks nothing.
        .expect(1)
        .mount(&app.providers)
        .await;
}

#[tokio::test]
async fn shows_the_shelves_of_steam_without_what_the_user_has() {
    let app = TestApp::new().await;
    // The free games are best sellers too, so their filter has to be looked at first.
    mock_steam_list(&app, ("maxprice", "free"), &[5]).await;
    mock_steam_list(&app, ("specials", "1"), &[1, 2, 3]).await;
    mock_steam_list(&app, ("filter", "topsellers"), &[2, 4, 5]).await;
    mock_steam_list(&app, ("filter", "popularwishlist"), &[6, 7, 8]).await;
    // The rest of it is on shorter shelves.
    mock_steam_list(&app, ("sort_by", "Reviews_DESC"), &[1, 4, 5, 8, 9, 10]).await;
    // Down: the other shelves are still shown.
    Mock::given(method("GET"))
        .and(path("/steam_site/search/results/"))
        .and(query_param("filter", "popularnew"))
        // The newest first, or it lists the best sellers of all time.
        .and(query_param("sort_by", "Released_DESC"))
        .respond_with(ResponseTemplate::new(500))
        .expect(1..)
        .mount(&app.providers)
        .await;
    let game = |id: i64, name: &str, more: Value| {
        let mut game = json!({
            "appid": id, "name": name, "type": 0,
            "assets": { "asset_url_format": format!("steam/apps/{id}/${{FILENAME}}?t=1"),
                        "header": "h/header.jpg" },
            "release": { "steam_release_date": 1700000000 },
        });
        for (key, value) in more.as_object().unwrap() {
            game[key] = value.clone();
        }
        game
    };
    app.mock(
        "GET",
        "/steam_api/IStoreBrowseService/GetItems/v1",
        json!({ "response": { "store_items": [
            game(1, "On Sale", json!({ "best_purchase_option": {
                "final_price_in_cents": "1999", "original_price_in_cents": "19999",
                "formatted_final_price": "R$19,99", "formatted_original_price": "R$199,99",
                "discount_pct": 90 } })),
            game(2, "Bought Already", json!({})),
            game(3, "Iron Lighthouse™", json!({})),
            game(4, "For Adults", json!({ "content_descriptorids": [1, 4],
                "best_purchase_option": { "formatted_final_price": "R$50,00" } })),
            game(5, "Free", json!({ "is_free": true })),
            game(6, "Coming", json!({ "release": { "is_coming_soon": true,
                "steam_release_date": 1807142400, "coming_soon_display": "date_month" } })),
            // The lists are of games, but the store knows better.
            game(7, "Soundtrack", json!({ "type": 11 })),
            game(8, "Well Rated", json!({})),
            game(9, "Loved", json!({})),
            game(10, "Adored", json!({})),
        ]}}),
    )
    .await;
    app.mock_steam(
        json!([{ "appid": 2, "name": "Bought Already", "playtime_forever": 0 }]),
        json!({ "items": [{ "appid": 4, "date_added": 1700000000 }] }),
    )
    .await;
    let _: SyncReport = app
        .ok(Method::POST, "/api/platform-games/sync/steam", Value::Null)
        .await;
    // On another account, where it goes by its name.
    let on_console = PlatformGame::new(
        Platform::Playstation,
        "PPSA1".into(),
        "Iron Lighthouse".into(),
    );
    app.state
        .db
        .replace_platform_games(Platform::Playstation, &[on_console], &[], false, false)
        .await
        .unwrap();

    let uri = "/api/stores/steam";
    let shelves: Vec<StoreShelf> = app.ok(Method::GET, uri, Value::Null).await;
    assert_eq!(
        shelved(&shelves),
        [
            (ShelfKind::TopSellers, vec!["For Adults"]),
            (ShelfKind::Deals, vec!["On Sale"]),
            (ShelfKind::Upcoming, vec!["Coming"]),
            (
                ShelfKind::HighlyRated,
                vec!["Well Rated", "Loved", "Adored"]
            ),
            (ShelfKind::Free, vec!["Free"]),
        ],
        "a wished game is still for sale, and none is on two shelves"
    );
    let deal = &shelves[1].items[0];
    assert_eq!((deal.id.as_str(), deal.image_explicit), ("1", false));
    assert_eq!(deal.url, "https://store.steampowered.com/app/1");
    assert!(
        (deal.image_url.as_deref().unwrap()).ends_with("/steam/apps/1/h/header.jpg?t=1"),
        "{:?}",
        deal.image_url
    );
    let offer = deal.offer.as_ref().unwrap();
    assert_eq!(
        (
            offer.discount_percent,
            offer.initial_formatted.as_str(),
            offer.current_formatted.as_str()
        ),
        (90, "R$199,99", "R$19,99")
    );
    let adult = &shelves[0].items[0];
    assert!(adult.image_explicit);
    assert_eq!(adult.offer.as_ref().unwrap().initial_formatted, "R$50,00");
    let coming = shelves[2].items[0].upcoming.unwrap();
    assert_eq!(coming.precision, DatePrecision::Month);
    let free = &shelves[4].items[0];
    assert!(free.is_free && free.offer.is_none() && free.upcoming.is_none());
}

#[tokio::test]
async fn a_store_that_is_down_says_so() {
    let app = TestApp::new().await;
    for store in ["steam", "jast"] {
        let uri = format!("/api/stores/{store}");
        let (status, _) = app.send(Method::GET, &uri, Body::empty()).await;
        assert_eq!(status, StatusCode::BAD_GATEWAY);
    }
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

/// An account of JAST Store whose first token expires at once, as after a long time idle.
async fn mock_jast(app: &TestApp) {
    let sign_in = || {
        Mock::given(method("POST"))
            .and(path("/jast/shop/customers/token"))
            .and(body_partial_json(
                json!({ "email": "reader@example.com", "password": "jast-password" }),
            ))
    };
    sign_in()
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "token": "stale" })))
        .up_to_n_times(1)
        .expect(1)
        .mount(&app.providers)
        .await;
    sign_in()
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "token": "fresh" })))
        .expect(1)
        .mount(&app.providers)
        .await;
    let games = "/jast/shop/account/user-games";
    Mock::given(method("GET"))
        .and(path(games))
        .and(has_header("Authorization", "Bearer stale"))
        .respond_with(ResponseTemplate::new(403))
        .mount(&app.providers)
        .await;
    let pages = [
        json!({
            "products": [
                {
                    "game": { "translations": { "ja": { "id": 900 }, "en_US": { "id": 901 } } },
                    "variant": {
                        "productName": "Lighthouse of Glass™",
                        "productCode": "jast001",
                        "gameId": 79,
                        // As the store sends them: the small vertical capsule first.
                        "productImages": {
                            "PRODUCT_VERTICAL_CAPSULE_en_US": {
                                "url": "https://cdn.example/media/image/vertical.jpg",
                                "matureContent": false,
                                "thumbnails": { "tall": "https://cdn.example/cache/vertical.jpg" },
                            },
                            "PRODUCT_LIBRARY_CAPSULE_en_US": {
                                "url": "https://cdn.example/media/image/library.jpg",
                                "matureContent": true,
                                "thumbnails": { "tall": "https://cdn.example/cache/library.jpg" },
                            },
                        },
                    },
                },
                // A figure, which has nothing to download.
                {
                    "game": null,
                    "variant": { "productName": "Figure", "gameId": null, "productImages": [] },
                },
            ],
            "total": 3,
            "pages": 2,
        }),
        json!({
            "products": [{
                "game": { "translations": { "ja": { "id": 910 } } },
                "variant": { "productName": "Yumi no Uta", "gameId": 80, "productImages": [] },
            }],
            "total": 3,
            "pages": 2,
        }),
    ];
    for (index, body) in pages.into_iter().enumerate() {
        Mock::given(method("GET"))
            .and(path(games))
            .and(query_param("page", (index + 1).to_string()))
            .and(has_header("Authorization", "Bearer fresh"))
            .respond_with(ResponseTemplate::new(200).set_body_json(body))
            .mount(&app.providers)
            .await;
    }
}

#[tokio::test]
async fn reads_the_games_of_jast_store_and_their_files() {
    let app = TestApp::new().await;
    mock_jast(&app).await;
    // The store names the systems in lower case now, and used to capitalise them.
    app.mock(
        "GET",
        "/jast/shop/account/game-translations/901",
        json!({
            "gamePathLinks": [
                { "gameId": 79, "gameLinkId": 5, "label": "Full game", "platforms": ["Windows"],
                  "version": "1.02" },
                { "gameId": 79, "gameLinkId": 6, "label": "Full game", "platforms": ["mac"],
                  "version": null },
            ],
            "gamePatchLinks": [
                { "gameId": 79, "gameLinkId": 7, "label": "18+ patch",
                  "platforms": ["windows", "linux"], "version": "" },
            ],
            "gameExtraLinks": null,
        }),
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/jast/shop/account/user-games/generate-link"))
        .and(body_partial_json(
            json!({ "gameId": 79, "gameLinkId": 5, "downloaded": true }),
        ))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!({ "url": "https://files.example/game.zip?sign=1" })),
        )
        .expect(1)
        .mount(&app.providers)
        .await;

    // Straight after a start, nothing is known of the account yet.
    let files: Vec<StoreFile> = app
        .ok(Method::GET, "/api/jast/games/79/files", Value::Null)
        .await;
    let names: Vec<_> = files
        .iter()
        .map(|file| (file.kind, file.label.as_str(), file.version.as_deref()))
        .collect();
    assert_eq!(
        names,
        [
            (StoreFileKind::Game, "Full game", Some("1.02")),
            (StoreFileKind::Patch, "18+ patch", None),
        ],
        "only what runs on Windows"
    );

    let link: DownloadLink = app
        .ok(Method::POST, "/api/jast/link", json!(files[0].id))
        .await;
    assert_eq!(link.url, "https://files.example/game.zip?sign=1");

    let (status, _) = app
        .send(Method::GET, "/api/jast/games/4/files", Body::empty())
        .await;
    assert_eq!(status, StatusCode::NOT_FOUND);

    let report: SyncReport = app
        .ok(Method::POST, "/api/platform-games/sync/jast", Value::Null)
        .await;
    assert_eq!(report.total, 2);
    let library = app.library().await;
    let game = &library.platform_games[0];
    assert_eq!(
        (game.platform, game.external_id.as_str(), game.name.as_str()),
        (Platform::Jast, "79", "Lighthouse of Glass")
    );
    assert_eq!(
        (game.image_url.as_deref(), game.image_explicit),
        (Some("https://cdn.example/media/image/library.jpg"), true)
    );
    assert!(library.games.is_empty() && library.finished.is_empty());
}

#[tokio::test]
async fn shows_the_store_page_of_a_game_of_jast_store() {
    let app = TestApp::new().await;
    mock_jast(&app).await;
    Mock::given(method("GET"))
        .and(path("/jast/shop/products/jast001"))
        // Public: it is asked without the token of the user.
        .and(|request: &wiremock::Request| !request.headers.contains_key("authorization"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "name": "Lighthouse of Glass",
            "shortDescription": "<p>A keeper&#39;s <strong>last</strong> summer.</p>",
            "description": "<p>Longer.</p>",
            "releaseDate": "2015-04-01 12:00:00",
            "studios": [{ "name": "Glassworks" }],
            "publishers": [{ "name": "JAST" }],
            "images": [
                { "type": "", "path": "aa/bb/shot.png", "matureContent": false },
                { "type": "PRODUCT_LIBRARY_CAPSULE", "path": "cc/dd/cover.jpg",
                  "matureContent": false },
                { "type": null, "path": "ee/ff/scene.jpg", "matureContent": true },
                { "type": "PRODUCT_BACKGROUND", "path": "gg/hh/wide.jpg", "matureContent": false },
            ],
        })))
        .expect(1)
        .mount(&app.providers)
        .await;
    // The page belongs to a product, which only the list of games tells.
    let _: SyncReport = app
        .ok(Method::POST, "/api/platform-games/sync/jast", Value::Null)
        .await;

    let uri = "/api/platform-games/showcase?platform=jast&external_id=79";
    let showcase: Showcase = app.ok(Method::GET, uri, Value::Null).await;
    assert_eq!(showcase.summary.as_deref(), Some("A keeper's last summer."));
    assert_eq!(showcase.release_date.unwrap().to_string(), "2015-04-01");
    assert_eq!(showcase.developers, ["Glassworks"]);
    assert_eq!(showcase.publishers, ["JAST"]);
    let shots: Vec<(&str, bool)> = showcase
        .screenshots
        .iter()
        .map(|shot| (shot.url.as_str(), shot.explicit))
        .collect();
    assert_eq!(
        shots,
        [
            ("https://miyuki.jast.moe/media/image/aa/bb/shot.png", false),
            ("https://miyuki.jast.moe/media/image/ee/ff/scene.jpg", true),
        ],
        "the screenshots, without the covers"
    );
    assert_eq!(
        showcase.hero_url.as_deref(),
        Some("https://miyuki.jast.moe/media/image/gg/hh/wide.jpg"),
        "the background of the page, for the top of the page of the game"
    );
}

#[tokio::test]
async fn reads_the_wishlist_of_jast_store() {
    let app = TestApp::new().await;
    mock_jast(&app).await;
    Mock::given(method("GET"))
        .and(path("/jast/shop/wishlists"))
        .and(query_param("page", "1"))
        .and(has_header("Authorization", "Bearer fresh"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "products": [
                // As a product page has its pictures.
                { "code": "srvn9_v", "price": 5970, "product": {
                    "code": "srvn9", "state": "released",
                    "releaseDate": "2024-03-08 12:00:00",
                    "translations": { "en_US": { "name": "Tide Clock™", "slug": "tide-clock" } },
                    "images": [
                        { "type": "PRODUCT_MAIN_CAPSULE", "path": "aa/main.jpg",
                          "matureContent": false },
                        { "type": "PRODUCT_LIBRARY_CAPSULE", "path": "bb/library.jpg",
                          "matureContent": true },
                        { "type": "", "path": "cc/shot.jpg", "matureContent": false },
                    ],
                } },
                // As the catalogue has them, and only announced.
                { "product": {
                    "code": "srvn10", "name": "Tide Clock - Bonus DLC", "state": "preview",
                    "releaseDate": "2030-01-01 12:00:00",
                    "images": { "PRODUCT_MAIN_CAPSULE_en_US": {
                        "url": "https://cdn.example/media/image/ost.jpg" } },
                } },
                // Taken off the store.
                { "product": null },
            ],
            "total": 3,
        })))
        .expect(1)
        .mount(&app.providers)
        .await;
    Mock::given(method("GET"))
        .and(path("/jast/shop/products/srvn9"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({
            "name": "Tide Clock",
            "shortDescription": "<p>Every hour, the sea.</p>",
            "images": [],
        })))
        .expect(1)
        .mount(&app.providers)
        .await;

    let report: SyncReport = app
        .ok(Method::POST, "/api/platform-games/sync/jast", Value::Null)
        .await;
    assert_eq!((report.total, report.wishlist_error), (4, None));
    let library = app.library().await;
    let wishes: Vec<&PlatformGame> = (library.platform_games.iter())
        .filter(|game| game.list == AccountList::Wishlist)
        .collect();
    let [wish, addition] = wishes[..] else {
        panic!("two wishes: {wishes:?}");
    };
    assert_eq!(
        (wish.platform, wish.external_id.as_str(), wish.name.as_str()),
        (Platform::Jast, "srvn9", "Tide Clock"),
        "known by its product, never bought"
    );
    assert_eq!(
        (
            wish.cover_url.as_deref(),
            wish.image_url.as_deref(),
            wish.image_explicit
        ),
        (
            Some("https://miyuki.jast.moe/media/image/bb/library.jpg"),
            Some("https://miyuki.jast.moe/media/image/aa/main.jpg"),
            true
        )
    );
    assert_eq!(
        wish.release.unwrap().date.unwrap().to_string(),
        "2024-03-08"
    );
    assert_eq!(
        (addition.is_addition, addition.cover_url.as_deref()),
        (true, None)
    );
    assert_eq!(
        addition.image_url.as_deref(),
        Some("https://cdn.example/media/image/ost.jpg")
    );
    let coming = addition.release.unwrap();
    assert!(coming.date.is_none(), "an announced date is made up");

    let uri = "/api/platform-games/showcase?platform=jast&external_id=srvn9";
    let showcase: Showcase = app.ok(Method::GET, uri, Value::Null).await;
    assert_eq!(showcase.summary.as_deref(), Some("Every hour, the sea."));
}

#[tokio::test]
async fn keeps_the_games_of_jast_store_when_only_its_wishlist_fails() {
    let app = TestApp::new().await;
    mock_jast(&app).await;
    Mock::given(method("GET"))
        .and(path("/jast/shop/wishlists"))
        .respond_with(ResponseTemplate::new(500))
        .mount(&app.providers)
        .await;

    let report: SyncReport = app
        .ok(Method::POST, "/api/platform-games/sync/jast", Value::Null)
        .await;
    assert_eq!(report.total, 2);
    assert!(report.wishlist_error.is_some());
    assert_eq!(app.library().await.platform_games.len(), 2);
}

#[tokio::test]
async fn shows_the_shelves_of_jast_store_without_what_the_user_has() {
    let app = TestApp::new().await;
    mock_jast(&app).await;
    let product = |code: &str, name: &str, more: Value| {
        let mut product = json!({
            "code": code, "name": name, "appId": 4200976, "state": "released",
            "urlSlugs": { "en_US": "a-slug" },
            "price": 5970, "originalPrice": 5970, "discount": 0, "isFree": false,
            "productImages": [],
        });
        for (key, value) in more.as_object().unwrap() {
            product[key] = value.clone();
        }
        product
    };
    let lists = [
        (
            ("sale", "true"),
            vec![product(
                "srvn1",
                "On Sale",
                json!({
                    "price": 4057, "originalPrice": 5074, "discount": 20.04,
                    "productImages": {
                        "PRODUCT_LIBRARY_CAPSULE_en_US": {
                            "url": "https://cdn.example/media/image/tall.png" },
                        "PRODUCT_MAIN_CAPSULE_ja": {
                            "url": "https://cdn.example/media/image/wide-ja.png" },
                        "PRODUCT_MAIN_CAPSULE_en_US": {
                            "url": "https://cdn.example/media/image/wide.png",
                            "matureContent": true },
                    },
                }),
            )],
        ),
        (
            ("catalogCode", "bestsellers"),
            vec![
                product("jast001", "Lighthouse of Glass: Renamed", json!({})),
                product("srvn2", "Yumi no Uta", json!({})),
                product("srvn3", "Another", json!({})),
            ],
        ),
        (
            ("catalogCode", "upcoming"),
            vec![
                // The price of what is only announced is made up.
                product(
                    "srvn4",
                    "Announced",
                    json!({ "state": "preview", "price": 29582 }),
                ),
                product("srvn5", "(Pre-Order) Soon", json!({ "state": "pre_order" })),
            ],
        ),
        // Nothing left of it: no shelf.
        (
            ("catalogCode", "featured"),
            vec![product("jast001", "Lighthouse of Glass", json!({}))],
        ),
    ];
    for ((key, value), products) in lists {
        Mock::given(method("GET"))
            .and(path("/jast/shop/es"))
            .and(query_param(key, value))
            .and(query_param("currency", "BRL"))
            // Public: it is asked without the token of the user.
            .and(|request: &wiremock::Request| !request.headers.contains_key("authorization"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "products": products })))
            .mount(&app.providers)
            .await;
    }
    let _: SyncReport = app
        .ok(Method::POST, "/api/platform-games/sync/jast", Value::Null)
        .await;

    let shelves: Vec<StoreShelf> = app.ok(Method::GET, "/api/stores/jast", Value::Null).await;
    assert_eq!(
        shelved(&shelves),
        [
            (ShelfKind::Deals, vec!["On Sale"]),
            (ShelfKind::TopSellers, vec!["Another"]),
            (ShelfKind::Upcoming, vec!["Announced", "Soon"]),
        ],
        "one is known by its product and the other by its name"
    );
    let deal = &shelves[0].items[0];
    assert_eq!(
        (deal.image_url.as_deref(), deal.image_explicit),
        (Some("https://cdn.example/media/image/wide.png"), true)
    );
    assert_eq!(deal.url, "https://jaststore.com/en/games/4200976/a-slug");
    let offer = deal.offer.as_ref().unwrap();
    assert_eq!(
        (
            offer.discount_percent,
            offer.initial_formatted.as_str(),
            offer.current_formatted.as_str()
        ),
        (20, "R$ 50,74", "R$ 40,57")
    );
    let coming = &shelves[2].items;
    assert!(coming.iter().all(|item| item.upcoming.is_some()));
    assert!(coming[0].offer.is_none() && coming[1].offer.is_some());
}

#[tokio::test]
async fn searches_jast_store_and_says_what_was_bought() {
    let app = TestApp::new().await;
    mock_jast(&app).await;
    let product = |code: &str, name: &str| {
        json!({
            "code": code, "name": name, "appId": 4200976, "state": "released",
            "urlSlugs": [], "price": 5970, "originalPrice": 5970, "discount": 0,
            "isFree": false, "productImages": [],
        })
    };
    Mock::given(method("GET"))
        .and(path("/jast/shop/es"))
        .and(query_param("phrase", "glass"))
        .and(query_param("currency", "BRL"))
        // Public: it is asked without the token of the user.
        .and(|request: &wiremock::Request| !request.headers.contains_key("authorization"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "products": [
            product("srvn7", "Glass Garden"),
            product("jast001", "Lighthouse of Glass™"),
            // Without an app there is no page to open.
            { "code": "srvn8", "name": "Glass Figure", "appId": null },
        ] })),
        )
        .expect(2)
        .mount(&app.providers)
        .await;

    let empty: StoreSearch = app
        .ok(Method::GET, "/api/jast/search?q=%20%20", Value::Null)
        .await;
    assert_eq!(
        empty,
        StoreSearch::default(),
        "nothing is asked of the store"
    );

    let uri = "/api/jast/search?q=%20glass%20";
    let found: StoreSearch = app.ok(Method::GET, uri, Value::Null).await;
    let names: Vec<_> = found.items.iter().map(|item| item.name.as_str()).collect();
    assert_eq!(
        names,
        ["Glass Garden", "Lighthouse of Glass"],
        "in the order of the store, with what the user has"
    );
    assert_eq!(found.items[0].url, "https://jaststore.com/en/games/4200976");
    assert!(found.bought.is_empty(), "the account was not read yet");

    let _: SyncReport = app
        .ok(Method::POST, "/api/platform-games/sync/jast", Value::Null)
        .await;
    let found: StoreSearch = app.ok(Method::GET, uri, Value::Null).await;
    assert_eq!(
        found.bought,
        [("jast001".to_owned(), "79".to_owned())].into(),
        "the product, by the game it is in the account"
    );
}

#[tokio::test]
async fn shows_a_product_of_jast_store_that_was_not_bought() {
    let app = TestApp::new().await;
    app.mock(
        "GET",
        "/jast/shop/products/srvn1",
        json!({
            "shortDescription": "<p>A quiet town.</p>",
            "images": [{ "type": "", "path": "aa/shot.png" }],
        }),
    )
    .await;
    let uri = "/api/stores/jast/items/srvn1/showcase?name=On%20Sale";
    let showcase: Showcase = app.ok(Method::GET, uri, Value::Null).await;
    assert_eq!(showcase.summary.as_deref(), Some("A quiet town."));
    assert_eq!(showcase.screenshots.len(), 1);
}

#[tokio::test]
async fn a_game_of_jast_store_joins_the_catalogue_with_what_vndb_knows() {
    let app = TestApp::new().await;
    mock_jast(&app).await;
    Mock::given(method("POST"))
        .and(path("/vndb/vn"))
        .and(body_string_contains("Lighthouse of Glass"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(json!({ "results": [{
            "id": "v321",
            "title": "Lighthouse of Glass",
            "released": "2015-04-01",
        }] })),
        )
        .mount(&app.providers)
        .await;
    let _: SyncReport = app
        .ok(Method::POST, "/api/platform-games/sync/jast", Value::Null)
        .await;
    let add = |id: &str| json!({ "platform": "jast", "external_id": id, "status": "backlog" });

    let known: Game = app
        .ok(Method::POST, "/api/platform-games/add", add("79"))
        .await;
    assert_eq!(known.data.vndb_id.as_deref(), Some("v321"));
    assert_eq!(known.data.platform.as_deref(), Some("PC"));
    // VNDB has no cover for it, so the one of the store stands in, flag and all.
    assert_eq!(
        (known.data.cover_url.as_deref(), known.data.cover_explicit),
        (Some("https://cdn.example/media/image/library.jpg"), true)
    );

    let unknown: Game = app
        .ok(Method::POST, "/api/platform-games/add", add("80"))
        .await;
    assert_eq!(unknown.data.title, "Yumi no Uta");
    assert_eq!(unknown.data.vndb_id, None);
}

#[tokio::test]
async fn says_when_jast_store_refuses_the_sign_in() {
    let app = TestApp::new().await;
    Mock::given(method("POST"))
        .and(path("/jast/shop/customers/token"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&app.providers)
        .await;
    let uri = "/api/platform-games/sync/jast";
    let (status, reply) = app.send(Method::POST, uri, Body::empty()).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY);
    let reply = String::from_utf8_lossy(&reply);
    assert!(reply.contains("JAST_PASSWORD"), "{reply}");
    assert!(!reply.contains("jast-password"), "{reply}");
}

#[tokio::test]
async fn keeps_the_icons_of_steam() {
    let app = TestApp::new().await;
    app.mock_steam(
        json!([
            { "appid": 10, "name": "Control", "img_icon_url": "abc" },
            { "appid": 20, "name": "No Icon", "img_icon_url": "" }
        ]),
        json!({}),
    )
    .await;
    let sync = "/api/platform-games/sync/steam";
    let _: SyncReport = app.ok(Method::POST, sync, Value::Null).await;
    let mut games = app.library().await.platform_games;
    games.sort_by(|a, b| a.external_id.cmp(&b.external_id));
    let icon = games[0].icon_url.as_deref();
    assert!(icon.is_some_and(|url| url.ends_with("/apps/10/abc.jpg")));
    assert_eq!(games[1].icon_url, None);
}

#[tokio::test]
async fn looks_up_each_icon_once() {
    let app = TestApp::new().await;
    Mock::given(method("GET"))
        .and(path("/steamgriddb/search/autocomplete/Echoes%20of%20Dust"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": [
            { "id": 1, "name": "Echoes of Dust II" }, { "id": 2, "name": "Echoes of Dust" }
        ]})))
        .expect(1)
        .mount(&app.providers)
        .await;
    app.mock(
        "GET",
        "/steamgriddb/icons/game/2",
        json!({ "data": [
            { "url": "https://cdn/x.ico", "thumb": "https://cdn/x.png", "nsfw": true },
            { "url": "https://cdn/a.ico", "thumb": "https://cdn/a.png" }
        ]}),
    )
    .await;
    // Two games of the same name: nothing says which one it is.
    Mock::given(method("GET"))
        .and(path("/steamgriddb/search/autocomplete/Twins"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "data": [
            { "id": 3, "name": "Twins" }, { "id": 4, "name": "Twins" }
        ]})))
        .expect(1)
        .mount(&app.providers)
        .await;
    for _ in 0..2 {
        let uri = "/api/icon?title=Echoes%20of%20Dust";
        let icon: Option<String> = app.ok(Method::GET, uri, Value::Null).await;
        assert_eq!(icon.as_deref(), Some("https://cdn/a.png"));
        let icon: Option<String> = app
            .ok(Method::GET, "/api/icon?title=Twins", Value::Null)
            .await;
        assert_eq!(icon, None);
    }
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
