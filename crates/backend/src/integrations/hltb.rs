//! HowLongToBeat has no public API. This speaks to the private one its own site uses, which the
//! site renames from time to time to shake off scrapers. When the known path stops answering,
//! the current one is read from the site's scripts.

use std::time::{Duration, Instant};

use chrono::Utc;
use reqwest::{Client, RequestBuilder, Response, StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::Mutex;
use uroboros_shared::{TimeSource, TimeToBeat};

use super::seconds;
use crate::error::{Error, Result};

const NAME: &str = "HowLongToBeat";
/// The site checks that requests seem to come from its own pages.
const SITE: &str = "https://howlongtobeat.com";
const DEFAULT_PATH: &str = "/api/search/site";
const PAGE_SIZE: u32 = 20;
/// Reading the scripts costs dozens of requests, so a broken site is not asked again soon.
const DISCOVERY_COOLDOWN: Duration = Duration::from_secs(10 * 60);
const MAX_SCRIPTS: usize = 60;

pub struct Hltb {
    http: Client,
    base: String,
    session: Mutex<Session>,
}

struct Session {
    path: String,
    auth: Option<Auth>,
    discovered_at: Option<Instant>,
}

#[derive(Clone, Deserialize)]
struct Auth {
    token: String,
    /// A honeypot pair the site wants back, in the headers and in the body.
    #[serde(rename = "hpKey")]
    hp_key: Option<String>,
    #[serde(rename = "hpVal")]
    hp_val: Option<String>,
}

#[derive(Deserialize)]
struct SearchResponse {
    #[serde(default)]
    data: Vec<HltbGame>,
}

#[derive(Debug, Deserialize)]
pub struct HltbGame {
    pub game_id: i64,
    pub game_name: String,
    /// Other names, separated by commas.
    #[serde(default)]
    game_alias: Option<String>,
    /// A number in some versions of the site and a string in others.
    #[serde(default)]
    release_world: Option<Value>,
    /// Averages in seconds.
    comp_main: Option<i64>,
    comp_plus: Option<i64>,
    comp_100: Option<i64>,
    comp_all_count: Option<i64>,
}

impl HltbGame {
    pub fn names(&self) -> impl Iterator<Item = &str> {
        let aliases = self.game_alias.as_deref().unwrap_or_default().split(',');
        std::iter::once(self.game_name.as_str())
            .chain(aliases)
            .map(str::trim)
            .filter(|name| !name.is_empty())
    }

    pub fn year(&self) -> Option<i32> {
        match self.release_world.as_ref()? {
            Value::Number(year) => year.as_i64()?.try_into().ok(),
            Value::String(year) => year.trim().parse().ok(),
            _ => None,
        }
        .filter(|year| *year > 0)
    }

    pub fn into_times(self) -> Option<TimeToBeat> {
        let times = TimeToBeat {
            source: TimeSource::Howlongtobeat,
            external_id: self.game_id.to_string(),
            main: seconds(self.comp_main),
            extra: seconds(self.comp_plus),
            complete: seconds(self.comp_100),
            submissions: self
                .comp_all_count
                .and_then(|count| count.try_into().ok())
                .filter(|count| *count > 0),
            fetched_at: Utc::now(),
        };
        (!times.is_empty()).then_some(times)
    }
}

impl Hltb {
    pub fn new(http: Client, base: String) -> Self {
        Self {
            http,
            base,
            session: Mutex::new(Session {
                path: DEFAULT_PATH.into(),
                auth: None,
                discovered_at: None,
            }),
        }
    }

    pub async fn search(&self, query: &str) -> Result<Vec<HltbGame>> {
        let terms: Vec<&str> = query.split_whitespace().collect();
        if terms.is_empty() {
            return Ok(vec![]);
        }
        // One search at a time, so that a renewed token or path serves the next one.
        let mut session = self.session.lock().await;
        let mut retried = false;
        loop {
            let auth = match session.auth.clone() {
                Some(auth) => auth,
                None => self.authenticate(&mut session).await?,
            };
            let response = self
                .site_request(self.http.post(format!("{}{}", self.base, session.path)))
                .header("x-auth-token", &auth.token)
                .headers(honeypot_headers(&auth))
                .json(&search_body(&terms, &auth))
                .send()
                .await
                .map_err(|e| Error::http(NAME, e))?;
            let status = response.status();
            // An expired token answers 403; a renamed path, 404. Both deserve one fresh start.
            if matches!(status, StatusCode::FORBIDDEN | StatusCode::NOT_FOUND) && !retried {
                retried = true;
                session.auth = None;
                continue;
            }
            let reply: SearchResponse = decode(response).await?;
            return Ok(reply.data);
        }
    }

    async fn authenticate(&self, session: &mut Session) -> Result<Auth> {
        let response = self.init(&session.path).await?;
        let response = if response.status() == StatusCode::NOT_FOUND {
            let Some(path) = self.discover(session).await? else {
                return Err(moved());
            };
            session.path = path;
            self.init(&session.path).await?
        } else {
            response
        };
        if response.status() == StatusCode::NOT_FOUND {
            return Err(moved());
        }
        let auth: Auth = decode(response).await?;
        session.auth = Some(auth.clone());
        Ok(auth)
    }

    async fn init(&self, path: &str) -> Result<Response> {
        let millis = Utc::now().timestamp_millis();
        self.site_request(
            self.http
                .get(format!("{}{path}/init?t={millis}", self.base)),
        )
        .send()
        .await
        .map_err(|e| Error::http(NAME, e))
    }

    /// Finds the search path in the scripts of the home page, or `None` when it is not there or
    /// the last look was too recent.
    async fn discover(&self, session: &mut Session) -> Result<Option<String>> {
        if session
            .discovered_at
            .is_some_and(|at| at.elapsed() < DISCOVERY_COOLDOWN)
        {
            return Ok(None);
        }
        session.discovered_at = Some(Instant::now());
        let home = self.text(&format!("{}/", self.base)).await?;
        for script in script_paths(&home).into_iter().take(MAX_SCRIPTS) {
            // One script that fails to load says nothing about the others.
            let Ok(code) = self.text(&format!("{}{script}", self.base)).await else {
                continue;
            };
            if let Some(path) = search_path(&code) {
                tracing::info!(path, "HowLongToBeat moved its search API");
                return Ok(Some(path));
            }
        }
        Ok(None)
    }

    async fn text(&self, url: &str) -> Result<String> {
        let response = self
            .site_request(self.http.get(url))
            .send()
            .await
            .map_err(|e| Error::http(NAME, e))?;
        if !response.status().is_success() {
            return Err(Error::upstream(NAME, format!("HTTP {}", response.status())));
        }
        response.text().await.map_err(|e| Error::http(NAME, e))
    }

    fn site_request(&self, request: RequestBuilder) -> RequestBuilder {
        request
            .header("Origin", SITE)
            .header("Referer", format!("{SITE}/"))
    }
}

fn moved() -> Error {
    Error::upstream(
        NAME,
        "the site changed its private API and the new one was not found",
    )
}

async fn decode<T: serde::de::DeserializeOwned>(response: Response) -> Result<T> {
    let status = response.status();
    if !status.is_success() {
        let hint = if status == StatusCode::TOO_MANY_REQUESTS {
            " (rate limited, try again in a minute)"
        } else {
            ""
        };
        return Err(Error::upstream(NAME, format!("HTTP {status}{hint}")));
    }
    response.json().await.map_err(|e| Error::http(NAME, e))
}

fn honeypot_headers(auth: &Auth) -> reqwest::header::HeaderMap {
    let mut headers = reqwest::header::HeaderMap::new();
    if let (Some(key), Some(value)) = (&auth.hp_key, &auth.hp_val)
        && let (Ok(key), Ok(value)) = (key.parse(), value.parse())
    {
        headers.insert("x-hp-key", key);
        headers.insert("x-hp-val", value);
    }
    headers
}

/// The body the site's own search page sends, with every filter left open.
fn search_body(terms: &[&str], auth: &Auth) -> Value {
    let open = || json!({ "mode": "include", "values": [] });
    let mut body = json!({
        "searchType": "games",
        "searchTerms": terms,
        "searchPage": 1,
        "size": PAGE_SIZE,
        "searchOptions": {
            "games": {
                "userId": 0,
                "platform": open(),
                "sortCategory": "popular",
                "rangeCategory": "main",
                "rangeTime": { "min": null, "max": null },
                "gameplay": { "perspective": open(), "flow": open(), "genre": open() },
                "year": open(),
                "modifier": "",
            },
            "users": { "sortCategory": "postcount" },
            "lists": { "sortCategory": "follows" },
            "filter": "",
            "sort": 0,
            "randomizer": 0,
        },
        "useCache": true,
    });
    if let (Some(key), Some(value), Some(fields)) =
        (&auth.hp_key, &auth.hp_val, body.as_object_mut())
    {
        fields.insert(key.clone(), Value::String(value.clone()));
    }
    body
}

/// The Next.js chunks a page loads, as quoted paths.
fn script_paths(html: &str) -> Vec<String> {
    const PREFIX: &str = "/_next/static/chunks/";
    let mut paths = Vec::new();
    for (start, _) in html.match_indices(PREFIX) {
        let rest = &html[start..];
        let end = rest.find(['"', '\'']).unwrap_or(rest.len());
        let path = &rest[..end];
        if path.ends_with(".js") && !paths.iter().any(|known| known == path) {
            paths.push(path.to_owned());
        }
    }
    paths
}

/// The path in front of `/init?t=` in a script, such as `/api/search/site`.
fn search_path(code: &str) -> Option<String> {
    let is_path = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '/');
    code.match_indices("/init?t=").find_map(|(end, _)| {
        let before = &code[..end];
        let (quote_at, quote) = before.char_indices().rev().find(|(_, c)| !is_path(*c))?;
        let path = &before[quote_at + quote.len_utf8()..];
        (matches!(quote, '"' | '\'' | '`') && path.starts_with("/api/") && path.len() > 5)
            .then(|| path.to_owned())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_search_path_in_minified_code() {
        let code = r#"let a=1;fetch(`/api/finder/v2/init?t=${Date.now()}`);x="/api/other""#;
        assert_eq!(search_path(code).as_deref(), Some("/api/finder/v2"));
        assert_eq!(search_path("u+\"/init?t=\""), None);
        assert_eq!(search_path("\"/static/x/init?t=\""), None);
    }

    #[test]
    fn lists_each_script_once() {
        let html = r#"<script src="/_next/static/chunks/a-1.js"></script>
            <script src="/_next/static/chunks/a-1.js"></script>
            <link href='/_next/static/chunks/b.css'><script src='/_next/static/chunks/c.js'>"#;
        assert_eq!(
            script_paths(html),
            ["/_next/static/chunks/a-1.js", "/_next/static/chunks/c.js"]
        );
    }

    #[test]
    fn reads_names_years_and_times() {
        let game: HltbGame = serde_json::from_value(json!({
            "game_id": 10, "game_name": "Hades", "game_alias": "Hades I, ",
            "release_world": "2020", "comp_main": 80000, "comp_plus": 0, "comp_100": -1,
            "comp_all_count": 900
        }))
        .unwrap();
        assert_eq!(game.names().collect::<Vec<_>>(), ["Hades", "Hades I"]);
        assert_eq!(game.year(), Some(2020));
        let times = game.into_times().unwrap();
        assert_eq!(
            (times.main, times.extra, times.complete),
            (Some(80000), None, None)
        );
        assert_eq!(times.submissions, Some(900));
    }
}
