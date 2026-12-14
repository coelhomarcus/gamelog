//! Client for the GameLog server.
//!
//! reqwest needs Tokio while GPUI has its own executor, so requests run on a private runtime
//! and GPUI tasks await their `JoinHandle`.

use std::{
    future::Future,
    net::IpAddr,
    sync::{Arc, OnceLock},
    time::Duration,
};

use gamelog_shared::{
    AccountFriends, AccountProfile, AchievementReport, AddPlatformGame, Artwork, ArtworkGame,
    ArtworkKind, ArtworkSource, DownloadLink, ErrorBody, FinishedEntry, FinishedInput, FriendOwner,
    Game, GameInput, HidePlatformGame, IntegrationStatus, Library, LinkPlatformGame, MatchReport,
    Platform, PlatformGame, PlaySession, PlaySessionInput, Provider, Recommendation, SearchResult,
    Showcase, StoreFile, StoreFileId, StorePrice, SyncReport, Translation, TranslationRequest,
    TrendingGame,
};
use reqwest::{Client, Method, RequestBuilder, StatusCode, Url};
use serde::{Serialize, de::DeserializeOwned};
use tokio::{runtime::Runtime, task::JoinHandle};

pub type ApiResult<T> = Result<T, ApiError>;

/// Messages are shown to the user, hence the Portuguese.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ApiError {
    #[error("O endereço do servidor é inválido. Exemplo: https://gamelog.seudominio.com")]
    BadAddress,
    #[error("Use https:// para um servidor fora da sua rede, senão o token viaja sem proteção.")]
    Insecure,
    #[error("Não foi possível conectar ao servidor.")]
    Offline,
    #[error("O servidor recusou o token. Confira o API_TOKEN.")]
    Unauthorized,
    #[error("Esse item não existe mais no servidor. Atualize a lista.")]
    NotFound,
    #[error("Integração sem credenciais no servidor: {0}")]
    NotConfigured(String),
    #[error("O serviço externo falhou: {0}")]
    Upstream(String),
    #[error("O servidor não aceitou os dados: {0}")]
    Rejected(String),
    #[error("Erro inesperado do servidor: {0}")]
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
    /// A Steam game in no account. The name stands in for the store page when it says too little.
    SteamApp(i64, String),
}

#[derive(Clone)]
pub struct Api {
    http: Client,
    base: Url,
    token: Arc<str>,
}

impl Api {
    pub fn new(server_url: &str, token: &str) -> ApiResult<Self> {
        let base = parse_server_url(server_url)?;
        let http = Client::builder()
            // Platform syncs page through a slow third party.
            .timeout(Duration::from_secs(90))
            .connect_timeout(Duration::from_secs(10))
            .build()
            .map_err(|e| ApiError::Other(e.to_string()))?;
        Ok(Self {
            http,
            base,
            token: token.into(),
        })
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

    /// The backup as the server wrote it, so that fields this build does not know survive.
    pub async fn backup(self) -> ApiResult<String> {
        send(self.request(Method::GET, "backup")?)
            .await?
            .text()
            .await
            .map_err(|e| ApiError::Other(e.without_url().to_string()))
    }

    /// Replaces the whole catalogue on the server with a backup file, sent as it was read.
    pub async fn restore(self, backup: String) -> ApiResult<()> {
        let request = self
            .request(Method::POST, "restore")?
            .header("Content-Type", "application/json")
            .body(backup);
        send(request).await.map(drop)
    }

    pub async fn search(self, provider: Provider, query: String) -> ApiResult<Vec<SearchResult>> {
        let request = self
            .request(Method::GET, "search")?
            .query(&[("provider", provider.as_str()), ("q", &query)]);
        decode(request).await
    }

    pub async fn artwork_games(
        self,
        source: ArtworkSource,
        title: String,
    ) -> ApiResult<Vec<ArtworkGame>> {
        let request = self
            .request(Method::GET, "artwork/games")?
            .query(&[("source", artwork_source(source)), ("title", &title)]);
        decode(request).await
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
            ArtworkKind::Icon => "icon",
        };
        let mut request = self.request(Method::GET, "artwork")?.query(&[
            ("source", artwork_source(source)),
            ("kind", kind),
            ("title", &title),
        ]);
        if let Some(id) = game {
            request = request.query(&[("game", id)]);
        }
        if let Some(id) = steam_app_id {
            request = request.query(&[("steam_app_id", id)]);
        }
        decode(request).await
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

    pub async fn achievements(&self, game_id: i64) -> ApiResult<AchievementReport> {
        self.get(&format!("games/{game_id}/achievements")).await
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
                decode(request).await
            }
            Subject::SteamApp(app_id, name) => {
                let request = self
                    .request(Method::GET, &format!("steam/apps/{app_id}/showcase"))?
                    .query(&[("name", &name)]);
                decode(request).await
            }
        }
    }

    /// Games to play next, from what IGDB says of the best rated ones.
    pub async fn recommendations(self) -> ApiResult<Vec<Recommendation>> {
        self.get("recommendations").await
    }

    /// The Steam friends who own an app, and how long each played it.
    pub async fn friends_owning(self, app_id: i64) -> ApiResult<Vec<FriendOwner>> {
        self.get(&format!("steam/apps/{app_id}/friends")).await
    }

    /// The games the Steam friends played most in the last two weeks.
    pub async fn friends_trending(self) -> ApiResult<Vec<TrendingGame>> {
        self.get("steam/friends/trending").await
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

    fn request(&self, method: Method, path: &str) -> ApiResult<RequestBuilder> {
        let url = self
            .base
            .join(&format!("api/{path}"))
            .map_err(|_| ApiError::BadAddress)?;
        Ok(self.http.request(method, url).bearer_auth(&self.token))
    }

    async fn get<T: DeserializeOwned>(&self, path: &str) -> ApiResult<T> {
        decode(self.request(Method::GET, path)?).await
    }

    async fn post<T: DeserializeOwned>(&self, path: &str) -> ApiResult<T> {
        decode(self.request(Method::POST, path)?).await
    }

    async fn with_body<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: &impl Serialize,
    ) -> ApiResult<T> {
        decode(self.request(method, path)?.json(body)).await
    }

    async fn delete(&self, path: &str) -> ApiResult<()> {
        send(self.request(Method::DELETE, path)?).await.map(drop)
    }
}

async fn decode<T: DeserializeOwned>(request: RequestBuilder) -> ApiResult<T> {
    send(request)
        .await?
        .json()
        .await
        .map_err(|e| ApiError::Other(e.without_url().to_string()))
}

async fn send(request: RequestBuilder) -> ApiResult<reqwest::Response> {
    let response = request.send().await.map_err(|_| ApiError::Offline)?;
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let detail = response
        .json::<ErrorBody>()
        .await
        .map_or_else(|_| status.to_string(), |body| body.error);
    Err(match status {
        StatusCode::UNAUTHORIZED => ApiError::Unauthorized,
        StatusCode::NOT_FOUND => ApiError::NotFound,
        StatusCode::CONFLICT => ApiError::NotConfigured(detail),
        StatusCode::BAD_GATEWAY => ApiError::Upstream(detail),
        StatusCode::UNPROCESSABLE_ENTITY => ApiError::Rejected(detail),
        _ => ApiError::Other(detail),
    })
}

fn parse_server_url(value: &str) -> ApiResult<Url> {
    // The trailing slash makes `Url::join` keep a path prefix.
    let mut url = Url::parse(&format!("{}/", value.trim().trim_end_matches('/')))
        .map_err(|_| ApiError::BadAddress)?;
    url.set_query(None);
    url.set_fragment(None);
    let host = url.host_str().ok_or(ApiError::BadAddress)?;
    match url.scheme() {
        "https" => Ok(url),
        "http" if is_local(host) => Ok(url),
        "http" => Err(ApiError::Insecure),
        _ => Err(ApiError::BadAddress),
    }
}

fn is_local(host: &str) -> bool {
    host == "localhost"
        || match host.trim_matches(['[', ']']).parse() {
            Ok(IpAddr::V4(ip)) => ip.is_loopback() || ip.is_private(),
            Ok(IpAddr::V6(ip)) => ip.is_loopback(),
            Err(_) => false,
        }
}

fn artwork_source(source: ArtworkSource) -> &'static str {
    match source {
        ArtworkSource::Steamgriddb => "steamgriddb",
        ArtworkSource::Iidb => "iidb",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_https_and_local_http() {
        for url in [
            "https://gamelog.example.com",
            "https://example.com/gamelog/",
            "http://localhost:8080",
            "http://127.0.0.1:8080/",
            "http://192.168.0.10",
        ] {
            assert!(parse_server_url(url).is_ok(), "{url}");
        }
        let nested = parse_server_url("https://example.com/gamelog").unwrap();
        assert_eq!(
            nested.join("api/library").unwrap().as_str(),
            "https://example.com/gamelog/api/library"
        );
    }

    #[test]
    fn rejects_plain_http_on_the_internet() {
        assert!(matches!(
            parse_server_url("http://gamelog.example.com"),
            Err(ApiError::Insecure)
        ));
        assert!(matches!(
            parse_server_url("gamelog"),
            Err(ApiError::BadAddress)
        ));
    }
}
