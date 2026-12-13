use std::{net::Ipv4Addr, sync::Arc, time::Duration};

use anyhow::{Result, ensure};
use gamelog_server::{
    config::{self, Config},
    db::Db,
    integrations::{Endpoints, Integrations},
    routes::{self, AppState},
    sync,
};
use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> Result<()> {
    dotenvy::dotenv().ok();
    // The container image has no curl, so the binary checks itself.
    if std::env::args().nth(1).as_deref() == Some("healthcheck") {
        return healthcheck().await;
    }
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();

    let config = Config::from_env()?;
    let db = Db::open(config.database).await?;
    tracing::info!("database connected and migrated");
    let integrations = Integrations::new(config.credentials, Endpoints::default())?;
    tracing::info!(status = ?integrations.status(), "integrations");

    let state = AppState {
        db,
        integrations: Arc::new(integrations),
        api_token: config.api_token.into(),
        syncs: sync::Running::default(),
    };
    let app = routes::router(state.clone());
    let listener = TcpListener::bind(config.bind_addr).await?;
    tracing::info!("listening on http://{}", listener.local_addr()?);
    tokio::spawn(sync::run(state));
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown_signal())
        .await?;
    Ok(())
}

async fn healthcheck() -> Result<()> {
    let port = config::bind_addr()?.port();
    let response = reqwest::Client::builder()
        .timeout(Duration::from_secs(3))
        .no_proxy()
        .build()?
        .get(format!("http://{}:{port}/health", Ipv4Addr::LOCALHOST))
        .send()
        .await?;
    ensure!(response.status().is_success(), "server is unhealthy");
    Ok(())
}

async fn shutdown_signal() {
    let interrupt = async {
        if tokio::signal::ctrl_c().await.is_err() {
            std::future::pending::<()>().await;
        }
    };
    #[cfg(unix)]
    let terminate = async {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(mut stream) => {
                stream.recv().await;
            }
            Err(_) => std::future::pending().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = interrupt => {}
        () = terminate => {}
    }
}
