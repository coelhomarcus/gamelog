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
    AccountArtwork, AccountFriends, AccountProfile, AchievementReport, AddPlatformGame, Artwork,
    ArtworkGame, ArtworkKind, ArtworkSource, DownloadLink, ErrorBody, FinishedEntry, FinishedInput,
    FriendOwner, Game, GameInput, HidePlatformGame, IntegrationStatus, Library, LinkPlatformGame,
    MatchReport, NewsItem, PageArt, Platform, PlatformGame, PlaySession, PlaySessionInput,
    Provider, SearchResult, Showcase, Store, StoreFile, StoreFileId, StorePrice, StoreSearch,
    StoreShelf, SyncReport, Translation, TranslationRequest, TrendingGame,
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
    /// A game of a store in no account: its id there, and the name, which stands in for the page of
    /// the store when it says too little.
    Store(Store, String, String),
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

    pub async fn delete_finished(&self, id: i64) -> ApiResult<()> {
        self.delete(&format!("finished/{id}")).await
    }

    pub async fn record_session(&self, input: PlaySessionInput) -> ApiResult<PlaySession> {
        self.with_body(Method::POST, "sessions", &input).await
    }

    pub async fn delete_session(&self, id: i64) -> ApiResult<()> {
        self.delete(&format!("sessions/{id}")).await
    }

    /// The files of a game bought on JAST Store.
    pub async fn store_files(self, game_id: String) -> ApiResult<Vec<StoreFile>> {
        self.get(&format!("jast/games/{game_id}/files")).await
    }

    /// Where to download a file from. The store counts it as downloaded.
    pub async fn store_link(&self, file: StoreFileId) -> ApiResult<DownloadLink> {
        self.with_body(Method::POST, "jast/link", &file).await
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

    /// The icon to show a game with in a list, when no store gives it one.
    pub async fn icon(self, title: String, steam_app_id: Option<i64>) -> ApiResult<Option<String>> {
        let mut request = self
            .request(Method::GET, "icon")?
            .query(&[("title", &title)]);
        if let Some(id) = steam_app_id {
            request = request.query(&[("steam_app_id", &id.to_string())]);
        }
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
            ArtworkKind::Icon => "icon",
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

    /// Of every account linked to a game of the catalogue, or of one account. A store has none.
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
            Subject::Store(..) => Ok(AchievementReport::default()),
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
            Subject::Store(store, id, name) => {
                let path = format!("stores/{}/items/{id}/showcase", store.as_str());
                let request = self.request(Method::GET, &path)?.query(&[("name", &name)]);
                self.decode(request).await
            }
        }
    }

    /// The Steam friends who own an app, and how long each played it.
    pub async fn friends_owning(self, app_id: i64) -> ApiResult<Vec<FriendOwner>> {
        self.get(&format!("steam/apps/{app_id}/friends")).await
    }

    /// The games the Steam friends played most in the last two weeks.
    pub async fn friends_trending(self) -> ApiResult<Vec<TrendingGame>> {
        self.get("steam/friends/trending").await
    }

    /// What a store shows, without the games the user already has.
    pub async fn store_shelves(self, store: Store) -> ApiResult<Vec<StoreShelf>> {
        self.get(&format!("stores/{}", store.as_str())).await
    }

    /// What JAST Store sells by that name, and which of it the user bought.
    pub async fn jast_search(self, phrase: String) -> ApiResult<StoreSearch> {
        let request = self
            .request(Method::GET, "jast/search")?
            .query(&[("q", &phrase)]);
        self.decode(request).await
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

    pub async fn set_account_artwork(&self, request: AccountArtwork) -> ApiResult<PlatformGame> {
        self.with_body(Method::PUT, "platform-games/artwork", &request)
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
