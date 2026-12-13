//! "Biblioteca": the whole catalogue. Playthroughs come first, grouped by the year they ended, and
//! then the games that are not finished, by where they stand.

use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
};

use chrono::{DateTime, Datelike, NaiveDate, Utc};
use gamelog_shared::{FinishedEntry, Game, GameInput, GameStatus};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::{prelude::*, *};

use crate::{
    format,
    state::AppState,
    theme::{self, color},
    views::{
        finished_form::FinishedForm,
        game_form::GameForm,
        tiles::{self, PAGE_PADDING, Tile},
    },
    widgets::{
        chip, empty_state, layout_toggle, page_header, scroll_area, sort_menu, system_chip, tag,
        toolbar,
    },
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Filter {
    #[default]
    All,
    Finished,
    /// For the statuses without a page of their own.
    Status(GameStatus),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Sort {
    /// The only one that shows the groups.
    #[default]
    Finished,
    Rating,
    Title,
    Added,
    Released,
}

const SORTS: [(Sort, &str); 5] = [
    (Sort::Finished, "Zerados por último"),
    (Sort::Rating, "Maior nota"),
    (Sort::Title, "Título"),
    (Sort::Added, "Adicionados por último"),
    (Sort::Released, "Lançamento"),
];

/// What a run of tiles has in common. The order is the one of the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Group {
    Playing,
    Year(Reverse<i32>),
    UnknownYear,
    Paused,
    Dropped,
    Backlog,
    Wishlist,
    NoStatus,
}

impl Group {
    fn finished(on: Option<NaiveDate>) -> Self {
        on.map_or(Self::UnknownYear, |date| Self::Year(Reverse(date.year())))
    }

    fn unfinished(status: Option<GameStatus>) -> Self {
        match status {
            Some(GameStatus::Playing) => Self::Playing,
            Some(GameStatus::Paused) => Self::Paused,
            Some(GameStatus::Dropped) => Self::Dropped,
            Some(GameStatus::Backlog) => Self::Backlog,
            Some(GameStatus::Wishlist) => Self::Wishlist,
            None => Self::NoStatus,
        }
    }

    fn title(self) -> String {
        let status = match self {
            Self::Year(Reverse(year)) => return year.to_string(),
            Self::UnknownYear => return "Zerados sem data".to_owned(),
            Self::NoStatus => return "Sem situação".to_owned(),
            Self::Playing => GameStatus::Playing,
            Self::Paused => GameStatus::Paused,
            Self::Dropped => GameStatus::Dropped,
            Self::Backlog => GameStatus::Backlog,
            Self::Wishlist => GameStatus::Wishlist,
        };
        format::status_group(status).to_owned()
    }
}

/// A playthrough, or a game that is not finished.
struct Item {
    group: Group,
    rating: Option<u8>,
    released: Option<NaiveDate>,
    added: (DateTime<Utc>, i64),
    tile: Tile,
}

pub struct LibraryView {
    filter: Filter,
    system: Option<SharedString>,
    sort: Sort,
    scroll: ScrollHandle,
}

/// Every playthrough with its game and its tile, the latest finish first.
pub fn latest(state: &AppState) -> impl Iterator<Item = (&FinishedEntry, &Game, Tile)> {
    let games = state.games_by_id();
    // The library comes with the latest finish first, so count from the end.
    let mut times: HashMap<i64, usize> = HashMap::new();
    let mut time_of: HashMap<i64, usize> = HashMap::new();
    for entry in state.library.finished.iter().rev() {
        let time = times.entry(entry.data.game_id).or_default();
        *time += 1;
        time_of.insert(entry.id, *time);
    }
    state.library.finished.iter().filter_map(move |entry| {
        let game = *games.get(&entry.data.game_id)?;
        Some((entry, game, Tile::finished(entry, game, time_of[&entry.id])))
    })
}

/// Games with something left to do, including those being replayed, and those never finished.
fn unfinished(state: &AppState) -> impl Iterator<Item = &Game> {
    let finished: HashSet<i64> = state
        .library
        .finished
        .iter()
        .map(|entry| entry.data.game_id)
        .collect();
    state
        .library
        .games
        .iter()
        .filter(move |game| game.data.status.is_some() || !finished.contains(&game.id))
}

impl LibraryView {
    pub fn new() -> Self {
        Self {
            filter: Filter::default(),
            system: None,
            sort: Sort::default(),
            scroll: ScrollHandle::new(),
        }
    }

    fn items(&self, cx: &App) -> Vec<Item> {
        let state = AppState::get(cx);
        let on_system = |system: &Option<String>| {
            self.system
                .as_ref()
                .is_none_or(|wanted| system.as_deref() == Some(wanted.as_ref()))
        };
        let playthroughs = latest(state)
            .filter(|(entry, ..)| {
                !matches!(self.filter, Filter::Status(_)) && on_system(&entry.data.platform)
            })
            .map(|(entry, game, tile)| Item {
                group: Group::finished(entry.data.finished_on),
                rating: entry.data.rating,
                released: game.data.release_date,
                added: (game.created_at, game.id),
                tile,
            });
        let mut games: Vec<Item> = unfinished(state)
            .filter(|game| match self.filter {
                Filter::All => true,
                Filter::Finished => false,
                Filter::Status(status) => game.data.status == Some(status),
            })
            .filter(|game| on_system(&game.data.platform))
            .map(|game| Item {
                group: Group::unfinished(game.data.status),
                rating: None,
                released: game.data.release_date,
                added: (game.created_at, game.id),
                tile: Tile::catalogued(game, state),
            })
            .collect();
        games.sort_by_key(|item| Reverse(item.added));
        let mut items: Vec<Item> = playthroughs.chain(games).collect();
        match self.sort {
            // Stable, so each group keeps the latest first.
            Sort::Finished => items.sort_by_key(|item| item.group),
            Sort::Rating => items.sort_by_key(|item| Reverse(item.rating)),
            Sort::Title => items.sort_by_key(|item| format::fold(&item.tile.title)),
            Sort::Added => items.sort_by_key(|item| Reverse(item.added)),
            Sort::Released => items.sort_by_key(|item| Reverse(item.released)),
        }
        items
    }

    fn filters(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let state = AppState::get(cx);
        let finished = state.library.finished.len();
        let mut filters = vec![
            // Without a number: a game finished twice is here twice, so it would not match the header.
            (Filter::All, "Todos".to_owned()),
            (Filter::Finished, format!("Zerados {finished}")),
        ];
        for status in [GameStatus::Playing, GameStatus::Paused, GameStatus::Dropped] {
            let filter = Filter::Status(status);
            let count = state.count_with_status(status);
            if count > 0 || self.filter == filter {
                filters.push((filter, format!("{} {count}", format::status_group(status))));
            }
        }
        h_flex()
            .flex_wrap()
            .gap_2()
            .children(
                filters
                    .into_iter()
                    .enumerate()
                    .map(|(index, (filter, label))| {
                        chip(("filter", index), label, self.filter == filter).on_click(cx.listener(
                            move |this, _, _, cx| {
                                this.filter = filter;
                                this.scroll.set_offset(Point::default());
                                cx.notify();
                            },
                        ))
                    }),
            )
    }

    fn systems(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let systems = AppState::get(cx).known_systems();
        h_flex()
            .flex_none()
            .flex_wrap()
            .gap_2()
            .children(systems.into_iter().map(|system| {
                let selected = self.system.as_ref() == Some(&system);
                system_chip(
                    SharedString::from(format!("system-{system}")),
                    &system,
                    system.clone(),
                    selected,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.system = (!selected).then(|| system.clone());
                    this.scroll.set_offset(Point::default());
                    cx.notify();
                }))
            }))
    }
}

impl Render for LibraryView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let library = &AppState::get(cx).library;
        let (total, finished) = (library.games.len(), library.finished.len());
        let items = self.items(cx);

        let body = if items.is_empty() {
            let (title, text) = if total == 0 {
                (
                    "Nenhum jogo ainda",
                    "Use a busca no topo para achar um jogo, ou registre o primeiro que você zerou.",
                )
            } else {
                ("Nada encontrado", "Nenhum jogo combina com esses filtros.")
            };
            empty_state(IconName::LibraryBig, title, text).into_any_element()
        } else {
            let groups: Vec<Div> = if self.sort == Sort::Finished {
                group(items)
                    .into_iter()
                    .map(|(group, tiles)| {
                        v_flex()
                            .flex_none()
                            .gap_4()
                            .child(group_heading(group, tiles.len()))
                            .child(tiles::render(tiles, window, cx))
                    })
                    .collect()
            } else {
                let tiles = items.into_iter().map(|item| item.tile).collect();
                vec![tiles::render(tiles, window, cx)]
            };
            let content = v_flex().px(PAGE_PADDING).gap_8().pb_8().children(groups);
            scroll_area("library-scroll", &self.scroll, content).into_any_element()
        };

        let view = cx.entity().downgrade();
        v_flex()
            .size_full()
            .pt_6()
            .gap_5()
            .child(
                page_header(
                    "Biblioteca",
                    format!(
                        "{}, {}",
                        format::count(total, "jogo", "jogos"),
                        format::count(finished, "zerado", "zerados")
                    ),
                )
                .px(PAGE_PADDING)
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            Button::new("add-game")
                                .icon(IconName::Plus)
                                .label("Adicionar jogo")
                                .on_click(|_, window, cx| {
                                    let game = GameInput {
                                        status: Some(GameStatus::Backlog),
                                        ..Default::default()
                                    };
                                    GameForm::open_new(game, window, cx);
                                }),
                        )
                        .child(
                            Button::new("add-finished")
                                .primary()
                                .icon(IconName::Trophy)
                                .label("Registrar zerado")
                                .on_click(|_, window, cx| FinishedForm::open_new(None, window, cx)),
                        ),
                ),
            )
            .child(
                v_flex()
                    .flex_none()
                    .gap_3()
                    .px(PAGE_PADDING)
                    .child(toolbar(
                        self.filters(cx),
                        h_flex()
                            .gap_2()
                            .child(sort_menu(&SORTS, self.sort, move |sort, cx| {
                                view.update(cx, |view, cx| {
                                    view.sort = sort;
                                    cx.notify();
                                })
                                .ok();
                            }))
                            .child(layout_toggle(cx)),
                    ))
                    .child(self.systems(cx)),
            )
            .child(body)
    }
}

/// The input is already ordered, so items of one group are neighbours.
fn group(items: Vec<Item>) -> Vec<(Group, Vec<Tile>)> {
    let mut groups: Vec<(Group, Vec<Tile>)> = Vec::new();
    for item in items {
        match groups.last_mut() {
            Some((current, tiles)) if *current == item.group => tiles.push(item.tile),
            _ => groups.push((item.group, vec![item.tile])),
        }
    }
    groups
}

fn group_heading(group: Group, count: usize) -> impl IntoElement {
    h_flex()
        .gap_3()
        .child(
            div()
                .text_size(px(22.))
                .font_weight(FontWeight::BOLD)
                .text_color(color(theme::STRONG))
                .child(group.title()),
        )
        .child(tag(count.to_string()))
        .child(div().flex_1().h(px(1.)).bg(color(theme::BORDER)))
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;
    use gamelog_shared::GameStatus;

    use super::Group;

    #[test]
    fn orders_the_groups_of_the_page() {
        let year = |year| Group::finished(NaiveDate::from_ymd_opt(year, 1, 1));
        let mut groups = [
            Group::unfinished(None),
            Group::unfinished(Some(GameStatus::Backlog)),
            year(2024),
            Group::finished(None),
            year(2026),
            Group::unfinished(Some(GameStatus::Playing)),
        ];
        groups.sort();
        assert_eq!(
            groups.map(Group::title),
            [
                "Jogando",
                "2026",
                "2024",
                "Zerados sem data",
                "Backlog",
                "Sem situação"
            ]
        );
    }
}
