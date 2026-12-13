use chrono::NaiveDate;
use gamelog_shared::{Provider, SearchResult};
use reqwest::Client;
use serde::Deserialize;
use serde_json::json;

use super::fetch_json;
use crate::error::Result;

/// VNDB users vote 0 (safe) to 2 (explicit); the API returns the average.
const EXPLICIT_THRESHOLD: f32 = 1.3;

pub struct Vndb {
    http: Client,
    api: String,
}

#[derive(Deserialize)]
struct Response {
    results: Vec<VisualNovel>,
}

#[derive(Deserialize)]
struct VisualNovel {
    id: String,
    title: String,
    alttitle: Option<String>,
    #[serde(default)]
    titles: Vec<Title>,
    #[serde(default)]
    aliases: Vec<String>,
    released: Option<String>,
    image: Option<Image>,
    description: Option<String>,
    #[serde(default)]
    developers: Vec<Developer>,
    #[serde(default)]
    platforms: Vec<String>,
}

#[derive(Deserialize)]
struct Title {
    title: String,
    latin: Option<String>,
}

#[derive(Deserialize)]
struct Image {
    url: String,
    sexual: f32,
    violence: f32,
}

#[derive(Deserialize)]
struct Developer {
    name: String,
}

impl Vndb {
    pub fn new(http: Client, api: String) -> Self {
        Self { http, api }
    }

    pub async fn search(&self, query: &str) -> Result<Vec<SearchResult>> {
        let body = json!({
            "filters": ["search", "=", query],
            "fields": "title, alttitle, titles.title, titles.latin, aliases, released, \
                       image.url, image.sexual, image.violence, description, developers.name, \
                       platforms",
            "sort": "searchrank",
            "results": 25,
        });
        let response: Response = fetch_json(
            "VNDB",
            self.http.post(format!("{}/vn", self.api)).json(&body),
        )
        .await?;
        Ok(response
            .results
            .into_iter()
            .map(SearchResult::from)
            .collect())
    }
}

impl From<VisualNovel> for SearchResult {
    fn from(vn: VisualNovel) -> Self {
        let alternative_titles = vn
            .alttitle
            .into_iter()
            .chain(
                vn.titles
                    .into_iter()
                    .flat_map(|t| [Some(t.title), t.latin])
                    .flatten(),
            )
            .chain(vn.aliases)
            .collect();
        Self {
            provider: Provider::Vndb,
            external_id: vn.id,
            title: vn.title,
            alternative_titles,
            cover_explicit: vn.image.as_ref().is_some_and(|image| {
                image.sexual >= EXPLICIT_THRESHOLD || image.violence >= EXPLICIT_THRESHOLD
            }),
            cover_url: vn.image.map(|image| image.url),
            hero_url: None,
            summary: vn.description.as_deref().map(strip_markup),
            release_date: vn.released.as_deref().and_then(parse_release),
            developer: vn.developers.into_iter().next().map(|d| d.name),
            genres: vec!["Visual Novel".into()],
            platforms: vn.platforms.iter().map(|p| system_name(p)).collect(),
        }
    }
}

fn system_name(code: &str) -> String {
    match code {
        "win" => "PC".into(),
        "swi" => "Switch".into(),
        "psv" => "PS Vita".into(),
        other => other.to_uppercase(),
    }
}

/// Release dates may be partial ("2002-03", "2002") or words ("TBA").
fn parse_release(value: &str) -> Option<NaiveDate> {
    let mut parts = value.split('-');
    let year = parts.next()?.parse().ok()?;
    let mut next_or_first = || parts.next().map_or(Some(1), |part| part.parse().ok());
    NaiveDate::from_ymd_opt(year, next_or_first()?, next_or_first()?)
}

/// Removes BBCode-like tags, keeping their text. Other bracketed text stays.
fn strip_markup(text: &str) -> String {
    const TAGS: &[&str] = &["b", "i", "u", "s", "url", "spoiler", "quote", "raw", "code"];
    let mut output = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('[') {
        output.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        match after.find(']') {
            Some(end)
                if after[..end]
                    .trim_start_matches('/')
                    .split('=')
                    .next()
                    .is_some_and(|tag| TAGS.contains(&tag.to_lowercase().as_str())) =>
            {
                rest = &after[end + 1..];
            }
            _ => {
                output.push('[');
                rest = after;
            }
        }
    }
    output.push_str(rest);
    output.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_tags_but_keeps_other_brackets() {
        assert_eq!(
            strip_markup("A [b]bold[/b] [url=https://x.y]link[/url] [From Steam]"),
            "A bold link [From Steam]"
        );
        assert_eq!(strip_markup("open [ bracket"), "open [ bracket");
    }

    #[test]
    fn parses_partial_dates() {
        assert_eq!(
            parse_release("2002-03"),
            NaiveDate::from_ymd_opt(2002, 3, 1)
        );
        assert_eq!(parse_release("2002"), NaiveDate::from_ymd_opt(2002, 1, 1));
        assert_eq!(parse_release("TBA"), None);
    }
}
