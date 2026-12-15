//! "Lançamentos": the wished games that are not out yet, in the order they come out.

use std::collections::{HashMap, HashSet};

use chrono::{Local, NaiveDate};
use gpui_kit::assets::IconName;
use gpui_kit::component::v_flex;
use gpui_kit::{prelude::*, *};
use uroboros_shared::{Platform, Release};

use crate::{
    format,
    state::AppState,
    views::{
        tiles::{self, PAGE_PADDING, Tile},
        wishlist::{Wish, wishes},
    },
    widgets::{
        Shape, empty_state, group_heading, layout_toggle, page_header, scroll_area, toolbar,
    },
};

/// The wishes not out by `today`, soonest first. Games whose store gives only a month, a quarter or
/// a year come after the days of that period; those with no date at all come last. A game wished
/// for on two accounts is here once.
pub fn upcoming(state: &AppState, today: NaiveDate) -> Vec<(Wish<'_>, Release)> {
    let mut found: Vec<(Wish, Release)> = wishes(state)
        .into_iter()
        .filter_map(|wish| {
            let release = wish.release(state)?;
            release.is_upcoming(today).then_some((wish, release))
        })
        .collect();
    // The most precise date first, so that the copy kept of a game is the one that says the most.
    found.sort_by_key(|(_, release)| (release.date.is_none(), release.precision));
    let mut seen = HashSet::new();
    found.retain(|(wish, _)| seen.insert(same_game(wish)));
    found.sort_by_key(|(wish, release)| {
        (
            release.last_day().is_none(),
            release.last_day(),
            release.precision,
            format::fold(wish.title()),
        )
    });
    found
}

/// What the copies of one game on several wishlists have in common: the catalogue game they are
/// linked to, else their name.
fn same_game(wish: &Wish) -> String {
    match wish.game_id() {
        Some(id) => id.to_string(),
        None => format::fold(wish.title()),
    }
}

/// The accounts on whose wishlist each game is, by [`same_game`], in the order of `Platform::ALL`.
/// `upcoming` keeps one copy of a game, so the others are only known here.
fn wished_on(state: &AppState) -> HashMap<String, Vec<Platform>> {
    let mut found: HashMap<String, Vec<Platform>> = HashMap::new();
    for wish in wishes(state) {
        if let Wish::Account(game) = wish {
            found
                .entry(same_game(&wish))
                .or_default()
                .push(game.platform);
        }
    }
    for platforms in found.values_mut() {
        platforms.sort_by_key(|platform| Platform::ALL.iter().position(|each| each == platform));
        platforms.dedup();
    }
    found
}

pub fn today() -> NaiveDate {
    Local::now().date_naive()
}

pub struct UpcomingView {
    scroll: ScrollHandle,
}

impl UpcomingView {
    pub fn new() -> Self {
        Self {
            scroll: ScrollHandle::new(),
        }
    }
}

impl Render for UpcomingView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = AppState::get(cx);
        // One period after the other, in the order `upcoming` gives.
        let mut periods: Vec<(String, Vec<Tile>)> = Vec::new();
        let mut on = wished_on(state);
        for (wish, release) in upcoming(state, today()) {
            let period = format::release_period(release);
            let wished = on.remove(&same_game(&wish)).unwrap_or_default();
            // Steam has most wishes, and its art is wide.
            let tile = Tile::upcoming(&wish, release, wished, state).shaped(Shape::Wide);
            match periods.last_mut() {
                Some((last, tiles)) if *last == period => tiles.push(tile),
                _ => periods.push((period, vec![tile])),
            }
        }
        let body = if periods.is_empty() {
            empty_state(
                IconName::Calendar,
                "Nenhum lançamento à vista",
                "Os desejados que ainda não saíram aparecem aqui, com a data que a loja informa.",
            )
            .into_any_element()
        } else {
            let groups: Vec<_> = periods
                .into_iter()
                .map(|(period, tiles)| {
                    v_flex()
                        .flex_none()
                        .gap_4()
                        .child(group_heading(None, period, tiles.len()))
                        .child(tiles::render(tiles, window, cx))
                })
                .collect();
            let content = v_flex().px(PAGE_PADDING).gap_8().pb_8().children(groups);
            scroll_area("upcoming-scroll", &self.scroll, content).into_any_element()
        };
        v_flex()
            .size_full()
            .pt_6()
            .gap_5()
            .child(
                page_header(
                    "Lançamentos",
                    "Os desejados que ainda vão sair, com a data que a loja dá e a lista de cada um",
                )
                .px(PAGE_PADDING),
            )
            .child(toolbar(div(), layout_toggle(cx)).px(PAGE_PADDING))
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    use chrono::DateTime;
    use uroboros_shared::{
        AccountList, DatePrecision, Game, GameInput, GameStatus, Library, Platform, PlatformGame,
        Release,
    };

    use super::{AppState, NaiveDate, upcoming, wished_on};

    fn day(text: &str) -> NaiveDate {
        text.parse().unwrap()
    }

    fn wished(id: &str, release: Option<Release>, game_id: Option<i64>) -> PlatformGame {
        PlatformGame {
            list: AccountList::Wishlist,
            release,
            game_id,
            ..PlatformGame::new(Platform::Steam, id.into(), id.into())
        }
    }

    fn game(id: i64, title: &str, release_date: Option<&str>) -> Game {
        Game {
            id,
            data: GameInput {
                title: title.into(),
                status: Some(GameStatus::Wishlist),
                release_date: release_date.map(day),
                ..GameInput::default()
            },
            time_to_beat: None,
            created_at: DateTime::UNIX_EPOCH,
            updated_at: DateTime::UNIX_EPOCH,
        }
    }

    #[test]
    fn orders_what_is_coming_and_leaves_out_what_is_out_or_unknown() {
        let library = Library {
            games: vec![
                game(1, "Linked", Some("2027-01-10")),
                game(2, "Catalogue Only", Some("2027-02-01")),
                game(3, "Already Out", Some("2026-01-01")),
                game(4, "No Date Known", None),
            ],
            platform_games: vec![
                wished(
                    "year",
                    Some(Release::within(day("2027-01-01"), DatePrecision::Year)),
                    None,
                ),
                wished("tba", Some(Release::coming()), None),
                wished(
                    "quarter",
                    Some(Release::within(day("2027-02-01"), DatePrecision::Quarter)),
                    None,
                ),
                wished("day", Some(Release::on(day("2027-03-31"))), None),
                wished("released", Some(Release::on(day("2026-06-01"))), None),
                // No date of its own: the catalogue game it is linked to has one.
                wished("linked", None, Some(1)),
                PlatformGame {
                    platform: Platform::Playstation,
                    ..wished("linked again", None, Some(1))
                },
                wished("unknown", None, None),
            ],
            finished: vec![],
            ..Default::default()
        };
        let state = AppState::for_tests(library);
        let found = upcoming(&state, day("2026-12-13"));
        let titles: Vec<&str> = found.iter().map(|(wish, _)| wish.title()).collect();
        assert_eq!(
            titles,
            ["linked", "Catalogue Only", "day", "quarter", "year", "tba"]
        );
        // Only one copy of the linked game is listed, but both of its wishlists are known.
        let on = wished_on(&state);
        assert_eq!(on["1"], [Platform::Steam, Platform::Playstation]);
        assert_eq!(on["day"], [Platform::Steam]);
        assert!(!on.contains_key("2"));
    }
}
