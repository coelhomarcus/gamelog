//! What the developer of a game announced, as the library of Steam lists it on the page of the game.

use chrono::DateTime;
use serde::Deserialize;
use uroboros_shared::{NewsItem, NewsKind};

use super::{NAME, Steam, store::STORE_LANGUAGE};
use crate::{error::Result, integrations::fetch_json};

const LISTED: &str = "10";
const IMAGES: &str = "https://clan.akamai.steamstatic.com/images";
/// The width the site itself lists them at. The whole picture weighs half a megabyte.
const IMAGE_SIZE: &str = "_400x225";
/// What the id of a group is over its number, which is what its images go by.
const GROUP_BASE: u64 = 103_582_791_429_521_408;
/// Where English and Portuguese are in the lists with a text for each language.
const PORTUGUESE: usize = 22;
const ENGLISH: usize = 0;
/// Characters of the text that are kept. Only its first lines are shown.
const SUMMARY: usize = 280;

#[derive(Deserialize)]
struct Events {
    #[serde(default)]
    events: Vec<Event>,
}

#[derive(Deserialize)]
struct Event {
    gid: String,
    clan_steamid: String,
    event_name: String,
    event_type: i64,
    rtime32_start_time: i64,
    /// JSON in a text.
    #[serde(default)]
    jsondata: String,
    announcement_body: Option<Body>,
}

#[derive(Deserialize)]
struct Body {
    #[serde(default)]
    headline: String,
    #[serde(default)]
    body: String,
    #[serde(default)]
    posttime: i64,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Extra {
    localized_summary: Vec<Option<String>>,
    localized_capsule_image: Vec<Option<String>>,
    localized_title_image: Vec<Option<String>>,
}

impl Steam {
    /// The latest first.
    pub async fn news(&self, app_id: i64) -> Result<Vec<NewsItem>> {
        let found: Events = fetch_json(
            NAME,
            self.http
                .get(format!(
                    "{}/events/ajaxgetpartnereventspageable/",
                    self.site
                ))
                .query(&[
                    ("clan_accountid", "0"),
                    ("appid", &app_id.to_string()),
                    ("offset", "0"),
                    ("count", LISTED),
                    ("l", STORE_LANGUAGE),
                ]),
        )
        .await?;
        let mut news: Vec<NewsItem> = (found.events.into_iter())
            .filter_map(|event| event.into_news(app_id))
            .collect();
        news.sort_by_key(|item| std::cmp::Reverse(item.published_at));
        Ok(news)
    }
}

impl Event {
    fn into_news(self, app_id: i64) -> Option<NewsItem> {
        let kind = match self.event_type {
            12 => NewsKind::SmallUpdate,
            13 => NewsKind::Update,
            14 => NewsKind::MajorUpdate,
            28 => NewsKind::News,
            _ => NewsKind::Event,
        };
        let extra: Extra = serde_json::from_str(&self.jsondata).unwrap_or_default();
        let group =
            (self.clan_steamid.parse::<u64>().ok()).and_then(|group| group.checked_sub(GROUP_BASE));
        let image_url = in_language(&extra.localized_capsule_image)
            .or_else(|| in_language(&extra.localized_title_image))
            .zip(group)
            .and_then(|(file, group)| {
                let (name, extension) = file.rsplit_once('.')?;
                Some(format!("{IMAGES}/{group}/{name}{IMAGE_SIZE}.{extension}"))
            });
        let (headline, body, posted) = match self.announcement_body {
            Some(body) => (body.headline, body.body, body.posttime),
            None => Default::default(),
        };
        let summary = match in_language(&extra.localized_summary) {
            Some(summary) => plain(summary),
            None => plain(&body),
        };
        Some(NewsItem {
            kind,
            title: match headline.trim() {
                "" => self.event_name,
                headline => headline.to_owned(),
            },
            published_at: DateTime::from_timestamp(
                match posted {
                    0 => self.rtime32_start_time,
                    posted => posted,
                },
                0,
            )?,
            summary: Some(summary).filter(|text| !text.is_empty()),
            image_url,
            url: format!(
                "https://store.steampowered.com/news/app/{app_id}/view/{}",
                self.gid
            ),
        })
    }
}

/// In Portuguese, else in English, else in whichever there is.
fn in_language(texts: &[Option<String>]) -> Option<&str> {
    let at = |index: usize| texts.get(index)?.as_deref().filter(|text| !text.is_empty());
    at(PORTUGUESE)
        .or_else(|| at(ENGLISH))
        .or_else(|| (0..texts.len()).find_map(at))
}

/// The beginning of a text without the marks Steam writes it with, such as `[b]` and `[url=…]`.
fn plain(marked: &str) -> String {
    let mut text = String::new();
    let mut rest = marked;
    while let Some(open) = rest.find('[') {
        text.push_str(&rest[..open]);
        rest = &rest[open..];
        let mark = rest.find(']').map(|close| &rest[1..close]);
        let Some(mark) = mark.filter(|mark| is_mark(mark)) else {
            // A bracket of the text itself.
            text.push('[');
            rest = &rest[1..];
            continue;
        };
        rest = &rest[mark.len() + 2..];
        // What is between these is an address, not text.
        for hidden in ["img", "previewyoutube", "video"] {
            let end = format!("[/{hidden}]");
            if (mark == hidden || mark.starts_with(&format!("{hidden}=")))
                && let Some(close) = rest.find(&end)
            {
                rest = &rest[close + end.len()..];
            }
        }
        // Two paragraphs are not one word.
        text.push_str(match mark.trim_start_matches('/') {
            "b" | "i" | "u" => "",
            mark if mark.starts_with("url") || mark.starts_with("color") => "",
            _ => " ",
        });
        if text.chars().count() > SUMMARY * 2 {
            rest = "";
        }
    }
    text.push_str(rest);
    let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if words.chars().count() <= SUMMARY {
        return words;
    }
    let cut: String = words.chars().take(SUMMARY).collect();
    let whole = cut
        .rsplit_once(' ')
        .map_or(cut.as_str(), |(whole, _)| whole);
    format!("{whole}…")
}

/// Marks are named in lower case, unlike what people write between brackets.
fn is_mark(text: &str) -> bool {
    let name = text.trim_start_matches('/');
    name == "*" || name.starts_with(|first: char| first.is_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_the_marks_out() {
        let marked = "[p]Raiders! [/p][p]We [b]are[/b] here, [url=\"https://x\"]read[/url].[/p]\
                      [img]{STEAM_CLAN_IMAGE}/1/a.jpg[/img][list][*][p][NEW] Map[/p][/*][/list]";
        assert_eq!(plain(marked), "Raiders! We are here, read. [NEW] Map");
    }

    #[test]
    fn cuts_a_long_text_between_words() {
        let text = plain(&"palavra ".repeat(100));
        assert!(text.ends_with("palavra…"));
        assert!(text.chars().count() <= SUMMARY + 1);
    }

    #[test]
    fn prefers_portuguese() {
        let mut texts = vec![None; 30];
        texts[5] = Some("es".to_owned());
        assert_eq!(in_language(&texts), Some("es"));
        texts[ENGLISH] = Some("en".to_owned());
        assert_eq!(in_language(&texts), Some("en"));
        texts[PORTUGUESE] = Some("pt".to_owned());
        assert_eq!(in_language(&texts), Some("pt"));
    }
}
