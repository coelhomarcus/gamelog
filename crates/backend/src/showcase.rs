//! Puts together the pictures and the description of a game from the stores that know it.

use uroboros_shared::{AccountList, GameInput, Platform, PlatformGame, Provider, Showcase, Store};

use crate::{
    error::Result,
    integrations::{Integrations, ShowcaseSource},
    matching,
};

/// A game of the catalogue, with the account games linked to it.
pub async fn of_game(
    integrations: &Integrations,
    game: &GameInput,
    linked: &[PlatformGame],
) -> Result<Showcase> {
    let linked_sources = || linked.iter().filter_map(source_of);
    // The Steam page says the most, and in Portuguese.
    let steam = game
        .steam_app_id
        .map(ShowcaseSource::Steam)
        .or_else(|| linked_sources().find(|source| matches!(source, ShowcaseSource::Steam(_))));
    let vndb = game.vndb_id.clone().map(ShowcaseSource::Vndb);
    let igdb = game.igdb_id.map(ShowcaseSource::Igdb);
    let others = linked_sources().filter(|source| !matches!(source, ShowcaseSource::Steam(_)));
    let sources = steam.into_iter().chain(vndb).chain(igdb).chain(others);
    gather(integrations, sources.collect(), game).await
}

/// A game of an account that may not be in the catalogue.
pub async fn of_account_game(integrations: &Integrations, game: &PlatformGame) -> Result<Showcase> {
    let named = GameInput {
        title: game.name.clone(),
        platform: Some(match game.platform {
            Platform::Playstation => game.system.clone().unwrap_or_else(|| "PS5".into()),
            Platform::Steam | Platform::Vndb | Platform::Jast => "PC".into(),
        }),
        ..GameInput::default()
    };
    gather(integrations, source_of(game).into_iter().collect(), &named).await
}

/// A game of a store that is in no account. The name stands in for the catalogue entry when the
/// store page is not enough.
pub async fn of_store_item(
    integrations: &Integrations,
    store: Store,
    id: &str,
    name: &str,
) -> Result<Showcase> {
    let source = match store {
        Store::Steam => id.parse().ok().map(ShowcaseSource::Steam),
        Store::Jast => Some(ShowcaseSource::JastProduct(id.to_owned())),
    };
    let named = GameInput {
        title: name.to_owned(),
        platform: Some("PC".into()),
        ..GameInput::default()
    };
    gather(integrations, source.into_iter().collect(), &named).await
}

fn source_of(game: &PlatformGame) -> Option<ShowcaseSource> {
    let id = &game.external_id;
    match game.platform {
        Platform::Steam => id.parse().ok().map(ShowcaseSource::Steam),
        Platform::Vndb => Some(ShowcaseSource::Vndb(id.clone())),
        // Played games have an id of the console, which the store does not know.
        Platform::Playstation => {
            (game.list == AccountList::Wishlist).then(|| ShowcaseSource::Playstation(id.clone()))
        }
        // The page of the product, which the titles of a DLC would not find elsewhere. A wish is
        // known by the product itself, as it was never bought.
        Platform::Jast if game.list == AccountList::Wishlist => {
            Some(ShowcaseSource::JastProduct(id.clone()))
        }
        Platform::Jast => id.parse().ok().map(ShowcaseSource::Jast),
    }
}

/// Asks one source after the other until there is something to see and to read. If they are not
/// enough, the one game the title names without doubt fills in the rest.
///
/// A source that fails is skipped, unless nothing at all was found.
async fn gather(
    integrations: &Integrations,
    sources: Vec<ShowcaseSource>,
    game: &GameInput,
) -> Result<Showcase> {
    let mut showcase = Showcase::default();
    let mut last_error = None;
    for source in sources {
        match integrations.showcase(&source).await {
            Ok(found) => fill_in(&mut showcase, found.unwrap_or_default()),
            Err(error) => last_error = Some(error),
        }
        if is_complete(&showcase) {
            return Ok(showcase);
        }
    }
    match by_title(integrations, game).await {
        Ok(found) => fill_in(&mut showcase, found.unwrap_or_default()),
        Err(error) => last_error = Some(error),
    }
    match last_error {
        Some(error) if showcase == Showcase::default() => Err(error),
        _ => Ok(showcase),
    }
}

async fn by_title(integrations: &Integrations, game: &GameInput) -> Result<Option<Showcase>> {
    let Some(found) = matching::auto_match(integrations, game).await? else {
        return Ok(None);
    };
    let id = found.external_id;
    let source = match found.provider {
        Provider::Igdb => id.parse().ok().map(ShowcaseSource::Igdb),
        Provider::Steam => id.parse().ok().map(ShowcaseSource::Steam),
        Provider::Vndb => Some(ShowcaseSource::Vndb(id)),
    };
    match source {
        Some(source) => integrations.showcase(&source).await,
        None => Ok(None),
    }
}

fn is_complete(showcase: &Showcase) -> bool {
    !showcase.screenshots.is_empty() && showcase.summary.is_some()
}

/// Takes from `found` only what is still missing, so each part comes whole from one source.
fn fill_in(showcase: &mut Showcase, found: Showcase) {
    fn list<T>(current: &mut Vec<T>, found: Vec<T>) {
        if current.is_empty() {
            *current = found;
        }
    }
    showcase.summary = showcase.summary.take().or(found.summary);
    showcase.release_date = showcase.release_date.or(found.release_date);
    showcase.reviews = showcase.reviews.take().or(found.reviews);
    showcase.hero_url = showcase.hero_url.take().or(found.hero_url);
    list(&mut showcase.developers, found.developers);
    list(&mut showcase.publishers, found.publishers);
    list(&mut showcase.tags, found.tags);
    list(&mut showcase.screenshots, found.screenshots);
}
