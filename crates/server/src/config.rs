use std::{env, net::SocketAddr};

use anyhow::{Context, Result, ensure};
use sqlx::postgres::PgConnectOptions;

const MIN_TOKEN_LENGTH: usize = 16;

#[derive(Clone)]
pub struct Config {
    pub bind_addr: SocketAddr,
    pub database: PgConnectOptions,
    pub api_token: String,
    pub credentials: Credentials,
}

#[derive(Clone, Default)]
pub struct Credentials {
    pub igdb: Option<IgdbCredentials>,
    pub vndb: Option<VndbAccount>,
    pub steam: Option<SteamCredentials>,
    pub playstation: Option<PlayStationCredentials>,
    pub jast: Option<JastAccount>,
    pub steamgriddb_key: Option<String>,
    pub iidb_key: Option<String>,
    pub deepl_key: Option<String>,
    /// Store country for Steam prices, such as `br`. Not a secret, but it travels with the rest
    /// of the provider settings.
    pub steam_country: Option<String>,
}

#[derive(Clone)]
pub struct IgdbCredentials {
    pub client_id: String,
    pub client_secret: String,
}

#[derive(Clone)]
pub struct VndbAccount {
    /// User name or id, such as `u2`.
    pub user: String,
    /// Only needed to read private entries.
    pub token: Option<String>,
}

#[derive(Clone)]
pub struct PlayStationCredentials {
    pub npsso: String,
    /// Store of the account, such as `pt-BR`. Each region has its own product ids.
    pub locale: String,
}

/// JAST Store has no keys for programs: only the sign-in of the user.
#[derive(Clone)]
pub struct JastAccount {
    pub email: String,
    pub password: String,
}

#[derive(Clone)]
pub struct SteamCredentials {
    pub api_key: String,
    pub steam_id: String,
}

impl Config {
    pub fn from_env() -> Result<Self> {
        let api_token = var("API_TOKEN").context("API_TOKEN must be set")?;
        ensure!(
            api_token.len() >= MIN_TOKEN_LENGTH,
            "API_TOKEN must have at least {MIN_TOKEN_LENGTH} characters"
        );
        Ok(Self {
            bind_addr: bind_addr()?,
            database: database_options("DATABASE_URL")?,
            api_token,
            credentials: Credentials {
                igdb: var("IGDB_CLIENT_ID").zip(var("IGDB_CLIENT_SECRET")).map(
                    |(client_id, client_secret)| IgdbCredentials {
                        client_id,
                        client_secret,
                    },
                ),
                vndb: var("VNDB_USER").map(|user| VndbAccount {
                    user,
                    token: var("VNDB_TOKEN"),
                }),
                steam: var("STEAM_API_KEY")
                    .zip(var("STEAM_ID"))
                    .map(|(api_key, steam_id)| SteamCredentials { api_key, steam_id }),
                playstation: var("PSN_NPSSO").map(|npsso| PlayStationCredentials {
                    npsso,
                    locale: var("PSN_LOCALE").unwrap_or_else(|| "pt-BR".into()),
                }),
                jast: var("JAST_EMAIL")
                    .zip(var("JAST_PASSWORD"))
                    .map(|(email, password)| JastAccount { email, password }),
                steamgriddb_key: var("STEAMGRIDDB_API_KEY"),
                iidb_key: var("IIDB_API_KEY"),
                deepl_key: var("DEEPL_API_KEY"),
                steam_country: var("STEAM_COUNTRY").map(|country| country.to_lowercase()),
            },
        })
    }
}

/// Reads a PostgreSQL address from the variable `name`. The error never shows the value,
/// because it holds a password.
pub fn database_options(name: &str) -> Result<PgConnectOptions> {
    var(name)
        .with_context(|| format!("{name} must be set"))?
        .parse()
        .ok()
        .with_context(|| {
            format!("{name} must look like postgres://user:password@host:5432/database")
        })
}

pub fn bind_addr() -> Result<SocketAddr> {
    var("BIND_ADDR")
        .unwrap_or_else(|| "127.0.0.1:8080".into())
        .parse()
        .context("BIND_ADDR must look like 0.0.0.0:8080")
}

/// An empty variable counts as unset, so `.env.example` can be copied as is.
fn var(name: &str) -> Option<String> {
    env::var(name)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}
