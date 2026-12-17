//! The catalogue and the providers, run inside the desktop app.
//!
//! The data lives in a SQLite file on this computer. The desktop asks for it through the routes of
//! [`routes`], answered in memory by [`Backend::call`].

pub mod config;
pub mod db;
pub mod error;
pub mod integrations;
pub mod matching;
pub mod routes;
pub mod showcase;
pub mod sync;

use std::path::Path;

/// What a caller needs to build the requests of [`Backend::call`].
pub use axum::http;

use axum::{
    Router,
    body::{Body, Bytes, to_bytes},
    http::{Request, StatusCode},
};
use tower::ServiceExt as _;

use crate::{
    config::ProviderSettings,
    db::Db,
    integrations::Endpoints,
    routes::{AppState, Providers},
};

#[derive(Clone)]
pub struct Backend {
    state: AppState,
    router: Router,
}

impl Backend {
    /// Opens the catalogue at `database`, creating and migrating it as needed.
    pub async fn open(database: &Path, settings: &ProviderSettings) -> anyhow::Result<Self> {
        let db = Db::open(database).await?;
        let providers = Providers::new(settings.credentials(), Endpoints::default())?;
        Ok(Self::new(db, providers))
    }

    pub fn new(db: Db, providers: Providers) -> Self {
        let state = AppState {
            db,
            providers,
            syncs: sync::Running::default(),
        };
        Self {
            router: routes::router(state.clone()),
            state,
        }
    }

    pub fn state(&self) -> &AppState {
        &self.state
    }

    /// Answers one request to the routes, such as `GET /api/library`.
    pub async fn call(&self, request: Request<Body>) -> (StatusCode, Bytes) {
        let response = match self.router.clone().oneshot(request).await {
            Ok(response) => response,
            Err(never) => match never {},
        };
        let status = response.status();
        match to_bytes(response.into_body(), usize::MAX).await {
            Ok(body) => (status, body),
            Err(_) => (StatusCode::INTERNAL_SERVER_ERROR, Bytes::new()),
        }
    }

    /// Takes the settings the user saved, from the next request on.
    pub fn reconfigure(&self, settings: &ProviderSettings) -> error::Result<()> {
        self.state.providers.reconfigure(settings.credentials())
    }

    /// Syncs every configured account now and then every two hours, and keeps what is known of boxes
    /// up to date, for as long as it runs.
    pub async fn run_syncs(self) {
        tokio::join!(sync::run(self.state.clone()), sync::run_boxes(self.state));
    }
}
