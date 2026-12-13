//! "Biblioteca": the whole catalogue. Playthroughs come first, grouped by the year they ended, and
//! then the games that are not finished, by where they stand.

use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
};

use chrono::{DateTime, Datelike, NaiveDate, Utc};
use gamelog_shared::{FinishedEntry, Game, GameStatus};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Icon,
    button::{Button, ButtonVariants as _},
    h_flex,
    tooltip::Tooltip,
    v_flex,
};
use gpui_kit::{prelude::*, *};

use crate::{
    format,
    state::{AppState, Route},
    views::{
        add_game::AddGame,
        tiles::{self, PAGE_PADDING, Tile},
    },
    widgets::{
        choice, choices, empty_state, group_heading, layout_toggle, page_header, scroll_area,
        sort_menu, system_choice, toggle, toolbar,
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
    /// Only the games of this genre, chosen on the page of a game.
    genre: Option<SharedString>,
    /// Only what Steam has on this computer, ready to start.
    only_installed: bool,
    sort: Sort,
    scroll: ScrollHandle,
    _genre_asked: Subscription,
}

/// Asks the library to show the games of a genre.
pub struct ShowGenre(SharedString);

impl EventEmitter<ShowGenre> for AppState {}

/// Opens the library on the games of `genre`, with no other filter in the way.
pub fn show_genre(genre: SharedString, cx: &mut App) {
    AppState::global(cx).update(cx, |_, cx| cx.emit(ShowGenre(genre)));
    AppState::navigate(Route::Library, cx);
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
    pub fn new(cx: &mut Context<Self>) -> Self {
        let asked = cx.subscribe(&AppState::global(cx), |this, _, ShowGenre(genre), cx| {
            this.filter = Filter::All;
            this.system = None;
            this.choose_genre(Some(genre.clone()), cx);
        });
        Self {
            filter: Filter::default(),
            system: None,
            genre: None,
            only_installed: false,
            sort: Sort::default(),
            scroll: ScrollHandle::new(),
            _genre_asked: asked,
        }
    }

    fn is_shown(&self, game: &Game, state: &AppState) -> bool {
        self.of_genre(game) && (!self.only_installed || state.installed_of(game.id).is_some())
    }

    fn of_genre(&self, game: &Game) -> bool {
        self.genre.as_ref().is_none_or(|wanted| {
            game.data
                .genres
                .iter()
                .any(|genre| genre == wanted.as_ref())
        })
    }

    fn choose_genre(&mut self, genre: Option<SharedString>, cx: &mut Context<Self>) {
        self.genre = genre;
        self.scroll.set_offset(Point::default());
        cx.notify();
    }

    fn on_system(&self, system: &Option<String>) -> bool {
        self.system
            .as_ref()
            .is_none_or(|wanted| system.as_deref() == Some(wanted.as_ref()))
    }

    fn items(&self, cx: &App) -> Vec<Item> {
        let state = AppState::get(cx);
        let playthroughs = latest(state)
            .filter(|(entry, game, _)| {
                !matches!(self.filter, Filter::Status(_))
                    && self.on_system(&entry.data.platform)
                    && self.is_shown(game, state)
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
            .filter(|game| self.on_system(&game.data.platform) && self.is_shown(game, state))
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
        // How many of the chosen system each one shows.
        let finished = latest(state)
            .filter(|(entry, game, _)| {
                self.on_system(&entry.data.platform) && self.is_shown(game, state)
            })
            .count();
        let mut filters = vec![
            // Without a number: a game finished twice is here twice, so it would not match the header.
            (Filter::All, "Todos".to_owned()),
            (Filter::Finished, format!("Zerados {finished}")),
        ];
        for status in [GameStatus::Playing, GameStatus::Paused, GameStatus::Dropped] {
            let filter = Filter::Status(status);
            let count = state
                .with_status(status)
                .filter(|game| self.on_system(&game.data.platform) && self.is_shown(game, state))
                .count();
            if state.count_with_status(status) > 0 || self.filter == filter {
                filters.push((filter, format!("{} {count}", format::status_group(status))));
            }
        }
        choices(
            filters
                .into_iter()
                .enumerate()
                .map(|(index, (filter, label))| {
                    choice(("filter", index), label, self.filter == filter).on_click(cx.listener(
                        move |this, _, _, cx| {
                            this.filter = filter;
                            this.scroll.set_offset(Point::default());
                            cx.notify();
                        },
                    ))
                }),
        )
    }

    /// Not there while Steam has none of the catalogue on this computer.
    fn installed_filter(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let state = AppState::get(cx);
        let installed = (state.library.games.iter())
            .filter(|game| state.installed_of(game.id).is_some())
            .count();
        (installed > 0 || self.only_installed).then(|| {
            let label = format!("Instalados {installed}");
            toggle("installed", label, self.only_installed).on_click(cx.listener(
                |this, _, _, cx| {
                    this.only_installed = !this.only_installed;
                    this.scroll.set_offset(Point::default());
                    cx.notify();
                },
            ))
        })
    }

    fn choose_system(&mut self, system: Option<SharedString>, cx: &mut Context<Self>) {
        self.system = system;
        self.scroll.set_offset(Point::default());
        cx.notify();
    }

    fn systems(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let systems = AppState::get(cx).known_systems();
        let every = choice("every-system", "Todos os sistemas", self.system.is_none())
            .on_click(cx.listener(|this, _, _, cx| this.choose_system(None, cx)))
            .into_any_element();
        let systems = systems.into_iter().map(|system| {
            system_choice(
                SharedString::from(format!("system-{system}")),
                &system,
                system.clone(),
                self.system.as_ref() == Some(&system),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                this.choose_system(Some(system.clone()), cx);
            }))
            .into_any_element()
        });
        // The genre is chosen elsewhere, so here it can only be taken away.
        let genre = self.genre.clone().map(|genre| {
            choice("genre", format!("Gênero: {genre}"), true)
                .gap_1p5()
                .child(Icon::new(IconName::X).size_3p5())
                .tooltip(|window, cx| Tooltip::new("Mostrar todos os gêneros").build(window, cx))
                .on_click(cx.listener(|this, _, _, cx| this.choose_genre(None, cx)))
                .into_any_element()
        });
        let options: Vec<AnyElement> = genre
            .into_iter()
            .chain(std::iter::once(every))
            .chain(systems)
            .collect();
        choices(options)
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
                    "Use a busca no topo para achar um jogo ou clique em Adicionar jogo.",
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
                            .child(group_heading(None, group.title(), tiles.len()))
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
                    Button::new("add-game")
                        .primary()
                        .icon(IconName::Plus)
                        .label("Adicionar jogo")
                        .on_click(|_, window, cx| {
                            AddGame::open(GameStatus::Backlog, window, cx);
                        }),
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
                            .children(self.installed_filter(cx))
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
