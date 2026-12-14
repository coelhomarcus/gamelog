//! The trophies of a game.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use reqwest::header;
use serde::Deserialize;
use uroboros_shared::{Achievement, PlatformGame, TrophyGrade};

use super::{NAME, PlayStation};
use crate::{
    error::{Error, Result},
    integrations::fetch_json,
};

#[derive(Deserialize)]
struct TrophyList<T> {
    #[serde(default = "Vec::new")]
    trophies: Vec<T>,
}

#[derive(Deserialize)]
struct TitleTrophies {
    #[serde(default)]
    titles: Vec<TitleTrophyLists>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TitleTrophyLists {
    #[serde(default)]
    trophy_titles: Vec<TitleTrophyList>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TitleTrophyList {
    np_communication_id: String,
    np_service_name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TrophyDefinition {
    trophy_id: i64,
    #[serde(default)]
    trophy_hidden: bool,
    trophy_type: String,
    trophy_name: Option<String>,
    trophy_detail: Option<String>,
    trophy_icon_url: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct EarnedTrophy {
    trophy_id: i64,
    #[serde(default)]
    earned: bool,
    earned_date_time: Option<DateTime<Utc>>,
    /// A percentage, as a string.
    trophy_earned_rate: Option<String>,
}

impl PlayStation {
    /// The trophy list (`npCommunicationId`) and its service for a title id like `PPSA01234_00`.
    async fn trophy_list_of(
        &self,
        title_id: &str,
        token: &str,
    ) -> Result<Option<(String, String)>> {
        let reply: TitleTrophies = fetch_json(
            NAME,
            self.http
                .get(format!(
                    "{}/trophy/v1/users/me/titles/trophyTitles",
                    self.api
                ))
                .query(&[("npTitleIds", title_id)])
                .bearer_auth(token),
        )
        .await?;
        Ok(reply
            .titles
            .into_iter()
            .flat_map(|title| title.trophy_titles)
            .next()
            .map(|list| (list.np_communication_id, list.np_service_name)))
    }

    /// The trophies of an account game), with what the user earned. Empty when it has none.
    ///
    /// The sync knows the trophy list only when the names of the two PSN lists agree, so a played
    /// game without one asks PSN which list belongs to its title id.
    pub async fn trophies(&self, game: &PlatformGame) -> Result<Vec<Achievement>> {
        let credentials = self
            .credentials
            .as_ref()
            .ok_or(Error::NotConfigured(NAME))?;
        let token = self.sign_in(&credentials.npsso).await?;
        let (trophy_id, service) = match &game.trophy_id {
            // PS5 lists live in another service than the older ones.
            Some(id) if game.system.as_deref() == Some("PS5") => (id.clone(), "trophy2".to_owned()),
            Some(id) => (id.clone(), "trophy".to_owned()),
            None => match self.trophy_list_of(&game.external_id, &token).await? {
                Some(list) => list,
                None => return Ok(vec![]),
            },
        };
        let service = service.as_str();
        let request = |path: String| {
            self.http
                .get(format!("{}/trophy/v1/{path}", self.api))
                .query(&[("npServiceName", service)])
                .header(header::ACCEPT_LANGUAGE, credentials.locale.as_str())
                .bearer_auth(&token)
        };
        let definitions: TrophyList<TrophyDefinition> = fetch_json(
            NAME,
            request(format!(
                "npCommunicationIds/{trophy_id}/trophyGroups/all/trophies"
            )),
        )
        .await?;
        let earned: TrophyList<EarnedTrophy> = fetch_json(
            NAME,
            request(format!(
                "users/me/npCommunicationIds/{trophy_id}/trophyGroups/all/trophies"
            )),
        )
        .await?;
        let earned: HashMap<i64, EarnedTrophy> = earned
            .trophies
            .into_iter()
            .map(|trophy| (trophy.trophy_id, trophy))
            .collect();
        Ok(definitions
            .trophies
            .into_iter()
            .map(|definition| {
                let progress = earned.get(&definition.trophy_id);
                let unlocked = progress.is_some_and(|trophy| trophy.earned);
                Achievement {
                    name: definition
                        .trophy_name
                        .unwrap_or_else(|| format!("Troféu {}", definition.trophy_id)),
                    description: definition
                        .trophy_detail
                        .filter(|text| !text.trim().is_empty()),
                    icon_url: definition.trophy_icon_url,
                    unlocked,
                    unlocked_at: progress
                        .filter(|_| unlocked)
                        .and_then(|trophy| trophy.earned_date_time),
                    hidden: definition.trophy_hidden,
                    grade: match definition.trophy_type.as_str() {
                        "bronze" => Some(TrophyGrade::Bronze),
                        "silver" => Some(TrophyGrade::Silver),
                        "gold" => Some(TrophyGrade::Gold),
                        "platinum" => Some(TrophyGrade::Platinum),
                        _ => None,
                    },
                    rarity: progress
                        .and_then(|trophy| trophy.trophy_earned_rate.as_deref())
                        .and_then(|rate| rate.parse().ok()),
                }
            })
            .collect())
    }
}
