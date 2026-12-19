//! Changes the server confirmed, applied to the copy of the library in memory. Reading the whole
//! library again after each one would cost a round trip and every request that follows a reload.
//!
//! Each change mirrors what the server does with the same request, side effects included.

use std::cmp::Reverse;

use uroboros_shared::{
    ChosenArtwork, Collection, FinishedEntry, GalleryImage, Game, Library, Platform, PlatformGame,
};

#[derive(Debug, Clone)]
pub enum Edit {
    /// A game created or updated. Boxed, as it is much larger than the rest.
    Game(Box<Game>),
    /// The playthroughs of the game go with it, and accounts stop pointing to it.
    GameRemoved(i64),
    Finished(FinishedEntry),
    /// A new playthrough: the server also takes its game out of the backlog.
    FinishedCreated(FinishedEntry),
    FinishedRemoved(i64),
    /// An account game as the server now has it. Boxed too, so that the small edits stay small.
    Account(Box<PlatformGame>),
    /// An account game that now stands for a game of the catalogue, as adding it does.
    Linked {
        platform: Platform,
        external_id: String,
        game_id: i64,
    },
    /// A collection created, renamed, or with a game more or less.
    Collection(Collection),
    /// Its games stay in the catalogue.
    CollectionRemoved(i64),
    /// The games to play next, in their new order.
    UpNext(Vec<i64>),
    /// An image at the end of the gallery of its game.
    GalleryImage(GalleryImage),
    /// Its file stays in the store until nothing names it.
    GalleryImageRemoved(i64),
}

impl From<GalleryImage> for Edit {
    fn from(image: GalleryImage) -> Self {
        Self::GalleryImage(image)
    }
}

impl From<Collection> for Edit {
    fn from(collection: Collection) -> Self {
        Self::Collection(collection)
    }
}

impl From<Game> for Edit {
    fn from(game: Game) -> Self {
        Self::Game(Box::new(game))
    }
}

impl From<FinishedEntry> for Edit {
    fn from(entry: FinishedEntry) -> Self {
        Self::Finished(entry)
    }
}

impl From<PlatformGame> for Edit {
    fn from(game: PlatformGame) -> Self {
        Self::Account(Box::new(game))
    }
}

/// What a request changed: one edit or several.
pub trait IntoEdits {
    fn into_edits(self) -> Vec<Edit>;
}

impl<T: Into<Edit>> IntoEdits for T {
    fn into_edits(self) -> Vec<Edit> {
        vec![self.into()]
    }
}

impl IntoEdits for Vec<Edit> {
    fn into_edits(self) -> Vec<Edit> {
        self
    }
}

pub fn apply(library: &mut Library, edit: Edit) {
    match edit {
        Edit::Game(game) => {
            let accounts = library.platform_games.iter_mut();
            for account in accounts.filter(|account| account.game_id == Some(game.id)) {
                if !account.artwork.is_empty() {
                    account.artwork = ChosenArtwork {
                        cover_url: game.data.cover_url.clone(),
                        cover_explicit: game.data.cover_explicit,
                        hero_url: game.data.hero_url.clone(),
                        logo_url: game.data.logo_url.clone(),
                        logo_place: game.data.logo_place,
                    };
                }
            }
            put_game(library, *game);
        }
        Edit::GameRemoved(id) => {
            library.games.retain(|game| game.id != id);
            for collection in &mut library.collections {
                collection.game_ids.retain(|game| *game != id);
            }
            library.up_next.retain(|game| *game != id);
            library.gallery.retain(|image| image.game_id != id);
            let mut removed = Vec::new();
            library.finished.retain(|entry| {
                let keep = entry.data.game_id != id;
                if !keep {
                    removed.push(entry.id);
                }
                keep
            });
            for account in &mut library.platform_games {
                if account.game_id == Some(id) {
                    account.game_id = None;
                }
                if account
                    .finished_id
                    .is_some_and(|entry| removed.contains(&entry))
                {
                    account.finished_id = None;
                }
            }
        }
        Edit::Finished(entry) => put_finished(library, entry),
        Edit::FinishedCreated(entry) => {
            if let Some(game) = library
                .games
                .iter_mut()
                .find(|game| game.id == entry.data.game_id)
            {
                game.data.status = None;
                game.data.started_on = None;
            }
            put_finished(library, entry);
        }
        Edit::FinishedRemoved(id) => {
            library.finished.retain(|entry| entry.id != id);
            for account in &mut library.platform_games {
                if account.finished_id == Some(id) {
                    account.finished_id = None;
                }
            }
        }
        Edit::Account(game) => {
            let same = |other: &PlatformGame| {
                other.platform == game.platform && other.external_id == game.external_id
            };
            match library.platform_games.iter_mut().find(|other| same(other)) {
                Some(slot) => *slot = *game,
                None => library.platform_games.push(*game),
            }
        }
        Edit::Linked {
            platform,
            external_id,
            game_id,
        } => {
            if let Some(account) = library
                .platform_games
                .iter_mut()
                .find(|game| game.platform == platform && game.external_id == external_id)
            {
                account.game_id = Some(game_id);
                account.finished_id = None;
                account.unlinked = false;
            }
        }
        Edit::Collection(collection) => put_collection(library, collection),
        Edit::CollectionRemoved(id) => library.collections.retain(|other| other.id != id),
        Edit::UpNext(order) => library.up_next = order,
        Edit::GalleryImage(image) => {
            match library
                .gallery
                .iter_mut()
                .find(|other| other.id == image.id)
            {
                // A note written keeps it where it is.
                Some(known) => *known = image,
                // The server lists them by game, each gallery in its order.
                None => {
                    let at =
                        (library.gallery).partition_point(|other| other.game_id <= image.game_id);
                    library.gallery.insert(at, image);
                }
            }
        }
        Edit::GalleryImageRemoved(id) => library.gallery.retain(|image| image.id != id),
    }
}

/// The server orders the collections by name.
fn put_collection(library: &mut Library, collection: Collection) {
    let collections = &mut library.collections;
    collections.retain(|other| other.id != collection.id);
    let key = |collection: &Collection| (collection.name.to_lowercase(), collection.id);
    let new = key(&collection);
    let at = collections.partition_point(|other| key(other) < new);
    collections.insert(at, collection);
}

/// The server orders the games by title.
fn put_game(library: &mut Library, game: Game) {
    let games = &mut library.games;
    if let Some(slot) = games.iter_mut().find(|other| other.id == game.id)
        && slot.data.title == game.data.title
    {
        *slot = game;
        return;
    }
    games.retain(|other| other.id != game.id);
    let key = |game: &Game| (game.data.title.to_lowercase(), game.id);
    let new = key(&game);
    let at = games.partition_point(|other| key(other) < new);
    games.insert(at, game);
}

/// The server orders the playthroughs by when they ended, the latest first.
fn put_finished(library: &mut Library, entry: FinishedEntry) {
    let finished = &mut library.finished;
    finished.retain(|other| other.id != entry.id);
    finished.push(entry);
    finished.sort_by_key(|entry| {
        (
            Reverse(entry.data.finished_on),
            Reverse(entry.data.started_on),
            Reverse(entry.id),
        )
    });
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, NaiveDate};
    use uroboros_shared::{AccountList, FinishedInput, GameInput, GameStatus};

    use super::*;

    fn game(id: i64, title: &str) -> Game {
        Game {
            id,
            data: GameInput {
                title: title.into(),
                status: Some(GameStatus::Backlog),
                started_on: NaiveDate::from_ymd_opt(2026, 1, 1),
                ..Default::default()
            },
            time_to_beat: None,
            created_at: DateTime::UNIX_EPOCH,
            updated_at: DateTime::UNIX_EPOCH,
        }
    }

    fn entry(id: i64, game_id: i64, finished_on: Option<(i32, u32, u32)>) -> FinishedEntry {
        FinishedEntry {
            id,
            data: FinishedInput {
                game_id,
                finished_on: finished_on.and_then(|(y, m, d)| NaiveDate::from_ymd_opt(y, m, d)),
                ..Default::default()
            },
        }
    }

    fn account(external_id: &str, game_id: Option<i64>, finished_id: Option<i64>) -> PlatformGame {
        PlatformGame {
            platform: Platform::Steam,
            external_id: external_id.into(),
            name: external_id.into(),
            list: AccountList::Library,
            image_url: None,
            cover_url: None,
            image_explicit: false,
            playtime_minutes: 0,
            last_played_at: None,
            trophy_progress: None,
            system: None,
            added_at: None,
            started_on: None,
            finished_on: None,
            rating: None,
            alternative_titles: vec![],
            game_id,
            finished_id,
            unlinked: true,
            hidden: false,
            shared: false,
            trophy_id: None,
            release: None,
            artwork: Default::default(),
        }
    }

    fn titles(library: &Library) -> Vec<&str> {
        library
            .games
            .iter()
            .map(|game| game.data.title.as_str())
            .collect()
    }

    #[test]
    fn games_keep_the_order_of_the_server() {
        let mut library = Library {
            games: vec![game(1, "Celeste"), game(2, "Hades")],
            ..Default::default()
        };
        apply(&mut library, Edit::from(game(3, "dead cells")));
        apply(&mut library, Edit::from(game(1, "Zelda")));
        assert_eq!(titles(&library), ["dead cells", "Hades", "Zelda"]);
    }

    #[test]
    fn chosen_images_follow_those_of_the_catalogue() {
        let mut chosen = account("a", Some(1), None);
        chosen.artwork.cover_url = Some("old".into());
        let mut library = Library {
            games: vec![game(1, "Celeste")],
            platform_games: vec![chosen, account("b", Some(1), None)],
            ..Default::default()
        };
        let mut edited = game(1, "Celeste");
        edited.data.cover_url = Some("new".into());
        apply(&mut library, Edit::from(edited));
        assert_eq!(library.platform_games[0].cover(), Some("new"));
        assert_eq!(library.platform_games[1].cover(), None, "it had none");
    }

    #[test]
    fn removing_a_game_takes_its_playthroughs_and_links() {
        let mut library = Library {
            games: vec![game(1, "Celeste"), game(2, "Hades")],
            finished: vec![entry(10, 1, None), entry(20, 2, None)],
            platform_games: vec![account("a", Some(1), Some(10)), account("b", Some(2), None)],
            collections: Vec::new(),
            up_next: Vec::new(),
            gallery: Vec::new(),
        };
        apply(&mut library, Edit::GameRemoved(1));
        assert_eq!(titles(&library), ["Hades"]);
        assert_eq!(library.finished.len(), 1);
        assert_eq!(library.platform_games[0].game_id, None);
        assert_eq!(library.platform_games[0].finished_id, None);
        assert_eq!(library.platform_games[1].game_id, Some(2));
    }

    #[test]
    fn a_new_playthrough_takes_the_game_out_of_the_backlog() {
        let mut library = Library {
            games: vec![game(1, "Celeste")],
            ..Default::default()
        };
        apply(
            &mut library,
            Edit::FinishedCreated(entry(10, 1, Some((2026, 3, 1)))),
        );
        assert_eq!(library.games[0].data.status, None);
        assert_eq!(library.games[0].data.started_on, None);
        assert_eq!(library.finished.len(), 1);
    }

    #[test]
    fn playthroughs_are_ordered_by_the_latest_finish() {
        let mut library = Library {
            games: vec![game(1, "Celeste")],
            finished: vec![entry(10, 1, Some((2025, 1, 1))), entry(11, 1, None)],
            ..Default::default()
        };
        apply(
            &mut library,
            Edit::Finished(entry(12, 1, Some((2026, 1, 1)))),
        );
        apply(&mut library, Edit::FinishedRemoved(10));
        let ids: Vec<i64> = library.finished.iter().map(|entry| entry.id).collect();
        assert_eq!(ids, [12, 11]);
    }

    #[test]
    fn linking_an_account_game_points_it_to_the_game() {
        let mut library = Library {
            platform_games: vec![account("a", None, None)],
            ..Default::default()
        };
        apply(
            &mut library,
            Edit::Linked {
                platform: Platform::Steam,
                external_id: "a".into(),
                game_id: 7,
            },
        );
        let linked = &library.platform_games[0];
        assert_eq!(linked.game_id, Some(7));
        assert!(!linked.unlinked);
    }

    #[test]
    fn collections_keep_the_order_of_the_server_and_lose_removed_games() {
        let collection = |id, name: &str, game_ids: Vec<i64>| Collection {
            id,
            name: name.into(),
            game_ids,
            created_at: DateTime::UNIX_EPOCH,
        };
        let mut library = Library {
            games: vec![game(1, "Celeste"), game(2, "Hades")],
            collections: vec![collection(1, "Roguelike", vec![2, 1])],
            ..Default::default()
        };
        apply(&mut library, Edit::from(collection(2, "indies", vec![1])));
        apply(
            &mut library,
            Edit::from(collection(1, "Soulslike", vec![2, 1])),
        );
        let names: Vec<&str> = (library.collections.iter())
            .map(|collection| collection.name.as_str())
            .collect();
        assert_eq!(names, ["indies", "Soulslike"]);
        apply(&mut library, Edit::GameRemoved(1));
        assert!(library.collections[0].game_ids.is_empty());
        assert_eq!(library.collections[1].game_ids, [2]);
        apply(&mut library, Edit::CollectionRemoved(2));
        assert_eq!(library.collections.len(), 1);
    }

    #[test]
    fn new_images_go_at_the_end_of_their_gallery() {
        let image = |id, game_id| GalleryImage {
            id,
            game_id,
            hash: "a".repeat(64),
            format: "png".into(),
            added_at: DateTime::UNIX_EPOCH,
            note: String::new(),
        };
        let mut library = Library {
            gallery: vec![image(1, 1), image(2, 2)],
            ..Default::default()
        };
        apply(&mut library, Edit::from(image(3, 1)));
        let ids: Vec<i64> = library.gallery.iter().map(|image| image.id).collect();
        assert_eq!(ids, [1, 3, 2]);
        let mut noted = image(1, 1);
        noted.note = "Chefe final".into();
        apply(&mut library, Edit::from(noted));
        let ids: Vec<i64> = library.gallery.iter().map(|image| image.id).collect();
        assert_eq!(ids, [1, 3, 2]);
        assert_eq!(library.gallery[0].note, "Chefe final");
        apply(&mut library, Edit::GameRemoved(1));
        apply(&mut library, Edit::GalleryImageRemoved(2));
        assert!(library.gallery.is_empty());
    }

    #[test]
    fn a_removed_game_leaves_the_queue() {
        let mut library = Library {
            games: vec![game(1, "Celeste"), game(2, "Hades")],
            ..Default::default()
        };
        apply(&mut library, Edit::UpNext(vec![2, 1]));
        apply(&mut library, Edit::GameRemoved(2));
        assert_eq!(library.up_next, [1]);
    }
}
