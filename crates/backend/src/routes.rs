//! The API the desktop speaks. The router is served in memory, never on a socket: the requests
//! are built and answered inside the app, which keeps the HTTP shape the tests drive.

use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, PoisonError, RwLock},
};

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Path, Query, State},
    http::StatusCode,
    routing::{delete, get, post, put},
};
use chrono::{TimeDelta, Utc};
use serde::Deserialize;
use uroboros_shared::{
    AccountArtwork, AccountFriends, AccountProfile, AchievementReport, AddPlatformGame, Artwork,
    ArtworkGame, ArtworkKind, ArtworkSource, BACKUP_VERSION, Backup, BoxArt, Collection,
    CollectionInput, FinishedEntry, FinishedInput, FriendOwner, GalleryImage, GalleryInput,
    GalleryNote, Game, GameInput, GameStatus, HidePlatformGame, IntegrationStatus, Library,
    LinkPlatformGame, LogoPlace, MatchReport, NewsItem, PageArt, Platform, PlatformGame, Provider,
    SearchResult, Showcase, StorePrice, SyncReport, Translation, TranslationRequest,
};

use crate::{
    config::Credentials,
    db::Db,
    error::{Error, Result},
    integrations::{Endpoints, Integrations},
    matching, showcase, sync,
};

const MAX_BODY_BYTES: usize = 2 * 1024 * 1024;
/// A backup carries every account game, which outgrows the usual limit.
const MAX_BACKUP_BYTES: usize = 64 * 1024 * 1024;

#[derive(Clone)]
pub struct AppState {
    pub db: Db,
    pub providers: Providers,
    pub syncs: sync::Running,
    pub boxes_read: tokio::sync::watch::Sender<sync::BoxIndex>,
}

impl AppState {
    /// The clients as the settings were when this was called. A request keeps the ones it
    /// started with even if the user saves other settings meanwhile.
    pub fn integrations(&self) -> Arc<Integrations> {
        self.providers.current()
    }
}

/// The clients of the providers, rebuilt whenever the user saves their settings.
#[derive(Clone)]
pub struct Providers {
    current: Arc<RwLock<Arc<Integrations>>>,
    endpoints: Endpoints,
}

impl Providers {
    pub fn new(credentials: Credentials, endpoints: Endpoints) -> Result<Self> {
        let integrations = Integrations::new(credentials, endpoints.clone())?;
        Ok(Self {
            current: Arc::new(RwLock::new(Arc::new(integrations))),
            endpoints,
        })
    }

    pub fn current(&self) -> Arc<Integrations> {
        self.current
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Starts over with other credentials. What the old clients kept, such as sign-ins and the
    /// friends read a moment ago, goes with them.
    pub fn reconfigure(&self, credentials: Credentials) -> Result<()> {
        let integrations = Arc::new(Integrations::new(credentials, self.endpoints.clone())?);
        *self.current.write().unwrap_or_else(PoisonError::into_inner) = integrations;
        Ok(())
    }
}

pub fn router(state: AppState) -> Router {
    let api = Router::new()
        .route("/library", get(library))
        .route("/games", post(create_game))
        .route("/games/{id}", put(update_game).delete(delete_game))
        .route("/games/notes", delete(clear_notes))
        .route("/games/{id}/match", post(match_game))
        .route("/games/{id}/time-to-beat", post(find_time_to_beat))
        .route("/games/{id}/achievements", get(achievements))
        .route("/games/{id}/showcase", get(game_showcase))
        .route("/collections", post(create_collection))
        .route(
            "/collections/{id}",
            put(rename_collection).delete(delete_collection),
        )
        .route(
            "/collections/{id}/games/{game_id}",
            put(add_to_collection).delete(remove_from_collection),
        )
        .route("/up-next", put(set_up_next))
        .route("/games/{id}/gallery", post(add_gallery_image))
        .route(
            "/gallery/{id}",
            put(set_gallery_note).delete(delete_gallery_image),
        )
        .route("/finished", post(create_finished))
        .route("/finished/{id}", put(update_finished))
        .route("/finished/notes", delete(clear_reviews))
        .route("/finished/{id}", delete(delete_finished))
        .route("/integrations", get(integrations))
        .route("/search", get(search))
        .route("/artwork", get(artwork))
        .route("/artwork/games", get(artwork_games))
        .route("/page-art", get(page_art))
        .route("/box-previews", get(box_previews))
        .route("/games/{id}/boxes", get(game_boxes))
        .route("/prices/steam", post(steam_prices))
        .route("/translations", post(translate))
        .route("/accounts/profiles", get(account_profiles))
        .route("/accounts/friends", get(account_friends))
        .route("/steam/apps/{app_id}/friends", get(friends_owning))
        .route(
            "/playstation/titles/{title_id}/friends",
            get(friends_playing),
        )
        .route("/steam/apps/{app_id}/news", get(steam_news))
        .route("/platform-games/sync/{platform}", post(sync_platform))
        .route("/platform-games/add", post(add_platform_game))
        .route("/platform-games/link", put(link_platform_game))
        .route("/platform-games/showcase", get(platform_game_showcase))
        .route(
            "/platform-games/achievements",
            get(platform_game_achievements),
        )
        .route("/platform-games/hidden", put(hide_platform_game))
        .route("/platform-games/artwork", put(set_account_artwork))
        .route("/backup", get(backup))
        .route(
            "/restore",
            post(restore).layer(DefaultBodyLimit::max(MAX_BACKUP_BYTES)),
        );
    Router::new()
        .nest("/api", api)
        .layer(DefaultBodyLimit::max(MAX_BODY_BYTES))
        .with_state(state)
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

/// A collection needs a name, without the spaces around it.
fn collection_name(input: CollectionInput) -> Result<String> {
    match clean_text(Some(input.name)) {
        Some(name) => Ok(name),
        None => Err(Error::Invalid("a collection needs a name".into())),
    }
}

async fn create_collection(
    State(state): State<AppState>,
    Json(input): Json<CollectionInput>,
) -> Result<(StatusCode, Json<Collection>)> {
    let collection = state.db.create_collection(&collection_name(input)?).await?;
    Ok((StatusCode::CREATED, Json(collection)))
}

async fn rename_collection(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(input): Json<CollectionInput>,
) -> Result<Json<Collection>> {
    let name = collection_name(input)?;
    Ok(Json(state.db.rename_collection(id, &name).await?))
}

async fn delete_collection(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode> {
    state.db.delete_collection(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn add_to_collection(
    State(state): State<AppState>,
    Path((id, game_id)): Path<(i64, i64)>,
) -> Result<Json<Collection>> {
    Ok(Json(state.db.add_to_collection(id, game_id).await?))
}

async fn remove_from_collection(
    State(state): State<AppState>,
    Path((id, game_id)): Path<(i64, i64)>,
) -> Result<Json<Collection>> {
    Ok(Json(state.db.remove_from_collection(id, game_id).await?))
}

async fn add_gallery_image(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(input): Json<GalleryInput>,
) -> Result<(StatusCode, Json<GalleryImage>)> {
    if !input.is_valid() {
        return Err(Error::Invalid("not an image of the gallery".into()));
    }
    let image = state.db.add_gallery_image(id, &input).await?;
    Ok((StatusCode::CREATED, Json(image)))
}

async fn set_gallery_note(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Json(input): Json<GalleryNote>,
) -> Result<Json<GalleryImage>> {
    let image = state.db.set_gallery_note(id, input.note.trim()).await?;
    Ok(Json(image))
}

async fn delete_gallery_image(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<StatusCode> {
    state.db.delete_gallery_image(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The whole queue at once: adding, taking out and moving a game are all a new order.
async fn set_up_next(
    State(state): State<AppState>,
    Json(games): Json<Vec<i64>>,
) -> Result<Json<Vec<i64>>> {
    if let Some(game) = repeated(&games) {
        return Err(Error::Invalid(format!("game {game} is in the queue twice")));
    }
    Ok(Json(state.db.set_up_next(&games).await?))
}

fn repeated(games: &[i64]) -> Option<i64> {
    let mut seen = HashSet::new();
    games.iter().copied().find(|game| !seen.insert(*game))
}

async fn match_game(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<MatchReport>> {
    let game = state.db.game(id).await?;
    let game = match matching::auto_match(&state.integrations(), &game.data).await? {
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
    Ok(Json(state.integrations().achievements(&linked).await))
}

async fn game_showcase(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Showcase>> {
    let game = state.db.game(id).await?;
    let linked = state.db.platform_games_of(id).await?;
    let found = showcase::of_game(&state.integrations(), &game.data, &linked).await?;
    Ok(Json(found))
}

#[derive(Deserialize)]
struct PlatformGameParams {
    platform: Platform,
    external_id: String,
}

async fn platform_game_showcase(
    State(state): State<AppState>,
    Query(params): Query<PlatformGameParams>,
) -> Result<Json<Showcase>> {
    let game = state
        .db
        .platform_game(params.platform, &params.external_id)
        .await?;
    let found = showcase::of_account_game(&state.integrations(), &game).await?;
    Ok(Json(found))
}

/// Those of one account, for a game that is not in the catalogue.
async fn platform_game_achievements(
    State(state): State<AppState>,
    Query(params): Query<PlatformGameParams>,
) -> Result<Json<AchievementReport>> {
    let game = (state.db)
        .platform_game(params.platform, &params.external_id)
        .await?;
    Ok(Json(state.integrations().achievements(&[game]).await))
}

/// Looks the times up again. When nothing is found, the times already known stay.
async fn find_time_to_beat(
    State(state): State<AppState>,
    Path(id): Path<i64>,
) -> Result<Json<Game>> {
    let game = state.db.game(id).await?;
    match matching::time_to_beat(&state.integrations(), &game.data).await? {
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

async fn clear_reviews(State(state): State<AppState>) -> Result<StatusCode> {
    state.db.clear_reviews().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn clear_notes(State(state): State<AppState>) -> Result<StatusCode> {
    state.db.clear_notes().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn integrations(State(state): State<AppState>) -> Json<IntegrationStatus> {
    Json(state.integrations().status())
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
    let results = state.integrations().search(params.provider, query).await?;
    Ok(Json(results))
}

#[derive(Deserialize)]
struct ArtworkGameParams {
    #[serde(default)]
    source: ArtworkSource,
    title: String,
}

async fn artwork_games(
    State(state): State<AppState>,
    Query(params): Query<ArtworkGameParams>,
) -> Result<Json<Vec<ArtworkGame>>> {
    let title = params.title.trim();
    if title.is_empty() {
        return Ok(Json(vec![]));
    }
    let games = state
        .integrations()
        .artwork_games(params.source, title)
        .await?;
    Ok(Json(games))
}

#[derive(Deserialize)]
struct ArtworkParams {
    #[serde(default)]
    source: ArtworkSource,
    kind: ArtworkKind,
    /// One of those `artwork/games` found.
    game: Option<i64>,
    title: String,
    steam_app_id: Option<i64>,
}

async fn artwork(
    State(state): State<AppState>,
    Query(params): Query<ArtworkParams>,
) -> Result<Json<Vec<Artwork>>> {
    let images = state
        .integrations()
        .artwork(
            params.source,
            params.kind,
            params.game,
            &params.title,
            params.steam_app_id,
        )
        .await?;
    Ok(Json(images))
}

/// A game as Steam or SteamGridDB finds it.
#[derive(Deserialize)]
struct PageArtParams {
    title: String,
    steam_app_id: Option<i64>,
}

impl PageArtParams {
    /// What is found for it is kept under this. Empty for a title of nothing but symbols.
    fn key(&self) -> String {
        match self.steam_app_id {
            Some(id) => format!("steam:{id}"),
            None => matching::normalize(&self.title),
        }
    }
}

/// How long the logo and the banner of a game are good for: the addresses of Steam change with its
/// art, and SteamGridDB gets more.
const PAGE_ART_FOR: TimeDelta = TimeDelta::days(30);

/// The logo and the banner for the page of a game the user gave none.
async fn page_art(
    State(state): State<AppState>,
    Query(params): Query<PageArtParams>,
) -> Result<Json<PageArt>> {
    let game = params.key();
    if game.is_empty() {
        return Ok(Json(PageArt::default()));
    }
    let known = state.db.page_art(&game).await?;
    if let Some((art, looked_at)) = &known
        && *looked_at > Utc::now() - PAGE_ART_FOR
    {
        return Ok(Json(art.clone()));
    }
    let found = (state.integrations())
        .page_art(&params.title, params.steam_app_id)
        .await;
    if !found.is_whole {
        // What was known before says more than half an answer, which is asked for again.
        return Ok(Json(known.map_or(found.art, |(art, _)| art)));
    }
    state.db.save_page_art(&game, &found.art).await?;
    Ok(Json(found.art))
}

/// Resolve the cube for the whole catalogue locally, without downloading
/// pictures or contacting a provider. Other editions wait for the game page.
async fn box_previews(State(state): State<AppState>) -> Result<Json<HashMap<i64, BoxArt>>> {
    let mut previews = HashMap::new();
    let mut titles = Vec::new();
    let mut games = Vec::new();
    for game in state.db.box_candidates().await? {
        if let Some(cached) = game.cached {
            previews.insert(game.id, cached.0);
        } else {
            titles.extend(
                matching::titles(&game.title)
                    .into_iter()
                    .map(|t| (game.id, t)),
            );
            games.push(game);
        }
    }
    let mut found = state.db.boxed_games(&titles).await?;
    for game in games {
        let Some(editions) = found.remove(&game.id) else {
            continue;
        };
        let data = GameInput {
            title: game.title,
            platform: game.platform,
            release_date: game.release_date,
            ..Default::default()
        };
        if let Some(first) = matching::boxes(&data, editions).into_iter().next() {
            previews.insert(game.id, first);
        }
    }
    Ok(Json(previews))
}

#[derive(Deserialize)]
struct BoxParams {
    /// The id on VNDB of the visual novel the game is.
    novel: Option<String>,
}

/// The boxes a game was sold in, the best first. Those of VNDB come before: they are of that very
/// novel, while LaunchBox goes by the title.
async fn game_boxes(
    State(state): State<AppState>,
    Path(id): Path<i64>,
    Query(params): Query<BoxParams>,
) -> Result<Json<Vec<BoxArt>>> {
    let game = state.db.game(id).await?.data;
    let titles: Vec<_> = matching::titles(&game.title)
        .into_iter()
        .map(|t| (id, t))
        .collect();
    let editions = state
        .db
        .boxed_games(&titles)
        .await?
        .remove(&id)
        .unwrap_or_default();
    let found = matching::boxes(&game, editions);
    let of_novel = match params.novel {
        Some(novel) => novel_boxes(&state, &novel).await,
        None => Ok(vec![]),
    };
    match of_novel {
        Ok(boxes) => Ok(Json(boxes.into_iter().chain(found).collect())),
        Err(error) if found.is_empty() => Err(error),
        Err(error) => {
            tracing::warn!(%error, "the boxes of a visual novel could not be read");
            Ok(Json(found))
        }
    }
}

async fn novel_boxes(state: &AppState, novel: &str) -> Result<Vec<BoxArt>> {
    let known = state.db.novel_boxes(novel).await?;
    if let Some((boxes, looked_at)) = &known
        && *looked_at > Utc::now() - PAGE_ART_FOR
    {
        return Ok(boxes.clone());
    }
    let boxes = match state.integrations().novel_boxes(novel).await {
        Ok(boxes) => boxes,
        // An old answer is better than none.
        Err(error) => return known.map(|(boxes, _)| boxes).ok_or(error),
    };
    state.db.save_novel_boxes(novel, &boxes).await?;
    Ok(boxes)
}

async fn steam_news(
    State(state): State<AppState>,
    Path(app_id): Path<i64>,
) -> Result<Json<Vec<NewsItem>>> {
    Ok(Json(state.integrations().steam_news(app_id).await?))
}

/// More than any catalogue holds, and still a few requests to the store.
const MAX_PRICED_APPS: usize = 2000;

async fn account_profiles(State(state): State<AppState>) -> Json<Vec<AccountProfile>> {
    Json(state.integrations().profiles().await)
}

async fn account_friends(State(state): State<AppState>) -> Json<Vec<AccountFriends>> {
    Json(state.integrations().friends().await)
}

/// The PlayStation friends who played a title. Nothing about them is kept but in memory.
async fn friends_playing(
    State(state): State<AppState>,
    Path(title_id): Path<String>,
) -> Result<Json<Vec<FriendOwner>>> {
    Ok(Json(state.integrations().friends_playing(&title_id).await?))
}

/// The Steam friends who own an app. Nothing about them is kept but in memory.
async fn friends_owning(
    State(state): State<AppState>,
    Path(app_id): Path<i64>,
) -> Result<Json<Vec<FriendOwner>>> {
    Ok(Json(state.integrations().friends_owning(app_id).await?))
}

/// Longer than any description, and well under what the translator takes at once.
const MAX_TRANSLATED: usize = 20_000;

/// Each text goes to the translator once. Asking again, or for a cached translation only, costs
/// nothing of its quota.
async fn translate(
    State(state): State<AppState>,
    Json(request): Json<TranslationRequest>,
) -> Result<Json<Option<Translation>>> {
    let text = request.text.trim();
    if text.is_empty() {
        return Err(Error::Invalid("there is no text to translate".into()));
    }
    if text.chars().count() > MAX_TRANSLATED {
        return Err(Error::Invalid(format!(
            "the text is longer than {MAX_TRANSLATED} characters"
        )));
    }
    if let Some(found) = state.db.translation(text).await? {
        return Ok(Json(Some(Translation { text: found })));
    }
    if request.cached_only {
        return Ok(Json(None));
    }
    let translated = state.integrations().translate(text).await?;
    state.db.save_translation(text, &translated).await?;
    Ok(Json(Some(Translation { text: translated })))
}

async fn steam_prices(
    State(state): State<AppState>,
    Json(app_ids): Json<Vec<i64>>,
) -> Result<Json<Vec<StorePrice>>> {
    if app_ids.len() > MAX_PRICED_APPS {
        return Err(Error::Invalid(format!(
            "at most {MAX_PRICED_APPS} apps per request"
        )));
    }
    Ok(Json(state.integrations().steam_prices(&app_ids).await?))
}

async fn sync_platform(
    State(state): State<AppState>,
    Path(platform): Path<Platform>,
) -> Result<Json<SyncReport>> {
    Ok(Json(sync::account(&state, platform).await?))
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
                        && let Ok(Some(details)) = state.integrations().steam_app(id).await
                    {
                        details.apply_to(&mut input);
                    }
                }
                Platform::Playstation => input.cover_url = found.image_url,
                Platform::Vndb => {
                    input.cover_url = found.image_url;
                    input.cover_explicit = found.image_explicit;
                    input.vndb_id = Some(request.external_id.clone());
                    if let Ok(Some(details)) = state
                        .integrations()
                        .visual_novel(&request.external_id)
                        .await
                    {
                        details.apply_to(&mut input);
                    }
                }
            }
            // The images the user gave it in the account come along.
            let chosen = found.artwork;
            if chosen.cover_url.is_some() {
                input.cover_url = chosen.cover_url;
                input.cover_explicit = chosen.cover_explicit;
            }
            input.hero_url = chosen.hero_url.or(input.hero_url);
            input.logo_url = chosen.logo_url;
            input.logo_place = chosen.logo_place;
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

async fn set_account_artwork(
    State(state): State<AppState>,
    Json(request): Json<AccountArtwork>,
) -> Result<Json<PlatformGame>> {
    let artwork = &request.artwork;
    check_images([&artwork.cover_url, &artwork.hero_url, &artwork.logo_url].map(Option::as_ref))?;
    check_logo(artwork.logo_place)?;
    Ok(Json(state.db.set_account_artwork(&request).await?))
}

fn check_logo(place: Option<LogoPlace>) -> Result<()> {
    match place.is_none_or(|place| LogoPlace::SIZES.contains(&place.size)) {
        true => Ok(()),
        false => Err(Error::Invalid("the logo is too small or too large".into())),
    }
}

fn check_images<const N: usize>(urls: [Option<&String>; N]) -> Result<()> {
    match urls
        .into_iter()
        .flatten()
        .all(|url| url.starts_with("https://"))
    {
        true => Ok(()),
        false => Err(Error::Invalid("image URLs must use https".into())),
    }
}

fn clean_game(mut input: GameInput) -> Result<GameInput> {
    input.title = input.title.trim().to_owned();
    if input.title.is_empty() {
        return Err(Error::Invalid("title must not be empty".into()));
    }
    check_images([&input.cover_url, &input.hero_url, &input.logo_url].map(Option::as_ref))?;
    if let Some(art) = &input.box_art {
        let [spine, back, disc, cart_front, cart_back] = [
            &art.spine,
            &art.back,
            &art.disc,
            &art.cart_front,
            &art.cart_back,
        ]
        .map(|side| side.as_ref().map(|side| &side.url));
        check_images([
            Some(&art.front.url),
            spine,
            back,
            disc,
            cart_front,
            cart_back,
        ])?;
    }
    check_logo(input.logo_place)?;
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
    input.played_on = clean_text(input.played_on);
    Ok(input)
}

fn clean_text(value: Option<String>) -> Option<String> {
    value
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
}

async fn backup(State(state): State<AppState>) -> Result<Json<Backup>> {
    Ok(Json(state.db.backup().await?))
}

/// Replaces the whole catalogue. Only the user asks for it, so it may write the finished
/// games like any other edit of theirs.
async fn restore(State(state): State<AppState>, Json(backup): Json<Backup>) -> Result<StatusCode> {
    check_backup(&backup)?;
    state.db.restore(&backup).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Rejects a backup the database would refuse, with a reason instead of a database error.
fn check_backup(backup: &Backup) -> Result<()> {
    let invalid = |message: String| Err(Error::Invalid(message));
    if backup.version > BACKUP_VERSION {
        return invalid(format!(
            "the backup is version {}, this app reads up to {BACKUP_VERSION}",
            backup.version
        ));
    }
    let valid_rating = |rating: Option<u8>| rating.is_none_or(|r| (1..=10).contains(&r));

    let mut games = HashSet::new();
    for game in &backup.games {
        if !games.insert(game.id) {
            return invalid(format!("game {} appears twice", game.id));
        }
        if game.data.title.trim().is_empty() {
            return invalid(format!("game {} has no title", game.id));
        }
    }
    let mut finished = HashMap::new();
    for entry in &backup.finished {
        if finished.insert(entry.id, entry.data.game_id).is_some() {
            return invalid(format!("finished entry {} appears twice", entry.id));
        }
        if !games.contains(&entry.data.game_id) {
            return invalid(format!("finished entry {} has no game", entry.id));
        }
        if !valid_rating(entry.data.rating) {
            return invalid(format!("finished entry {} has an invalid rating", entry.id));
        }
    }
    let mut accounts = HashSet::new();
    for game in &backup.platform_games {
        let key = (game.platform, game.external_id.as_str());
        let name = format!("{} game {}", game.platform.as_str(), game.external_id);
        if !accounts.insert(key) {
            return invalid(format!("{name} appears twice"));
        }
        if game.game_id.is_some_and(|id| !games.contains(&id)) {
            return invalid(format!("{name} is linked to a missing game"));
        }
        if game
            .finished_id
            .is_some_and(|id| finished.get(&id) != game.game_id.as_ref())
        {
            return invalid(format!("{name} is linked to a playthrough of another game"));
        }
        if !valid_rating(game.rating) {
            return invalid(format!("{name} has an invalid rating"));
        }
    }
    let mut hidden = HashSet::new();
    for game in &backup.hidden_platform_games {
        if !hidden.insert((game.platform, game.external_id.as_str())) {
            return invalid(format!(
                "hidden {} game {} appears twice",
                game.platform.as_str(),
                game.external_id
            ));
        }
    }
    let mut artwork = HashSet::new();
    for given in &backup.account_artwork {
        if !artwork.insert((given.platform, given.external_id.as_str())) {
            return invalid(format!(
                "the images of {} game {} appear twice",
                given.platform.as_str(),
                given.external_id
            ));
        }
    }
    let (mut collections, mut names) = (HashSet::new(), HashSet::new());
    for collection in &backup.collections {
        if !collections.insert(collection.id) {
            return invalid(format!("collection {} appears twice", collection.id));
        }
        if collection.name.trim().is_empty() {
            return invalid(format!("collection {} has no name", collection.id));
        }
        // As the database tells names apart: without regard to the case of ASCII letters.
        if !names.insert(collection.name.to_ascii_lowercase()) {
            return invalid(format!("two collections are named {}", collection.name));
        }
        let mut members = HashSet::new();
        for game in &collection.game_ids {
            if !games.contains(game) || !members.insert(*game) {
                return invalid(format!(
                    "collection {} names game {game} twice or a missing one",
                    collection.id
                ));
            }
        }
    }
    if let Some(game) = repeated(&backup.up_next) {
        return invalid(format!("game {game} is in the queue twice"));
    }
    if let Some(game) = backup.up_next.iter().find(|game| !games.contains(game)) {
        return invalid(format!("the queue names game {game}, which is missing"));
    }
    let mut images = HashSet::new();
    for image in &backup.gallery {
        if !images.insert(image.id) {
            return invalid(format!("gallery image {} appears twice", image.id));
        }
        if !games.contains(&image.game_id) {
            return invalid(format!("gallery image {} has no game", image.id));
        }
        let named = GalleryInput {
            hash: image.hash.clone(),
            format: image.format.clone(),
        };
        if !named.is_valid() {
            return invalid(format!("gallery image {} names no file", image.id));
        }
    }
    Ok(())
}
