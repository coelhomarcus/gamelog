//! Signing in as Steam's own apps do: a QR code the phone app reads and the user approves. No key
//! to create, no SteamID to look up, and the parts of the account the profile keeps private open
//! to the session.
//!
//! What the user approves is a refresh token, good for months, kept with the other credentials.
//! The access token each request carries lasts a day and is renewed from it here, in memory.

use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use base64::Engine as _;
use reqwest::Response;
use serde::{Deserialize, de::DeserializeOwned};
use tokio::sync::Mutex;
use uroboros_shared::{SteamSession, SteamSignIn, SteamSignInStatus};

use super::{Envelope, NAME, Steam};
use crate::{
    config::SteamCredentials,
    error::{Error, Result},
};

/// Asked as the mobile app: only the sessions of an app renew their access by themselves, which
/// those of the web cannot.
const MOBILE_APP: &str = "3";
/// Renewed this long before it ends, so that no request carries a token about to expire.
const RENEW_AHEAD_SECS: i64 = 5 * 60;

pub(super) struct Session {
    refresh_token: String,
    /// The access token and when it ends, in seconds since the epoch.
    access: Mutex<Option<(String, i64)>>,
    /// Steam would not renew the access, so the user has to sign in again.
    refused: AtomicBool,
}

impl Session {
    pub(super) fn new(refresh_token: String) -> Self {
        Self {
            refresh_token,
            access: Mutex::new(None),
            refused: AtomicBool::new(false),
        }
    }
}

/// How a request to the Web API says who asks.
pub(super) struct Auth {
    name: &'static str,
    value: String,
}

impl Auth {
    pub(super) fn pair(&self) -> (&'static str, &str) {
        (self.name, &self.value)
    }
}

/// The account a token was given to, from the token itself. `None` when it is not one of Steam's.
pub fn steam_id_of(token: &str) -> Option<String> {
    claims(token)?.sub.filter(|id| id.len() == 17)
}

#[derive(Deserialize)]
struct Claims {
    sub: Option<String>,
    exp: Option<i64>,
}

/// What a token says of itself, unverified: it is only read to know whose it is and until when.
fn claims(token: &str) -> Option<Claims> {
    let payload = token.split('.').nth(1)?;
    let bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload.trim_end_matches('='))
        .ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| {
            i64::try_from(since.as_secs()).unwrap_or(i64::MAX)
        })
}

#[derive(Deserialize)]
struct Begun {
    client_id: String,
    request_id: String,
    challenge_url: String,
    #[serde(default)]
    interval: Option<f32>,
}

#[derive(Default, Deserialize)]
struct Polled {
    new_client_id: Option<String>,
    new_challenge_url: Option<String>,
    refresh_token: Option<String>,
    #[serde(default)]
    had_remote_interaction: bool,
    account_name: Option<String>,
}

#[derive(Default, Deserialize)]
struct Generated {
    access_token: Option<String>,
}

impl Steam {
    /// Starts a sign-in whose QR code the user reads with the Steam app.
    pub async fn begin_sign_in(&self) -> Result<SteamSignIn> {
        let begun: Begun = self
            .authentication(
                "BeginAuthSessionViaQR",
                &[
                    ("device_friendly_name", "Uroboros"),
                    ("platform_type", MOBILE_APP),
                ],
            )
            .await?
            .ok_or_else(|| Error::upstream(NAME, "Steam did not start the sign-in"))?;
        Ok(SteamSignIn {
            client_id: begun.client_id,
            request_id: begun.request_id,
            challenge_url: begun.challenge_url,
            interval_secs: begun.interval.unwrap_or(5.0).clamp(1.0, 30.0),
        })
    }

    /// Whether the user approved the sign-in yet.
    pub async fn poll_sign_in(
        &self,
        client_id: &str,
        request_id: &str,
    ) -> Result<SteamSignInStatus> {
        let polled: Polled = self
            .authentication(
                "PollAuthSessionStatus",
                &[("client_id", client_id), ("request_id", request_id)],
            )
            .await?
            .ok_or_else(|| Error::upstream(NAME, "the QR code expired; ask for another"))?;
        let session = match polled.refresh_token {
            Some(refresh_token) => Some(SteamSession {
                steam_id: steam_id_of(&refresh_token)
                    .ok_or_else(|| Error::upstream(NAME, "the session names no account"))?,
                refresh_token,
                account_name: polled.account_name.unwrap_or_default(),
            }),
            None => None,
        };
        Ok(SteamSignInStatus {
            client_id: polled.new_client_id.unwrap_or_else(|| client_id.to_owned()),
            challenge_url: polled.new_challenge_url.filter(|url| !url.is_empty()),
            scanned: polled.had_remote_interaction,
            session,
        })
    }

    /// Whether Steam would not renew the session. Only a new sign-in fixes that.
    pub fn is_refused(&self) -> bool {
        (self.session.as_ref()).is_some_and(|session| session.refused.load(Ordering::Relaxed))
    }

    /// The session's token when the user signed in, for it opens what the profile keeps private,
    /// else the key. A session Steam refused gives way to the key when there is one.
    pub(super) async fn auth(&self, credentials: &SteamCredentials) -> Result<Auth> {
        let Some(session) = &self.session else {
            return Self::key(credentials).ok_or(Error::NotConfigured(NAME));
        };
        match self.access_token(session, &credentials.steam_id).await {
            Ok(value) => Ok(Auth {
                name: "access_token",
                value,
            }),
            Err(error) => Self::key(credentials).ok_or(error),
        }
    }

    /// The key, for what only it reads.
    pub(super) fn key(credentials: &SteamCredentials) -> Option<Auth> {
        (credentials.api_key.clone()).map(|value| Auth { name: "key", value })
    }

    async fn access_token(&self, session: &Session, steam_id: &str) -> Result<String> {
        let mut access = session.access.lock().await;
        if let Some((token, ends)) = access.as_ref()
            && *ends - RENEW_AHEAD_SECS > now()
        {
            return Ok(token.clone());
        }
        let generated: Generated = self
            .authentication(
                "GenerateAccessTokenForApp",
                &[
                    ("refresh_token", session.refresh_token.as_str()),
                    ("steamid", steam_id),
                    // Only the access: the refresh token stays as it was saved.
                    ("renewal_type", "0"),
                ],
            )
            .await?
            .unwrap_or_default();
        let Some(token) = generated.access_token.filter(|token| !token.is_empty()) else {
            session.refused.store(true, Ordering::Relaxed);
            return Err(Error::upstream(
                NAME,
                "the session expired; connect the account again",
            ));
        };
        session.refused.store(false, Ordering::Relaxed);
        // A token that does not say when it ends is used for an hour.
        let ends = claims(&token)
            .and_then(|claims| claims.exp)
            .unwrap_or(now() + 3600);
        *access = Some((token.clone(), ends));
        Ok(token)
    }

    /// A method of `IAuthenticationService`. Steam answers a refusal with an empty response and
    /// its own code in a header, which is `None` here.
    async fn authentication<T: DeserializeOwned>(
        &self,
        method: &str,
        form: &[(&str, &str)],
    ) -> Result<Option<T>> {
        let response = self
            .http
            .post(format!("{}/IAuthenticationService/{method}/v1/", self.api))
            .form(form)
            .send()
            .await
            .map_err(|e| Error::http(NAME, e))?;
        if !response.status().is_success() {
            return Err(Error::upstream(NAME, format!("HTTP {}", response.status())));
        }
        if !succeeded(&response) {
            return Ok(None);
        }
        let reply: Envelope<T> = response.json().await.map_err(|e| Error::http(NAME, e))?;
        Ok(Some(reply.response))
    }
}

/// Steam's own result code, `1` when all went well. A reply without one is taken as it is.
fn succeeded(response: &Response) -> bool {
    (response.headers().get("x-eresult"))
        .and_then(|value| value.to_str().ok())
        .is_none_or(|code| code.trim() == "1")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn token(payload: &str) -> String {
        let encode = |text: &str| base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(text);
        format!(
            "{}.{}.signature",
            encode("{\"alg\":\"EdDSA\"}"),
            encode(payload)
        )
    }

    #[test]
    fn reads_the_account_of_a_token() {
        let id = steam_id_of(&token(r#"{"sub":"76561190000000001","exp":1}"#));
        assert_eq!(id.as_deref(), Some("76561190000000001"));
        assert_eq!(steam_id_of(&token(r#"{"sub":"7656"}"#)), None);
        assert_eq!(steam_id_of("not a token"), None);
    }
}
