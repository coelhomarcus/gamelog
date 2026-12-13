//! Title comparison and conservative automatic matching.

use chrono::Datelike;
use gamelog_shared::{GameInput, Provider, SearchResult};

use crate::{error::Result, integrations::Integrations};

/// Systems whose games commonly have a Steam release. For older consoles the Steam page is
/// usually a different game: a remake or a reboot with the same name.
const STEAM_ERA_SYSTEMS: &[&str] = &["PC", "PS4", "PS5"];

/// Finds metadata for a game, or `None` when no provider has one unambiguous match.
///
/// A provider that fails is skipped, unless all of them fail.
pub async fn auto_match(
    integrations: &Integrations,
    game: &GameInput,
) -> Result<Option<SearchResult>> {
    let system = game.platform.as_deref().unwrap_or("PC");
    let mut providers = Vec::new();
    if integrations.status().igdb {
        providers.push(Provider::Igdb);
    }
    if STEAM_ERA_SYSTEMS.contains(&system) {
        providers.push(Provider::Steam);
    }
    providers.push(Provider::Vndb);

    let query = split_year(&game.title).0;
    let (mut answered, mut last_error) = (false, None);
    for provider in providers {
        match integrations.search(provider, query).await {
            Ok(results) => {
                answered = true;
                if let Some(found) = pick(&game.title, system, results) {
                    return Ok(Some(found));
                }
            }
            Err(error) => last_error = Some(error),
        }
    }
    match last_error {
        Some(error) if !answered => Err(error),
        _ => Ok(None),
    }
}

fn pick(title: &str, system: &str, results: Vec<SearchResult>) -> Option<SearchResult> {
    let (name, year) = split_year(title);
    let wanted = normalize(name);
    if wanted.is_empty() {
        return None;
    }
    let mut candidates: Vec<SearchResult> = results
        .into_iter()
        .filter(|result| {
            std::iter::once(&result.title)
                .chain(&result.alternative_titles)
                .any(|candidate| normalize(split_year(candidate).0) == wanted)
        })
        .collect();
    if let Some(year) = year {
        candidates.retain(|c| c.release_date.is_some_and(|date| date.year() == year));
    }
    // Providers spell systems differently, so this only breaks ties.
    if candidates.len() > 1 {
        let on_system = |c: &SearchResult| c.platforms.iter().any(|p| p == system);
        if candidates.iter().any(on_system) {
            candidates.retain(on_system);
        }
    }
    // A main title beats an alias.
    if candidates.len() > 1 {
        let by_title = |c: &SearchResult| normalize(split_year(&c.title).0) == wanted;
        if candidates.iter().filter(|c| by_title(c)).count() == 1 {
            candidates.retain(by_title);
        }
    }
    (candidates.len() == 1).then(|| candidates.remove(0))
}

/// Splits a trailing year: `"Resident Evil 2 (2019)"` becomes `("Resident Evil 2", 2019)`.
fn split_year(title: &str) -> (&str, Option<i32>) {
    title
        .trim()
        .strip_suffix(')')
        .and_then(|rest| rest.rsplit_once('('))
        .filter(|(_, year)| year.len() == 4)
        .and_then(|(name, year)| Some((name.trim(), Some(year.parse().ok()?))))
        .unwrap_or((title.trim(), None))
}

/// Case, punctuation and trademark signs do not matter; words, numbers and scripts do.
fn normalize(title: &str) -> String {
    let words: Vec<String> = title
        .to_lowercase()
        .replace(['\'', '’', '.', '™', '®'], "")
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_owned)
        .collect();
    let words = match words.as_slice() {
        // Steam sells "Marvel's Spider-Man 2"; everyone calls it "Spider-Man 2".
        [first, rest @ ..] if first == "marvels" && !rest.is_empty() => rest,
        all => all,
    };
    words.join(" ")
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;

    use super::*;

    fn result(title: &str, year: i32, platforms: &[&str]) -> SearchResult {
        SearchResult {
            provider: Provider::Igdb,
            external_id: format!("{title}-{year}"),
            title: title.into(),
            alternative_titles: vec![],
            cover_url: None,
            cover_explicit: false,
            hero_url: None,
            summary: None,
            release_date: NaiveDate::from_ymd_opt(year, 1, 1),
            developer: None,
            genres: vec![],
            platforms: platforms.iter().map(|p| (*p).to_owned()).collect(),
        }
    }

    #[test]
    fn normalizes_punctuation_and_trademarks() {
        assert_eq!(normalize("Marvel’s Spider-Man 2"), "spider man 2");
        assert_eq!(normalize("CHAOS;HEAD"), normalize("Chaos;Head"));
        assert_eq!(normalize("s.p.l.i.t"), "split");
        assert_eq!(normalize("心霊物件"), "心霊物件");
        assert_ne!(normalize("Silent Hill 2"), normalize("Silent Hill 3"));
    }

    #[test]
    fn year_in_the_title_selects_the_release() {
        let results = || {
            vec![
                result("Resident Evil 4", 2005, &["PC"]),
                result("Resident Evil 4", 2023, &["PC"]),
            ]
        };
        let found = pick("Resident Evil 4 (2023)", "PC", results()).unwrap();
        assert_eq!(found.external_id, "Resident Evil 4-2023");
        assert!(pick("Resident Evil 4", "PC", results()).is_none());
    }

    #[test]
    fn system_breaks_ties() {
        let results = vec![
            result("God of War", 2005, &["PS2"]),
            result("God of War", 2018, &["PS4", "PC"]),
        ];
        let found = pick("God of War", "PS2", results).unwrap();
        assert_eq!(found.external_id, "God of War-2005");
    }

    #[test]
    fn similar_titles_do_not_match() {
        let results = vec![result("Control Ultimate Edition", 2020, &["PC"])];
        assert!(pick("Control", "PC", results).is_none());
    }
}
