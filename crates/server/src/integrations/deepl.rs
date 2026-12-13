//! Puts descriptions into Brazilian Portuguese, only when the user asks for it.

use reqwest::Client;
use serde::{Deserialize, Serialize};

use super::fetch_json;
use crate::error::{Error, Result};

const NAME: &str = "DeepL";
const FREE_API: &str = "https://api-free.deepl.com";
const PRO_API: &str = "https://api.deepl.com";

pub struct DeepL {
    http: Client,
    api: String,
    key: Option<String>,
}

#[derive(Serialize)]
struct Request<'a> {
    text: [&'a str; 1],
    target_lang: &'static str,
    /// Keeps the punctuation and capitals of the original, as a description has them on purpose.
    preserve_formatting: bool,
}

#[derive(Deserialize)]
struct Reply {
    translations: Vec<Translated>,
}

#[derive(Deserialize)]
struct Translated {
    text: String,
}

impl DeepL {
    /// `api` replaces the address in tests. Otherwise the key picks it: free keys end in ":fx" and
    /// work only on the free API.
    pub fn new(http: Client, api: Option<String>, key: Option<String>) -> Self {
        let api = api.unwrap_or_else(|| {
            let free = key.as_deref().is_some_and(|key| key.ends_with(":fx"));
            (if free { FREE_API } else { PRO_API }).to_owned()
        });
        Self { http, api, key }
    }

    pub fn is_configured(&self) -> bool {
        self.key.is_some()
    }

    pub async fn translate(&self, text: &str) -> Result<String> {
        let key = self.key.as_ref().ok_or(Error::NotConfigured(NAME))?;
        let request = self
            .http
            .post(format!("{}/v2/translate", self.api))
            .header("Authorization", format!("DeepL-Auth-Key {key}"))
            .json(&Request {
                text: [text],
                target_lang: "PT-BR",
                preserve_formatting: true,
            });
        let reply: Reply = fetch_json(NAME, request).await?;
        reply
            .translations
            .into_iter()
            .next()
            .map(|translated| translated.text)
            .ok_or_else(|| Error::upstream(NAME, "the answer has no translation"))
    }
}
