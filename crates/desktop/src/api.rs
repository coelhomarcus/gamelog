//! The way to the catalogue and the providers, which run inside the app.
//!
//! The backend keeps the routes of the server it once was, answered in memory: no socket, no
//! token. Its database and HTTP clients need Tokio while GPUI has its own executor, so requests run
//! on a private runtime and GPUI tasks await their `JoinHandle`.

use std::{future::Future, sync::OnceLock};

use reqwest::Url;
use serde::{Serialize, de::DeserializeOwned};
use tokio::{runtime::Runtime, task::JoinHandle};
use uroboros_backend::{
    Backend,
    http::{Method, Request, StatusCode, header},
};
use uroboros_shared::{
    AccountFriends, AccountProfile, AchievementReport, AddPlatformGame, Artwork, ArtworkGame,
    ArtworkKind, ArtworkSource, BoxArt, Collection, CollectionInput, ErrorBody, FinishedEntry,
    FinishedInput, FriendOwner, GalleryImage, GalleryInput, GalleryNote, Game, GameInput,
    HidePlatformGame, IntegrationStatus, Library, LinkPlatformGame, MatchReport, NewsItem, PageArt,
    Platform, PlatformGame, Provider, SearchResult, Showcase, StorePrice, SyncReport, Translation,
    TranslationRequest,
};

pub type ApiResult<T> = Result<T, ApiError>;

/// Messages are shown to the user, hence the Portuguese.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ApiError {
    #[error("Esse item não existe mais. Atualize a lista.")]
    NotFound,
    #[error("Integração sem credenciais: {0}. Configure em Configurações > Integrações.")]
    NotConfigured(String),
    #[error("O serviço externo falhou: {0}")]
    Upstream(String),
    #[error("Os dados não foram aceitos: {0}")]
    Rejected(String),
    #[error("Erro inesperado: {0}")]
    Other(String),
}

pub fn runtime() -> &'static Runtime {
    static RUNTIME: OnceLock<Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("the Tokio runtime must start")
    })
}

/// A game to present: of the catalogue, or of an account by its id there.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Subject {
    Game(i64),
    Account(Platform, String),
}

#[derive(Clone)]
pub struct Api {
    backend: Backend,
}

/// One request being put together, as reqwest would.
struct Call {
    method: Method,
    url: Url,
    body: Option<String>,
}

impl Call {
    fn query(mut self, pairs: &[(&str, &str)]) -> Self {
        self.url.query_pairs_mut().extend_pairs(pairs);
        self
    }

    fn json(mut self, body: &impl Serialize) -> ApiResult<Self> {
        self.body = Some(serde_json::to_string(body).map_err(|e| ApiError::Other(e.to_string()))?);
        Ok(self)
    }

    fn body(mut self, body: String) -> Self {
        self.body = Some(body);
        self
    }
}

impl Api {
    pub fn new(backend: Backend) -> Self {
        Self { backend }
    }

    pub fn backend(&self) -> &Backend {
        &self.backend
    }
    /// Runs `request` on the Tokio runtime.
    pub fn spawn<T, F>(&self, request: impl FnOnce(Self) -> F) -> JoinHandle<ApiResult<T>>
    where
        T: Send + 'static,
        F: Future<Output = ApiResult<T>> + Send + 'static,
    {
        runtime().spawn(request(self.clone()))
    }

    pub async fn library(self) -> ApiResult<Library> {
        self.get("library").await
    }

    pub async fn integrations(self) -> ApiResult<IntegrationStatus> {
        self.get("integrations").await
    }

    pub async fn create_game(&self, input: GameInput) -> ApiResult<Game> {
        self.with_body(Method::POST, "games", &input).await
    }

    pub async fn update_game(&self, id: i64, input: GameInput) -> ApiResult<Game> {
        self.with_body(Method::PUT, &format!("games/{id}"), &input)
            .await
    }

    pub async fn delete_game(&self, id: i64) -> ApiResult<()> {
        self.delete(&format!("games/{id}")).await
    }

    pub async fn match_game(&self, id: i64) -> ApiResult<MatchReport> {
        self.post(&format!("games/{id}/match")).await
    }

    /// The game with the times the server found. Without them when nothing was found.
    pub async fn find_time_to_beat(&self, id: i64) -> ApiResult<Game> {
        self.post(&format!("games/{id}/time-to-beat")).await
    }

    pub async fn create_finished(&self, input: FinishedInput) -> ApiResult<FinishedEntry> {
        self.with_body(Method::POST, "finished", &input).await
    }

    pub async fn update_finished(&self, id: i64, input: FinishedInput) -> ApiResult<FinishedEntry> {
        self.with_body(Method::PUT, &format!("finished/{id}"), &input)
            .await
    }

    pub async fn create_collection(&self, name: String) -> ApiResult<Collection> {
        let input = CollectionInput { name };
        self.with_body(Method::POST, "collections", &input).await
    }

    pub async fn rename_collection(&self, id: i64, name: String) -> ApiResult<Collection> {
        let input = CollectionInput { name };
        self.with_body(Method::PUT, &format!("collections/{id}"), &input)
            .await
    }

    pub async fn delete_collection(&self, id: i64) -> ApiResult<()> {
        self.delete(&format!("collections/{id}")).await
    }

    pub async fn add_to_collection(&self, id: i64, game_id: i64) -> ApiResult<Collection> {
        let path = format!("collections/{id}/games/{game_id}");
        self.decode(self.request(Method::PUT, &path)?).await
    }

    pub async fn remove_from_collection(&self, id: i64, game_id: i64) -> ApiResult<Collection> {
        let path = format!("collections/{id}/games/{game_id}");
        self.decode(self.request(Method::DELETE, &path)?).await
    }

    /// Names an image already in the store as one of the gallery of `game_id`.
    pub async fn add_gallery_image(
        &self,
        game_id: i64,
        input: GalleryInput,
    ) -> ApiResult<GalleryImage> {
        self.with_body(Method::POST, &format!("games/{game_id}/gallery"), &input)
            .await
    }

    pub async fn set_gallery_note(&self, id: i64, note: String) -> ApiResult<GalleryImage> {
        self.with_body(Method::PUT, &format!("gallery/{id}"), &GalleryNote { note })
            .await
    }

    pub async fn delete_gallery_image(&self, id: i64) -> ApiResult<()> {
        self.delete(&format!("gallery/{id}")).await
    }

    /// The new order of the games to play next, which may add or leave some out.
    pub async fn set_up_next(&self, games: Vec<i64>) -> ApiResult<Vec<i64>> {
        self.with_body(Method::PUT, "up-next", &games).await
    }

    pub async fn delete_finished(&self, id: i64) -> ApiResult<()> {
        self.delete(&format!("finished/{id}")).await
    }

    /// Empties the reviews of every playthrough.
    pub async fn clear_reviews(&self) -> ApiResult<()> {
        self.delete("finished/notes").await
    }

    /// Empties the notes of every game.
    pub async fn clear_notes(&self) -> ApiResult<()> {
        self.delete("games/notes").await
    }

    /// Everything in the catalogue, as the JSON of a backup file.
    pub async fn backup(self) -> ApiResult<String> {
        self.text(self.request(Method::GET, "backup")?).await
    }

    /// Replaces the whole catalogue with a backup file, passed on as it was read.
    pub async fn restore(self, backup: String) -> ApiResult<()> {
        let request = self.request(Method::POST, "restore")?.body(backup);
        self.send(request).await.map(drop)
    }

    pub async fn search(self, provider: Provider, query: String) -> ApiResult<Vec<SearchResult>> {
        let request = self
            .request(Method::GET, "search")?
            .query(&[("provider", provider.as_str()), ("q", &query)]);
        self.decode(request).await
    }

    pub async fn artwork_games(
        self,
        source: ArtworkSource,
        title: String,
    ) -> ApiResult<Vec<ArtworkGame>> {
        let request = self
            .request(Method::GET, "artwork/games")?
            .query(&[("source", artwork_source(source)), ("title", &title)]);
        self.decode(request).await
    }

    /// What to draw the top of the page of a game with, when the user chose nothing.
    pub async fn page_art(self, title: String, steam_app_id: Option<i64>) -> ApiResult<PageArt> {
        let mut request = self
            .request(Method::GET, "page-art")?
            .query(&[("title", &title)]);
        if let Some(id) = steam_app_id {
            request = request.query(&[("steam_app_id", &id.to_string())]);
        }
        self.decode(request).await
    }

    pub async fn box_previews(self) -> ApiResult<std::collections::HashMap<i64, BoxArt>> {
        self.get("box-previews").await
    }

    /// The boxes a game was sold in, the best first. `novel` is its id on VNDB.
    pub async fn game_boxes(self, id: i64, novel: Option<String>) -> ApiResult<Vec<BoxArt>> {
        let mut request = self.request(Method::GET, &format!("games/{id}/boxes"))?;
        if let Some(novel) = novel {
            request = request.query(&[("novel", &novel)]);
        }
        self.decode(request).await
    }

    pub async fn additional_boxes(self, id: i64) -> ApiResult<Vec<BoxArt>> {
        Ok(self.backend.additional_boxes(id).await)
    }

    pub async fn steam_news(self, app_id: i64) -> ApiResult<Vec<NewsItem>> {
        self.get(&format!("steam/apps/{app_id}/news")).await
    }

    pub async fn artwork(
        self,
        source: ArtworkSource,
        kind: ArtworkKind,
        game: Option<i64>,
        title: String,
        steam_app_id: Option<i64>,
    ) -> ApiResult<Vec<Artwork>> {
        let kind = match kind {
            ArtworkKind::Cover => "cover",
            ArtworkKind::Hero => "hero",
            ArtworkKind::Logo => "logo",
        };
        let mut request = self.request(Method::GET, "artwork")?.query(&[
            ("source", artwork_source(source)),
            ("kind", kind),
            ("title", &title),
        ]);
        if let Some(id) = game {
            request = request.query(&[("game", &id.to_string())]);
        }
        if let Some(id) = steam_app_id {
            request = request.query(&[("steam_app_id", &id.to_string())]);
        }
        self.decode(request).await
    }

    pub async fn sync_platform(self, platform: Platform) -> ApiResult<SyncReport> {
        self.post(&format!("platform-games/sync/{}", platform.as_str()))
            .await
    }

    pub async fn add_platform_game(self, request: AddPlatformGame) -> ApiResult<Game> {
        self.with_body(Method::POST, "platform-games/add", &request)
            .await
    }

    pub async fn link_platform_game(&self, link: LinkPlatformGame) -> ApiResult<PlatformGame> {
        self.with_body(Method::PUT, "platform-games/link", &link)
            .await
    }

    /// Of every account linked to a game of the catalogue, or of one account.
    pub async fn achievements(self, subject: Subject) -> ApiResult<AchievementReport> {
        match subject {
            Subject::Game(id) => self.get(&format!("games/{id}/achievements")).await,
            Subject::Account(platform, external_id) => {
                let request = self
                    .request(Method::GET, "platform-games/achievements")?
                    .query(&[
                        ("platform", platform.as_str()),
                        ("external_id", &external_id),
                    ]);
                self.decode(request).await
            }
        }
    }

    /// Screenshots and description of a game, from the stores that know it.
    pub async fn showcase(self, subject: Subject) -> ApiResult<Showcase> {
        match subject {
            Subject::Game(id) => self.get(&format!("games/{id}/showcase")).await,
            Subject::Account(platform, external_id) => {
                let request = self
                    .request(Method::GET, "platform-games/showcase")?
                    .query(&[
                        ("platform", platform.as_str()),
                        ("external_id", &external_id),
                    ]);
                self.decode(request).await
            }
        }
    }

    /// The Steam friends who own an app, and how long each played it.
    pub async fn friends_owning(self, app_id: i64) -> ApiResult<Vec<FriendOwner>> {
        self.get(&format!("steam/apps/{app_id}/friends")).await
    }

    /// The PlayStation friends who played a title, such as `PPSA01234_00`.
    pub async fn friends_playing(self, title_id: String) -> ApiResult<Vec<FriendOwner>> {
        self.get(&format!("playstation/titles/{title_id}/friends"))
            .await
    }

    /// Name and avatar of the connected accounts that have them.
    pub async fn account_profiles(self) -> ApiResult<Vec<AccountProfile>> {
        self.get("accounts/profiles").await
    }

    /// What the friends on the connected accounts are doing.
    pub async fn friends(self) -> ApiResult<Vec<AccountFriends>> {
        self.get("accounts/friends").await
    }

    /// The Portuguese of a text, or with `cached_only` only one made before, which is free.
    pub async fn translate(self, request: TranslationRequest) -> ApiResult<Option<Translation>> {
        self.with_body(Method::POST, "translations", &request).await
    }

    /// Prices of the apps Steam sells. Free ones are left out.
    pub async fn steam_prices(self, app_ids: Vec<i64>) -> ApiResult<Vec<StorePrice>> {
        self.with_body(Method::POST, "prices/steam", &app_ids).await
    }

    pub async fn hide_platform_game(&self, request: HidePlatformGame) -> ApiResult<PlatformGame> {
        self.with_body(Method::PUT, "platform-games/hidden", &request)
            .await
    }

    fn request(&self, method: Method, path: &str) -> ApiResult<Call> {
        // Only the path and the query reach the routes; the host is a placeholder.
        let url = Url::parse("http://uroboros.invalid/api/")
            .and_then(|base| base.join(path))
            .map_err(|e| ApiError::Other(e.to_string()))?;
        Ok(Call {
            method,
            url,
            body: None,
        })
    }

    async fn get<T: DeserializeOwned>(&self, path: &str) -> ApiResult<T> {
        self.decode(self.request(Method::GET, path)?).await
    }

    async fn post<T: DeserializeOwned>(&self, path: &str) -> ApiResult<T> {
        self.decode(self.request(Method::POST, path)?).await
    }

    async fn with_body<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: &impl Serialize,
    ) -> ApiResult<T> {
        self.decode(self.request(method, path)?.json(body)?).await
    }

    async fn delete(&self, path: &str) -> ApiResult<()> {
        self.send(self.request(Method::DELETE, path)?)
            .await
            .map(drop)
    }

    async fn decode<T: DeserializeOwned>(&self, call: Call) -> ApiResult<T> {
        let body = self.send(call).await?;
        serde_json::from_slice(&body).map_err(|e| ApiError::Other(e.to_string()))
    }

    async fn text(&self, call: Call) -> ApiResult<String> {
        let body = self.send(call).await?;
        String::from_utf8(body).map_err(|e| ApiError::Other(e.to_string()))
    }

    async fn send(&self, call: Call) -> ApiResult<Vec<u8>> {
        let target = match call.url.query() {
            Some(query) => format!("{}?{query}", call.url.path()),
            None => call.url.path().to_owned(),
        };
        let request = Request::builder()
            .method(call.method)
            .uri(target)
            .header(header::CONTENT_TYPE, "application/json")
            .body(call.body.unwrap_or_default().into())
            .map_err(|e| ApiError::Other(e.to_string()))?;
        let (status, body) = self.backend.call(request).await;
        if status.is_success() {
            return Ok(body.to_vec());
        }
        let detail = serde_json::from_slice::<ErrorBody>(&body)
            .map_or_else(|_| status.to_string(), |body| body.error);
        Err(match status {
            StatusCode::NOT_FOUND => ApiError::NotFound,
            StatusCode::CONFLICT => ApiError::NotConfigured(detail),
            StatusCode::BAD_GATEWAY => ApiError::Upstream(detail),
            StatusCode::UNPROCESSABLE_ENTITY => ApiError::Rejected(detail),
            _ => ApiError::Other(detail),
        })
    }
}

fn artwork_source(source: ArtworkSource) -> &'static str {
    match source {
        ArtworkSource::Steamgriddb => "steamgriddb",
        ArtworkSource::Rawg => "rawg",
    }
}
