//! GameTDB's small title list covers physical Wii and GameCube releases.
//! Use original discs only. The "discCustom" and "cover3D" sets are renders.
use std::{collections::HashMap, time::Duration};

use reqwest::Client;
use tokio::sync::{Mutex, OnceCell};
use uroboros_shared::{BoxArt, BoxImage};

use crate::{
    error::{Error, Result},
    matching,
};

const NAME: &str = "GameTDB";
const ART: &str = "https://art.gametdb.com";
const REGIONS: [(u8, &str, &str); 3] = [
    (b'E', "US", "United States"),
    (b'P', "EN", "Europe"),
    (b'J', "JA", "Japan"),
];

pub struct GameTdb {
    http: Client,
    site: String,
    art: String,
    titles: OnceCell<Vec<(String, String)>>,
    editions: Mutex<HashMap<String, Option<BoxArt>>>,
}

impl GameTdb {
    pub fn new(http: Client, site: String, art: String) -> Self {
        Self {
            http,
            site,
            art,
            titles: OnceCell::new(),
            editions: Mutex::default(),
        }
    }

    async fn titles(&self) -> Result<Vec<(String, String)>> {
        let failed = |e| Error::http(NAME, e);
        let mut response = self
            .http
            .get(format!("{}/wiitdb.txt?LANG=EN", self.site))
            .timeout(Duration::from_secs(12))
            .send()
            .await
            .map_err(failed)?
            .error_for_status()
            .map_err(failed)?;
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(failed)? {
            if bytes.len() + chunk.len() > 4 * 1024 * 1024 {
                return Err(Error::upstream(NAME, "title list too large"));
            }
            bytes.extend_from_slice(&chunk);
        }
        let list = parse(&String::from_utf8_lossy(&bytes));
        if list.is_empty() {
            return Err(Error::upstream(NAME, "empty title list"));
        }
        Ok(list)
    }

    async fn image(&self, path: &str) -> Result<Option<BoxImage>> {
        let response = self
            .http
            .head(format!("{}{path}", self.art))
            .timeout(Duration::from_secs(8))
            .send()
            .await
            .map_err(|e| Error::http(NAME, e))?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let response = response
            .error_for_status()
            .map_err(|e| Error::http(NAME, e))?;
        Ok(response
            .headers()
            .get("content-type")
            .is_some_and(|v| v.as_bytes().starts_with(b"image/"))
            .then(|| BoxImage {
                url: format!("{ART}{path}"),
                explicit: false,
            }))
    }

    pub async fn boxes(&self, title: &str, system: &str) -> Result<Vec<BoxArt>> {
        if !matches!(system, "GC" | "WII") {
            return Ok(vec![]);
        }
        let titles = self.titles.get_or_try_init(|| self.titles()).await?;
        let names = matching::titles(title);
        let mut known = self.editions.lock().await;
        for (code, lang, region) in REGIONS {
            let mut ids = titles.iter().filter(|(id, name)| {
                id.as_bytes()[3] == code && platform(id) == Some(system) && names.contains(name)
            });
            let Some((id, _)) = ids.next() else { continue };
            // A homonym or another publisher is not proof of the right edition.
            if ids.next().is_some() {
                continue;
            }
            if !known.contains_key(id) {
                let front = self.image(&format!("/wii/cover/{lang}/{id}.png")).await?;
                let edition = if let Some(front) = front {
                    let disc = self
                        .image(&format!("/wii/disc/{lang}/{id}.png"))
                        .await
                        .unwrap_or_default();
                    Some(BoxArt {
                        front,
                        disc,
                        region: Some(region.into()),
                        system: Some(system.into()),
                        back: None,
                        spine: None,
                        cart_front: None,
                        cart_back: None,
                    })
                } else {
                    None
                };
                known.insert(id.clone(), edition);
            }
            if let Some(Some(edition)) = known.get(id) {
                return Ok(vec![edition.clone()]);
            }
        }
        Ok(vec![])
    }
}

fn platform(id: &str) -> Option<&'static str> {
    match id.as_bytes().first()? {
        b'G' => Some("GC"),
        b'R' | b'S' => Some("WII"),
        _ => None,
    }
}

fn parse(list: &str) -> Vec<(String, String)> {
    list.lines()
        .filter_map(|line| {
            let (id, name) = line.split_once(" = ")?;
            let id = id.trim();
            if id.len() != 6
                || !id
                    .bytes()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
            {
                return None;
            }
            platform(id)?;
            Some((id.into(), matching::normalize(name)))
        })
        .collect()
}
