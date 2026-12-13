//! Games related through IGDB: its similar games, its series, and its genres and themes.

use std::{cmp::Reverse, collections::HashMap};

use gamelog_shared::{Game, GameStatus, Kinship, SimilarGame};

use crate::{
    error::Result,
    integrations::{Integrations, Relations},
};

/// More would bury the closest ones.
const MAX_SIMILAR: usize = 12;
/// Genres and themes two games must share to be alike on them alone.
const MIN_SHARED_KINDS: usize = 3;

/// The games of `games` that are like `game_id`, the closest first. Games wished for are left out:
/// these are games the user already has. A game IGDB does not know has none.
pub async fn similar(
    integrations: &Integrations,
    games: &[Game],
    game_id: i64,
) -> Result<Vec<SimilarGame>> {
    let ids = igdb_ids(integrations, games).await?;
    let Some(&own) = ids.get(&game_id) else {
        return Ok(vec![]);
    };
    let candidates: Vec<(&Game, i64)> = games
        .iter()
        .filter(|game| game.id != game_id && game.data.status != Some(GameStatus::Wishlist))
        .filter_map(|game| Some((game, *ids.get(&game.id)?)))
        // The same IGDB game twice in the catalogue is not a similar one.
        .filter(|(_, igdb)| *igdb != own)
        .collect();
    let mut wanted: Vec<i64> = candidates.iter().map(|(_, igdb)| *igdb).collect();
    wanted.push(own);
    let relations = integrations.igdb_relations(&wanted).await?;
    let Some(mine) = relations.get(&own) else {
        return Ok(vec![]);
    };
    let mut found: Vec<(Kinship, usize, &Game)> = candidates
        .into_iter()
        .filter_map(|(game, igdb)| {
            let (kinship, shared) = kinship((own, mine), (igdb, relations.get(&igdb)?))?;
            Some((kinship, shared, game))
        })
        .collect();
    found.sort_by_key(|(kinship, shared, game)| {
        (*kinship, Reverse(*shared), game.data.title.to_lowercase())
    });
    Ok(found
        .into_iter()
        .take(MAX_SIMILAR)
        .map(|(kinship, _, game)| SimilarGame {
            game_id: game.id,
            kinship,
        })
        .collect())
}

/// How close two games are, with how many genres and themes they share, or `None` when they are
/// not alike enough to say so.
pub fn kinship(
    (a_id, a): (i64, &Relations),
    (b_id, b): (i64, &Relations),
) -> Option<(Kinship, usize)> {
    let shared = a.kinds.iter().filter(|kind| b.kinds.contains(kind)).count();
    if a.series.iter().any(|series| b.series.contains(series)) {
        return Some((Kinship::Series, shared));
    }
    if a.similar.contains(&b_id) || b.similar.contains(&a_id) {
        return Some((Kinship::Similar, shared));
    }
    let union = a.kinds.len() + b.kinds.len() - shared;
    // Two thirds of everything either has, so that a broad game does not match every other.
    (shared >= MIN_SHARED_KINDS && shared * 3 >= union * 2).then_some((Kinship::Kinds, shared))
}

/// The IGDB id of each catalogue game that has one, by catalogue id. A game with only a Steam app
/// gets the IGDB game mapped to that app, when IGDB can say; when it cannot, the game is left out.
pub async fn igdb_ids(integrations: &Integrations, games: &[Game]) -> Result<HashMap<i64, i64>> {
    let mut ids: HashMap<i64, i64> = games
        .iter()
        .filter_map(|game| Some((game.id, game.data.igdb_id?)))
        .collect();
    let steam_only: Vec<(i64, i64)> = games
        .iter()
        .filter(|game| game.data.igdb_id.is_none())
        .filter_map(|game| Some((game.id, game.data.steam_app_id?)))
        .collect();
    if steam_only.is_empty() {
        return Ok(ids);
    }
    let apps: Vec<i64> = steam_only.iter().map(|(_, app)| *app).collect();
    match integrations.igdb_games_of_steam_apps(&apps).await {
        Ok(mapped) => ids.extend(
            steam_only
                .into_iter()
                .filter_map(|(game, app)| Some((game, *mapped.get(&app)?))),
        ),
        // A bonus: the games IGDB is already linked to are still compared.
        Err(error) => tracing::warn!(%error, "could not map Steam apps to IGDB games"),
    }
    Ok(ids)
}

#[cfg(test)]
mod tests {
    use crate::integrations::{Kind, Series};

    use super::*;

    fn relations(similar: &[i64], series: &[Series], genres: &[i64]) -> Relations {
        Relations {
            similar: similar.to_vec(),
            series: series.to_vec(),
            kinds: genres.iter().copied().map(Kind::Genre).collect(),
        }
    }

    #[test]
    fn the_series_comes_before_similar_games_and_genres() {
        let base = relations(&[3], &[Series::Collection(9)], &[1, 2, 3, 4]);
        let same_series = relations(&[], &[Series::Collection(9)], &[]);
        assert_eq!(
            kinship((1, &base), (2, &same_series)),
            Some((Kinship::Series, 0))
        );
        let similar = relations(&[], &[], &[1]);
        assert_eq!(
            kinship((1, &base), (3, &similar)),
            Some((Kinship::Similar, 1))
        );
        let points_back = relations(&[1], &[], &[]);
        assert_eq!(
            kinship((1, &base), (4, &points_back)),
            Some((Kinship::Similar, 0))
        );
        let alike = relations(&[], &[], &[1, 2, 3]);
        assert_eq!(kinship((1, &base), (5, &alike)), Some((Kinship::Kinds, 3)));
        let broad = relations(&[], &[], &[1, 2, 3, 5, 6, 7]);
        assert_eq!(kinship((1, &base), (6, &broad)), None);
        let few = relations(&[], &[], &[1, 2]);
        assert_eq!(kinship((1, &base), (7, &few)), None);
    }
}
