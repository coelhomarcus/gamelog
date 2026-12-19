//! Title comparison and conservative automatic matching.

use std::collections::{HashMap, HashSet};

use chrono::Datelike;
use uroboros_shared::{
    AccountList, BoxArt, Game, GameInput, Library, LinkPlatformGame, Platform, PlatformGame,
    Provider, SearchResult, TimeToBeat,
};

use crate::{
    error::Result,
    integrations::{BoxedGame, HltbGame, Integrations},
};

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

/// How long a game takes: what IGDB players report, else what HowLongToBeat players do. `None`
/// when neither knows the game without doubt or has times for it.
///
/// A provider that fails is skipped, unless all of them fail.
pub async fn time_to_beat(
    integrations: &Integrations,
    game: &GameInput,
) -> Result<Option<TimeToBeat>> {
    let (mut answered, mut last_error) = (false, None);
    if integrations.status().igdb {
        match igdb_time_to_beat(integrations, game).await {
            Ok(Some(times)) => return Ok(Some(times)),
            Ok(None) => answered = true,
            Err(error) => last_error = Some(error),
        }
    }
    match integrations.search_hltb(split_year(&game.title).0).await {
        Ok(results) => {
            if let Some(found) = pick_hltb(&game.title, results) {
                return Ok(found.into_times());
            }
            answered = true;
        }
        Err(error) => last_error = Some(error),
    }
    match last_error {
        Some(error) if !answered => Err(error),
        _ => Ok(None),
    }
}

/// Uses the IGDB game the catalogue knows, or else the one its title names without doubt.
async fn igdb_time_to_beat(
    integrations: &Integrations,
    game: &GameInput,
) -> Result<Option<TimeToBeat>> {
    let id = match game.igdb_id {
        Some(id) => Some(id),
        None => {
            let results = integrations
                .search(Provider::Igdb, split_year(&game.title).0)
                .await?;
            let system = game.platform.as_deref().unwrap_or("PC");
            pick(&game.title, system, results).and_then(|found| found.external_id.parse().ok())
        }
    };
    match id {
        Some(id) => integrations.igdb_time_to_beat(id).await,
        None => Ok(None),
    }
}

/// The one HowLongToBeat game the title names, with the same rules as [`pick`].
fn pick_hltb(title: &str, results: Vec<HltbGame>) -> Option<HltbGame> {
    let (name, year) = split_year(title);
    let wanted = normalize(name);
    if wanted.is_empty() {
        return None;
    }
    let mut candidates: Vec<HltbGame> = results
        .into_iter()
        .filter(|game| {
            game.names()
                .any(|candidate| normalize(split_year(candidate).0) == wanted)
        })
        .collect();
    if let Some(year) = year {
        candidates.retain(|game| game.year() == Some(year));
    }
    if candidates.len() > 1 {
        let by_title = |game: &HltbGame| normalize(split_year(&game.game_name).0) == wanted;
        if candidates.iter().filter(|game| by_title(game)).count() == 1 {
            candidates.retain(by_title);
        }
    }
    (candidates.len() == 1).then(|| candidates.remove(0))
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
        let on_system = |c: &SearchResult| c.platforms.iter().any(|p| is_system(p, system));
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

/// Whether `name`, as a provider writes it, is one of our systems.
fn is_system(name: &str, system: &str) -> bool {
    /// Those IGDB abbreviates in some other way.
    const OTHER_NAMES: &[(&str, &[&str])] = &[
        ("NS", &["Switch"]),
        ("NS2", &["Switch 2"]),
        ("PSVITA", &["Vita", "PS Vita"]),
        ("DS", &["NDS"]),
        ("GC", &["NGC"]),
        ("GB", &["Game Boy"]),
        ("XSX", &["Series X|S", "Series X"]),
        ("DC", &["Dreamcast"]),
        ("SAT", &["Saturn", "Sega Saturn"]),
        ("MD", &["Genesis", "Genesis/MegaDrive", "Mega Drive"]),
    ];
    name.eq_ignore_ascii_case(system)
        || OTHER_NAMES.iter().any(|(code, names)| {
            code.eq_ignore_ascii_case(system)
                && names.iter().any(|known| known.eq_ignore_ascii_case(name))
        })
}

/// Finds the games of the catalogue that an account reports: by id, or else by a title that
/// leaves no doubt. What the user has already linked or unlinked is left alone.
pub fn recognize(platform: Platform, library: &Library) -> Vec<LinkPlatformGame> {
    let mut by_title: HashMap<String, HashSet<i64>> = HashMap::new();
    for game in &library.games {
        // Titles may carry the original one too: "心霊物件 | Haunted Property".
        for title in game.data.title.split(" | ") {
            let title = normalize(split_year(title).0);
            by_title.entry(title).or_default().insert(game.id);
        }
    }
    let games: HashMap<i64, &Game> = library.games.iter().map(|game| (game.id, game)).collect();
    let account = || {
        library
            .platform_games
            .iter()
            .filter(|item| item.platform == platform)
    };
    let pending = || account().filter(|item| item.game_id.is_none() && !item.unlinked);

    let by_id = |item: &PlatformGame| {
        library
            .games
            .iter()
            .find(|game| known_id(platform, &game.data).as_ref() == Some(&item.external_id))
    };
    let mut links: Vec<(&PlatformGame, i64)> = pending()
        .filter_map(|item| Some((item, by_id(item)?.id)))
        .collect();

    let taken: HashSet<i64> = account()
        .filter_map(|item| item.game_id)
        .chain(links.iter().map(|(_, id)| *id))
        .collect();
    let mut claims: HashMap<i64, Vec<&PlatformGame>> = HashMap::new();
    for item in pending().filter(|item| by_id(item).is_none()) {
        let candidates: HashSet<i64> = std::iter::once(&item.name)
            .chain(&item.alternative_titles)
            .map(|title| normalize(title))
            .filter(|title| !title.is_empty())
            .filter_map(|title| by_title.get(&title))
            .flatten()
            .copied()
            .filter(|id| games.get(id).is_some_and(|game| may_be(item, &game.data)))
            .collect();
        if let [id] = candidates.into_iter().collect::<Vec<_>>()[..] {
            claims.entry(id).or_default().push(item);
        }
    }
    for (id, items) in claims {
        // PlayStation lists the PS4 and the PS5 version of a game apart. Elsewhere, two games
        // with one title are two different games.
        if platform == Platform::Playstation || (items.len() == 1 && !taken.contains(&id)) {
            links.extend(items.into_iter().map(|item| (item, id)));
        }
    }

    links
        .into_iter()
        .map(|(item, game_id)| LinkPlatformGame {
            platform,
            external_id: item.external_id.clone(),
            game_id: Some(game_id),
            finished_id: only_playthrough(item, game_id, library),
        })
        .collect()
}

/// The playthrough an account means when it says a game is finished. With more than one, the
/// user has to say which.
fn only_playthrough(item: &PlatformGame, game_id: i64, library: &Library) -> Option<i64> {
    if item.list != AccountList::Finished {
        return None;
    }
    let mut entries = library
        .finished
        .iter()
        .filter(|entry| entry.data.game_id == game_id);
    entries
        .next()
        .filter(|_| entries.next().is_none())
        .map(|entry| entry.id)
}

/// The id of the game on the platform, when the catalogue knows it.
fn known_id(platform: Platform, game: &GameInput) -> Option<String> {
    match platform {
        Platform::Steam => game.steam_app_id.map(|id| id.to_string()),
        Platform::Vndb => game.vndb_id.clone(),
        Platform::Playstation => None,
    }
}

/// Whether a game with the same title can be the one of the account.
fn may_be(item: &PlatformGame, game: &GameInput) -> bool {
    // It has another id there, so it is another game.
    if known_id(item.platform, game).is_some() {
        return false;
    }
    // "God of War" on the PS2 is not the one Steam sells.
    item.platform == Platform::Vndb
        || game.platform.is_none()
        || game.platform == item.system
        || game
            .platform
            .as_deref()
            .is_some_and(|system| STEAM_ERA_SYSTEMS.contains(&system))
}

/// What a title of the catalogue goes by, normalised. It may carry the original one too:
/// "心霊物件 | Haunted Property".
pub(crate) fn titles(title: &str) -> Vec<String> {
    (title.split(" | "))
        .map(|title| normalize(split_year(title).0))
        .filter(|title| !title.is_empty())
        .collect()
}

/// The boxes of a game, the best first, among those of the games that share its title. That of the
/// system it was played on comes first; a game of the PC, where most were never sold in a box, takes
/// the most complete of any system.
pub(crate) fn boxes(game: &GameInput, found: Vec<BoxedGame>) -> Vec<BoxArt> {
    /// Whose boxes to look at first.
    const SYSTEMS: &[&str] = &[
        "PC", "PS5", "PS4", "PS3", "NS2", "NS", "XSX", "XONE", "X360", "PS2", "WIIU", "WII",
        "XBOX", "GC", "DC", "PS1", "SAT", "N64",
    ];
    /// Years between the release of a game and that of the same one for another system. Further
    /// apart, it is more likely another game with the same title.
    const APART: i32 = 3;
    const ENOUGH: usize = 12;

    let own = game.platform.as_deref().unwrap_or("PC").trim();
    let year = (split_year(&game.title).1).or(game.release_date.map(|date| date.year()));
    let mut ranked: Vec<_> = (found.into_iter())
        .filter_map(|game| {
            let is_own = game.system.eq_ignore_ascii_case(own);
            let apart = match game.year.zip(year) {
                Some((sold, released)) => (sold - released).abs(),
                None if is_own => APART,
                None => return None,
            };
            let is_console = is_own && own != "PC";
            // Remakes and ports keep the title, but a console has only one game with it.
            (is_console || apart <= APART).then_some((is_console, apart, game))
        })
        .collect();
    ranked.sort_by_key(|(is_console, apart, game)| {
        let system =
            (SYSTEMS.iter().position(|known| *known == game.system)).unwrap_or(SYSTEMS.len());
        let has_spine = game.boxes.iter().any(|sides| sides.2.is_some());
        let has_back = game.boxes.iter().any(|sides| sides.3.is_some());
        (!is_console, !has_back, !has_spine, system, *apart)
    });
    (ranked.into_iter())
        .flat_map(|(_, _, game)| game.into_boxes())
        .take(ENOUGH)
        .collect()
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
pub(crate) fn normalize(title: &str) -> String {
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
    fn a_system_goes_by_the_names_providers_give_it() {
        let results = vec![
            result("Sonic the Hedgehog", 1991, &["Genesis"]),
            result("Sonic the Hedgehog", 2006, &["X360", "PS3"]),
        ];
        let found = pick("Sonic the Hedgehog", "MD", results).unwrap();
        assert_eq!(found.external_id, "Sonic the Hedgehog-1991");
        assert!(is_system("Wii", "WII"));
        assert!(!is_system("Switch 2", "NS"));
    }

    #[test]
    fn similar_titles_do_not_match() {
        let results = vec![result("Control Ultimate Edition", 2020, &["PC"])];
        assert!(pick("Control", "PC", results).is_none());
    }

    #[test]
    fn recognizes_only_games_without_doubt() {
        let game = |id, title: &str, system: &str| Game {
            id,
            data: GameInput {
                title: title.into(),
                platform: Some(system.into()),
                ..Default::default()
            },
            time_to_beat: None,
            created_at: Default::default(),
            updated_at: Default::default(),
        };
        let item = |id: &str, name: &str| PlatformGame {
            system: Some("PC".into()),
            ..PlatformGame::new(Platform::Steam, id.into(), name.into())
        };
        let library = Library {
            games: vec![
                game(1, "Hades", "PC"),
                game(2, "God of War", "PS2"),
                game(3, "Resident Evil 4 (2005)", "PC"),
                game(4, "Resident Evil 4 (2023)", "PC"),
                game(5, "Prey", "PC"),
            ],
            finished: vec![],
            platform_games: vec![
                item("10", "HADES™"),
                item("20", "God of War"),
                item("30", "Resident Evil 4"),
                item("50", "Prey"),
                item("51", "PREY"),
            ],
            collections: Vec::new(),
            up_next: Vec::new(),
            gallery: Vec::new(),
        };
        let links = recognize(Platform::Steam, &library);
        let links: Vec<_> = links
            .iter()
            .map(|link| (link.external_id.as_str(), link.game_id))
            .collect();
        assert_eq!(links, [("10", Some(1))]);
    }
}
