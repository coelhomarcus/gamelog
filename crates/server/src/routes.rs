use std::sync::Arc;

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, Query, Request, State},
    http::{StatusCode, header},
    middleware::{self, Next},
    response::Response,
    routing::{delete, get, post, put},
};
use gamelog_shared::{
    AchievementReport, AddPlatformGame, Artwork, ArtworkKind, FinishedEntry, FinishedInput, Game,
    GameInput, GameStatus, HidePlatformGame, ImportReport, IntegrationStatus, Library,
    LinkPlatformGame, MatchReport, Platform, PlatformGame, Provider, SearchResult, StorePrice,
    SyncReport,
};
use serde::Deserialize;
use subtle::ConstantTimeEq;
use tower_http::trace::TraceLayer;

use crate::{
    db::Db,
    error::{Error, Result},
    importer,
    integrations::{AccountGames, Integrations},
    matching,
};

const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone)]
pub struct AppState {
    pub db: Db,
    pub integrations: Arc<Integrations>,
    pub api_token: Arc<str>,
}

pub fn router(state: AppState) -> Router {
    let api = Router::new()
        .route("/library", get(library))
        .route("/games", post(create_game))
        .route("/games/{id}", put(update_game).delete(delete_game))
        .route("/games/{id}/match", post(match_game))
        .route("/games/{id}/time-to-beat", post(find_time_to_beat))
        .route("/games/{id}/achievements", get(achievements))
        .route("/finished", post(create_finished))
        .route("/finished/{id}", put(update_finished))
        .route("/finished/{id}", delete(delete_finished))
        .route("/import/csv", post(import_csv))
        .route("/integrations", get(integrations))
        .route("/search", get(search))
        .route("/artwork", get(artwork))
        .route("/prices/steam", post(steam_prices))
        .route("/platform-games/sync/{platform}", post(sync_platform))
        .route("/platform-games/add", post(add_platform_game))
        .route("/platform-games/link", put(link_platform_game))
        .route("/platform-games/hidden", put(hide_platform_game))
        .route_layer(middleware::from_fn_with_state(state.clone(), authenticate));
    Router::new()
        .route("/health", get(|| async { "ok" }))
        .nest("/api", api)
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

async fn authenticate(
    State(state): State<AppState>,
    request: Request,
    next: Next,
) -> Result<Response> {
    let authorized = request
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|value| value.as_bytes().strip_prefix(b"Bearer "))
        .is_some_and(|token| bool::from(token.ct_eq(state.api_token.as_bytes())));
    if authorized {
        Ok(next.run(request).await)
    } else {
        Err(Error::Unauthorized)
    }
}

async fn library(State(state): State<AppState>) -> Result<Json<Library>> {
    Ok(Json(state.db.library().await?))
}

async fn create_game(
    State(state): State<AppState>,
    Json(input): Json<GameInput>,
) -> Result<(StatusCode, Json<Game>)> {
    let game = state.db.create_game(&clean_game(input)?).await?;
    Ok((StatusCode::CREATED, Json(game)))
}

async fn update_game(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(input): Json<GameInput>,
) -> Result<Json<Game>> {
    Ok(Json(state.db.update_game(id, &clean_game(input)?).await?))
}

async fn delete_game(State(state): State<AppState>, Path(id): Path<i64>) -> Result<StatusCode> {
    state.db.delete_game(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn match_game(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<MatchReport>> {
    let game = state.db.game(id).await?;
    let game = match matching::auto_match(&state.integrations, &game.data).await? {
        Some(found) => {
            let mut input = game.data;
            found.apply_to(&mut input);
            Some(state.db.update_game(id, &input).await?)
        }
        None => None,
    };
    Ok(Json(MatchReport { game }))
}

async fn achievements(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<AchievementReport>> {
    state.db.game(id).await?;
    let linked = state.db.platform_games_of(id).await?;
    Ok(Json(state.integrations.achievements(&linked).await))
}

/// Looks the times up again. When nothing is found, the times already known stay.
async fn find_time_to_beat(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Game>> {
    let game = state.db.game(id).await?;
    match matching::time_to_beat(&state.integrations, &game.data).await? {
        Some(times) => Ok(Json(state.db.set_time_to_beat(id, &times).await?)),
        None => Ok(Json(game)),
    }
}

async fn create_finished(
    State(state): State<AppState>,
    Json(input): Json<FinishedInput>,
) -> Result<(StatusCode, Json<FinishedEntry>)> {
    let entry = state.db.create_finished(&clean_finished(input)?).await?;
    Ok((StatusCode::CREATED, Json(entry)))
}

async fn update_finished(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(input): Json<FinishedInput>,
) -> Result<Json<FinishedEntry>> {
    let input = clean_finished(input)?;
    Ok(Json(state.db.update_finished(id, &input).await?))
}

async fn delete_finished(State(state): State<AppState>, Path(id): Path<i64>) -> Result<StatusCode> {
    state.db.delete_finished(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn import_csv(State(state): State<AppState>, content: String) -> Result<Json<ImportReport>> {
    Ok(Json(importer::import_csv(&state.db, &content).await?))
}

async fn integrations(State(state): State<AppState>) -> Json<IntegrationStatus> {
    Json(state.integrations.status())
}

#[derive(Deserialize)]
struct SearchParams {
    provider: Provider,
    q: String,
}

async fn search(
    State(state): State<AppState>,
    Query(params): Query<SearchParams>,
) -> Result<Json<Vec<SearchResult>>> {
    let query = params.q.trim();
    if query.is_empty() {
        return Ok(Json(vec![]));
    }
    let results = state.integrations.search(params.provider, query).await?;
    Ok(Json(results))
}

#[derive(Deserialize)]
struct ArtworkParams {
    kind: ArtworkKind,
    title: String,
    steam_app_id: Option<i64>,
}

async fn artwork(
    State(state): State<AppState>,
    Query(params): Query<ArtworkParams>,
) -> Result<Json<Vec<Artwork>>> {
    let images = state
        .integrations
        .artwork(params.kind, &params.title, params.steam_app_id)
        .await?;
    Ok(Json(images))
}

/// More than any catalogue holds, and still a few requests to the store.
const MAX_PRICED_APPS: usize = 2000;

async fn steam_prices(
    State(state): State<AppState>,
    Json(app_ids): Json<Vec<i64>>,
) -> Result<Json<Vec<StorePrice>>> {
    if app_ids.len() > MAX_PRICED_APPS {
        return Err(Error::Invalid(format!(
            "at most {MAX_PRICED_APPS} apps per request"
        )));
    }
    Ok(Json(state.integrations.steam_prices(&app_ids).await?))
}

async fn sync_platform(
    State(state): State<AppState>,
    Path(platform): Path<Platform>,
) -> Result<Json<SyncReport>> {
    let AccountGames {
        games,
        wishlist_error,
        family_error,
    } = state.integrations.account_games(platform).await?;
    state
        .db
        .replace_platform_games(
            platform,
            &games,
            wishlist_error.is_some(),
            family_error.is_some(),
        )
        .await?;
    let links = matching::recognize(platform, &state.db.library().await?);
    state.db.link_recognized(&links).await?;
    Ok(Json(SyncReport {
        total: games.len(),
        wishlist_error,
        family_error,
    }))
}

async fn add_platform_game(
    State(state): State<AppState>,
    Json(request): Json<AddPlatformGame>,
) -> Result<Json<Game>> {
    let found = state
        .db
        .platform_game(request.platform, &request.external_id)
        .await?;
    let game = match request.game_id {
        Some(id) => state.db.game(id).await?,
        None => {
            let mut input = GameInput {
                title: found.name,
                status: request.status,
                platform: found.system,
                started_on: found
                    .started_on
                    .filter(|_| request.status == Some(GameStatus::Playing)),
                ..Default::default()
            };
            match request.platform {
                Platform::Steam => {
                    let app_id = request.external_id.parse().ok();
                    input.steam_app_id = app_id;
                    // Metadata is a bonus: adding the game must work while the store is down.
                    if let Some(id) = app_id
                        && let Ok(Some(details)) = state.integrations.steam_app(id).await
                    {
                        details.apply_to(&mut input);
                    }
                }
                Platform::Playstation => input.cover_url = found.image_url,
                Platform::Vndb => {
                    input.cover_url = found.image_url;
                    input.cover_explicit = found.image_explicit;
                    input.vndb_id = Some(request.external_id.clone());
                    if let Ok(Some(details)) =
                        state.integrations.visual_novel(&request.external_id).await
                    {
                        details.apply_to(&mut input);
                    }
                }
            }
            state.db.create_game(&clean_game(input)?).await?
        }
    };
    state
        .db
        .link_platform_game(&LinkPlatformGame {
            platform: request.platform,
            external_id: request.external_id,
            game_id: Some(game.id),
            finished_id: None,
        })
        .await?;
    Ok(Json(game))
}

async fn link_platform_game(
    State(state): State<AppState>,
    Json(link): Json<LinkPlatformGame>,
) -> Result<Json<PlatformGame>> {
    Ok(Json(state.db.link_platform_game(&link).await?))
}

async fn hide_platform_game(
    State(state): State<AppState>,
    Json(request): Json<HidePlatformGame>,
) -> Result<Json<PlatformGame>> {
    Ok(Json(state.db.hide_platform_game(&request).await?))
}

fn clean_game(mut input: GameInput) -> Result<GameInput> {
    input.title = input.title.trim().to_owned();
    if input.title.is_empty() {
        return Err(Error::Invalid("title must not be empty".into()));
    }
    for url in [&input.cover_url, &input.hero_url].into_iter().flatten() {
        if !url.starts_with("https://") {
            return Err(Error::Invalid("image URLs must use https".into()));
        }
    }
    input.platform = clean_text(input.platform);
    input.developer = clean_text(input.developer);
    input.summary = clean_text(input.summary);
    Ok(input)
}

fn clean_finished(mut input: FinishedInput) -> Result<FinishedInput> {
    if let (Some(start), Some(finish)) = (input.started_on, input.finished_on)
        && finish < start
    {
        return Err(Error::Invalid(
            "the finish date is before the start date".into(),
        ));
    }
    if input
        .rating
        .is_some_and(|rating| !(1..=10).contains(&rating))
    {
        return Err(Error::Invalid("rating must be between 1 and 10".into()));
    }
    input.platform = clean_text(input.platform);
    Ok(input)
}

fn clean_text(value: Option<String>) -> Option<String> {
    value
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
}
