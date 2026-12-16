//! What the page of a game on the store says beyond its presentation: the languages it speaks, what
//! a computer needs to run it, and the content sold apart from it.

use serde::Deserialize;
use serde_json::{Value, json};
use uroboros_shared::{Dlc, Language, Requirement, Requirements};

use super::{NAME, Steam, store::STORE_LANGUAGE};
use crate::{error::Result, integrations::fetch_json};

/// Steam's `EStoreAppType` of downloadable content. Soundtracks and the like are left out.
const DLC: u8 = 4;
/// The most content asked for: some games sell hundreds of packs.
const MOST_DLCS: usize = 40;

/// One language of [`StoreItem`], as `IStoreBrowseService` lists it.
#[derive(Deserialize)]
pub(super) struct SupportedLanguage {
    elanguage: i32,
    #[serde(default)]
    supported: bool,
    #[serde(default)]
    full_audio: bool,
    #[serde(default)]
    subtitles: bool,
}

/// What `appdetails` says of the computer and the content of a game.
#[derive(Default)]
pub(super) struct Details {
    pub(super) requirements: Option<Requirements>,
    pub(super) dlcs: Vec<i64>,
}

/// The tag of each of Steam's `ELanguage`, in its order.
const TAGS: [&str; 30] = [
    "en", "de", "fr", "it", "ko", "es-ES", "zh-Hans", "zh-Hant", "ru", "th", "ja", "pt-PT", "pl",
    "da", "nl", "fi", "no", "sv", "hu", "cs", "ro", "tr", "pt-BR", "bg", "el", "ar", "uk",
    "es-419", "vi", "id",
];

/// The languages the store lists, in its order. One the app does not know, or with nothing in it,
/// is left out.
pub(super) fn languages(languages: &[SupportedLanguage]) -> Vec<Language> {
    languages
        .iter()
        .filter(|language| language.supported || language.subtitles || language.full_audio)
        .filter_map(|language| {
            let tag = TAGS.get(usize::try_from(language.elanguage).ok()?)?;
            Some(Language {
                tag: (*tag).to_owned(),
                interface: language.supported,
                subtitles: language.subtitles,
                audio: language.full_audio,
            })
        })
        .collect()
}

impl Steam {
    /// The requirements and the content of `app_id`. They only add to the page, so a failure leaves
    /// them out.
    pub(super) async fn page_details(&self, app_id: i64) -> Details {
        let reply: Result<std::collections::HashMap<String, AppDetails>> = fetch_json(
            NAME,
            self.http.get(format!("{}/appdetails", self.store)).query(&[
                ("appids", app_id.to_string().as_str()),
                ("cc", self.country.as_str()),
                ("l", STORE_LANGUAGE),
            ]),
        )
        .await;
        let Some(data) = reply
            .ok()
            .and_then(|mut reply| reply.remove(&app_id.to_string()))
            .filter(|details| details.success)
            .map(|details| details.data)
        else {
            return Details::default();
        };
        let text = |part: &str| {
            data.get("pc_requirements")
                .and_then(|requirements| requirements.get(part))
                .and_then(Value::as_str)
                .map(requirement_lines)
                .unwrap_or_default()
        };
        let (minimum, recommended) = (text("minimum"), text("recommended"));
        let requirements =
            (!minimum.is_empty() || !recommended.is_empty()).then_some(Requirements {
                minimum,
                recommended,
            });
        let dlcs = (data.get("dlc").and_then(Value::as_array))
            .map(|ids| ids.iter().filter_map(Value::as_i64).collect())
            .unwrap_or_default();
        Details { requirements, dlcs }
    }

    /// The content of `ids` the store sells, in the order given, with its name, art and price.
    pub(super) async fn dlcs(&self, ids: &[i64]) -> Vec<Dlc> {
        let ids = &ids[..ids.len().min(MOST_DLCS)];
        if ids.is_empty() {
            return vec![];
        }
        let items = self
            .browse(json!({
                "ids": ids.iter().map(|id| json!({ "appid": id })).collect::<Vec<_>>(),
                "context": {
                    "language": STORE_LANGUAGE,
                    "country_code": self.country.to_uppercase(),
                },
                "data_request": { "include_assets": true },
            }))
            .await
            .unwrap_or_default();
        ids.iter()
            .filter_map(|id| {
                let item = items.iter().find(|item| item.appid == Some(*id))?;
                if item.kind() != Some(DLC) {
                    return None;
                }
                Some(Dlc {
                    steam_app_id: *id,
                    name: item.name.clone()?,
                    image_url: item.banner(),
                    price: item.price(),
                })
            })
            .collect()
    }
}

#[derive(Deserialize)]
struct AppDetails {
    #[serde(default)]
    success: bool,
    /// An object, or an empty array when the store has nothing.
    #[serde(default)]
    data: Value,
}

/// The lines of one part of the requirements, which the store writes in HTML: a list of
/// "<strong>Memória:</strong> 8 GB de RAM", under a heading that is left out.
fn requirement_lines(html: &str) -> Vec<Requirement> {
    let html = html.replace("<br>", "\n").replace("<br/>", "\n");
    let lines: Vec<&str> = match html.contains("<li>") {
        true => html.split("<li>").skip(1).collect(),
        false => html.split('\n').collect(),
    };
    lines
        .into_iter()
        .filter_map(|line| {
            let (label, value) = match line.split_once("</strong>") {
                Some((label, value)) => (Some(plain(label)), plain(value)),
                None => (None, plain(line)),
            };
            let label = label
                .map(|label| label.trim_end_matches(':').trim().to_owned())
                .filter(|label| !label.is_empty());
            // A heading such as "Mínimos:" is a label alone.
            (!value.is_empty()).then_some(Requirement { label, value })
        })
        .collect()
}

/// `html` without its tags and with its few entities read.
fn plain(html: &str) -> String {
    let mut text = String::new();
    let mut in_tag = false;
    for character in html.chars() {
        match character {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => text.push(character),
            _ => {}
        }
    }
    let text = text
        .replace("&nbsp;", " ")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&amp;", "&");
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_lines_of_the_requirements() {
        let html = "<strong>Mínimos:</strong><br><ul class=\"bb_ul\"><li>Requer um processador de \
                    64 bits<br></li><li><strong>SO:</strong> Windows 10<br></li><li><strong>\
                    Memória:</strong> 8 GB de RAM</li></ul>";
        let lines = requirement_lines(html);
        let read: Vec<(Option<&str>, &str)> = lines
            .iter()
            .map(|line| (line.label.as_deref(), line.value.as_str()))
            .collect();
        assert_eq!(
            read,
            [
                (None, "Requer um processador de 64 bits"),
                (Some("SO"), "Windows 10"),
                (Some("Memória"), "8 GB de RAM"),
            ]
        );
    }

    #[test]
    fn names_the_languages_by_their_tags() {
        let language = |elanguage, supported| SupportedLanguage {
            elanguage,
            supported,
            full_audio: false,
            subtitles: false,
        };
        let found = languages(&[language(0, true), language(22, true), language(99, true)]);
        let tags: Vec<&str> = found.iter().map(|language| language.tag.as_str()).collect();
        assert_eq!(tags, ["en", "pt-BR"]);
        assert!(languages(&[language(1, false)]).is_empty());
    }
}
