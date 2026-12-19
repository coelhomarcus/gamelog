//! The diary: the whole catalogue on one page, as a wall of covers. Its tabs are the shelves, and
//! what narrows them down is above the covers. There is nothing beside it: the covers are the page.

use crate::widgets::Button;
use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
};

use chrono::{Datelike as _, Local, NaiveDate};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Disableable as _, Icon, VirtualListScrollHandle, h_flex,
    input::{Input, InputEvent, InputState},
    v_flex,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{Collection, FinishedEntry, Game, GameStatus};

use crate::{
    format,
    hint::Hint as _,
    menu::{Dropdown, Menu, MenuItem},
    nav::{Route, Shelf},
    profile,
    state::{AppState, Phase},
    systems,
    views::{
        collections,
        finish_picker::FinishPicker,
        game_form::text_input,
        page_head,
        tiles::{self, Group, Head, PAGE_PADDING, Tile},
    },
    widgets::{
        Glassy as _, choice, choices, empty_state, layout_toggle, profile_picture, sort_menu, tab,
        tab_bar, toggle,
    },
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sort {
    /// The games finished most lately first, then the rest as they were added.
    Finished,
    Added,
    Played,
    Title,
    Rating,
    Released,
    /// The least time to beat first.
    Shortest,
    /// Those queued to play next first, in the order of the queue, then the rest as they were added.
    UpNext,
}

type Sorts = &'static [(Sort, &'static str, IconName)];

const EVERY: Sorts = &[
    (Sort::Finished, "Zerados por último", IconName::Trophy),
    (Sort::Played, "Jogados por último", IconName::Play),
    (Sort::Added, "Adicionados por último", IconName::Plus),
    (Sort::Rating, "Maior nota", IconName::Star),
    (Sort::Title, "Título", IconName::ArrowDownAZ),
    (Sort::Released, "Lançamento", IconName::CalendarDays),
];
const FINISHED: Sorts = &[
    (Sort::Finished, "Zerados por último", IconName::Trophy),
    (Sort::Rating, "Maior nota", IconName::Star),
    (Sort::Title, "Título", IconName::ArrowDownAZ),
];
const PLAYING: Sorts = &[
    (Sort::Played, "Jogados por último", IconName::Play),
    (Sort::Added, "Adicionados por último", IconName::Plus),
    (Sort::Title, "Título", IconName::ArrowDownAZ),
];
const BACKLOG: Sorts = &[
    (Sort::UpNext, "Próximos a jogar", IconName::ListOrdered),
    (Sort::Added, "Adicionados por último", IconName::Plus),
    (Sort::Shortest, "Mais curtos", IconName::Clock),
    (Sort::Title, "Título", IconName::ArrowDownAZ),
    (Sort::Released, "Lançamento", IconName::CalendarDays),
];
const OTHERS: Sorts = &[
    (Sort::Added, "Adicionados por último", IconName::Plus),
    (Sort::Played, "Jogados por último", IconName::Play),
    (Sort::Title, "Título", IconName::ArrowDownAZ),
];

/// The orders that make sense on a shelf. It starts with the first.
fn sorts_of(shelf: Option<Shelf>) -> Sorts {
    match shelf {
        None => EVERY,
        Some(Shelf::Finished) => FINISHED,
        Some(Shelf::Playing | Shelf::Ongoing) => PLAYING,
        Some(Shelf::Backlog) => BACKLOG,
        Some(Shelf::Paused | Shelf::Dropped | Shelf::NoStatus) => OTHERS,
    }
}

/// When a game was finished, as "Zerados" is divided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Period {
    Year(i32),
    /// Nobody remembers when.
    Undated,
}

impl Period {
    fn of(entry: &FinishedEntry) -> Self {
        (entry.data.finished_on).map_or(Self::Undated, |date| Self::Year(date.year()))
    }

    fn title(self) -> SharedString {
        match self {
            Self::Year(year) => year.to_string().into(),
            Self::Undated => "Sem data".into(),
        }
    }
}

/// Every year with a finish and how many it has, the latest first and those without a date last.
fn periods(entries: &[FinishedEntry]) -> Vec<(Period, usize)> {
    let mut periods: Vec<(Period, usize)> = Vec::new();
    for period in entries.iter().map(Period::of) {
        match periods.iter_mut().find(|(other, _)| *other == period) {
            Some((_, count)) => *count += 1,
            None => periods.push((period, 1)),
        }
    }
    periods.sort_by_key(|(period, _)| match period {
        Period::Year(year) => (false, Reverse(*year)),
        Period::Undated => (true, Reverse(0)),
    });
    periods
}

/// The tiles of each year, in the order they come, those without a date last.
fn by_year(tiles: Vec<(Period, Tile)>) -> Vec<Group> {
    let mut years: Vec<(Period, Vec<Tile>)> = Vec::new();
    for (period, tile) in tiles {
        match years.iter_mut().find(|(other, _)| *other == period) {
            Some((_, tiles)) => tiles.push(tile),
            None => years.push((period, vec![tile])),
        }
    }
    years.sort_by_key(|(period, _)| *period == Period::Undated);
    (years.into_iter())
        .map(|(period, tiles)| Group {
            title: Some(period.title()),
            tiles,
        })
        .collect()
}

/// Games whose time to beat is not known go last, as they came.
fn shortest_first(games: &mut [&Game]) {
    games.sort_by_key(|game| {
        game.time_to_beat
            .as_ref()
            .and_then(|time| time.main)
            .unwrap_or(u32::MAX)
    });
}

/// A finish and which one it is of its game: 2 for the second time, and so on.
type Finish<'a> = (&'a FinishedEntry, usize);

/// Every playthrough, the latest finish first.
fn finishes(state: &AppState) -> Vec<Finish<'_>> {
    // The library comes with the latest finish first, so count from the end.
    let mut times: HashMap<i64, usize> = HashMap::new();
    let mut finishes: Vec<Finish> = (state.library.finished.iter().rev())
        .map(|entry| {
            let time = times.entry(entry.data.game_id).or_default();
            *time += 1;
            (entry, *time)
        })
        .collect();
    finishes.reverse();
    finishes
}

/// The games finished at least once.
fn finished_games(state: &AppState) -> HashSet<i64> {
    (state.library.finished.iter())
        .map(|entry| entry.data.game_id)
        .collect()
}

pub struct DiaryView {
    search: Entity<InputState>,
    system: Option<SharedString>,
    /// Only the games of this genre, chosen on the page of a game.
    genre: Option<SharedString>,
    /// Only the games of this collection.
    collection: Option<i64>,
    /// On the backlog, only what Steam sells for less right now.
    only_on_sale: bool,
    /// On "Zerados", only this year.
    period: Option<Period>,
    /// The order chosen for each shelf.
    sorts: Vec<(Option<Shelf>, Sort)>,
    scroll: VirtualListScrollHandle,
    /// The shelf on screen, to start each one at its top.
    shown: Option<Shelf>,
    _search_changed: Subscription,
    _filter_asked: Subscription,
}

/// A shortcut from another page starts with a clean set of filters, and maybe one of its own.
#[derive(Default)]
struct ShowDiary {
    genre: Option<SharedString>,
    collection: Option<i64>,
}

impl EventEmitter<ShowDiary> for AppState {}

/// Opens the diary on the games of `genre`, with no other filter in the way.
pub fn show_genre(genre: SharedString, cx: &mut App) {
    let shown = ShowDiary {
        genre: Some(genre),
        ..ShowDiary::default()
    };
    AppState::global(cx).update(cx, |_, cx| cx.emit(shown));
    AppState::navigate(Route::Catalogue, cx);
}

/// Opens the diary on the games of a collection, with no other filter in the way.
pub fn show_collection(collection: i64, cx: &mut App) {
    let shown = ShowDiary {
        collection: Some(collection),
        ..ShowDiary::default()
    };
    AppState::global(cx).update(cx, |_, cx| cx.emit(shown));
    AppState::navigate(Route::Catalogue, cx);
}

pub(super) fn show_playing(cx: &mut App) {
    AppState::global(cx).update(cx, |_, cx| cx.emit(ShowDiary::default()));
    AppState::navigate(Route::Shelf(Shelf::Playing), cx);
}

impl DiaryView {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = text_input("", "Buscar no Backlog", window, cx);
        let asked = cx.subscribe_in(
            &AppState::global(cx),
            window,
            |this, _, shown: &ShowDiary, window, cx| {
                this.clear(window, cx);
                this.genre = shown.genre.clone();
                this.collection = shown.collection;
            },
        );
        Self {
            _search_changed: cx.subscribe(&search, |this, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    this.back_to_top(cx);
                }
            }),
            search,
            system: None,
            genre: None,
            collection: None,
            only_on_sale: false,
            period: None,
            sorts: Vec::new(),
            scroll: VirtualListScrollHandle::new(),
            shown: None,
            _filter_asked: asked,
        }
    }

    fn back_to_top(&mut self, cx: &mut Context<Self>) {
        self.scroll.set_offset(Point::default());
        cx.notify();
    }

    /// Takes every filter away.
    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.search
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.system = None;
        self.genre = None;
        self.collection = None;
        self.only_on_sale = false;
        self.period = None;
        self.back_to_top(cx);
    }

    fn sort_of(&self, shelf: Option<Shelf>) -> Sort {
        (self.sorts.iter())
            .find(|(other, _)| *other == shelf)
            .map_or(sorts_of(shelf)[0].0, |(_, sort)| *sort)
    }

    fn set_sort(&mut self, shelf: Option<Shelf>, sort: Sort, cx: &mut Context<Self>) {
        self.sorts.retain(|(other, _)| *other != shelf);
        self.sorts.push((shelf, sort));
        cx.notify();
    }

    /// The games that pass the filters every shelf has, but for the system: a playthrough has its
    /// own.
    fn found<'a>(&self, state: &'a AppState, cx: &App) -> Vec<&'a Game> {
        let query = self.search.read(cx).value();
        let is_searched = !query.trim().is_empty();
        let members: Option<HashSet<i64>> = self
            .chosen_collection(state)
            .map(|collection| collection.game_ids.iter().copied().collect());
        (state.library.games.iter())
            .filter(|game| members.as_ref().is_none_or(|ids| ids.contains(&game.id)))
            .filter(|game| !is_searched || format::matches(&game.data.title, &query))
            .filter(|game| {
                self.genre.as_ref().is_none_or(|wanted| {
                    (game.data.genres.iter()).any(|genre| genre == wanted.as_ref())
                })
            })
            .collect()
    }

    /// The collection chosen, while it still exists.
    fn chosen_collection<'a>(&self, state: &'a AppState) -> Option<&'a Collection> {
        let id = self.collection?;
        (state.library.collections.iter()).find(|collection| collection.id == id)
    }

    fn is_of_system(&self, system: Option<&str>) -> bool {
        (self.system.as_ref()).is_none_or(|wanted| system == Some(wanted.as_ref()))
    }

    /// What is on screen, and how many each shelf has with the filters, "Todos" first.
    fn shelve(&self, shelf: Option<Shelf>, cx: &App) -> (Vec<Group>, Vec<(Option<Shelf>, usize)>) {
        let state = AppState::get(cx);
        let finishes = finishes(state);
        // The last time each game was finished says the most about it.
        let mut latest: HashMap<i64, Finish> = HashMap::new();
        for finish in &finishes {
            latest.entry(finish.0.data.game_id).or_insert(*finish);
        }
        let found = self.found(state, cx);
        let by_id: HashMap<i64, &Game> = found.iter().map(|game| (game.id, *game)).collect();
        let finishes: Vec<(Finish, &Game)> = (finishes.into_iter())
            .filter(|(entry, _)| self.is_of_system(entry.data.platform.as_deref()))
            .filter_map(|finish| Some((finish, *by_id.get(&finish.0.data.game_id)?)))
            .collect();
        let games: Vec<&Game> = (found.into_iter())
            .filter(|game| self.is_of_system(game.data.platform.as_deref()))
            .collect();
        let holds = |shelf: Shelf, game: &Game| shelf.holds(game, latest.contains_key(&game.id));

        // A game being replayed is on two shelves, but counts once.
        let every: Vec<&Game> = (games.iter().copied())
            .filter(|game| Shelf::ALL.into_iter().any(|shelf| holds(shelf, game)))
            .collect();
        let mut counts = vec![(None, every.len())];
        counts.extend(Shelf::ALL.map(|shelf| {
            let count = match shelf {
                // Each time counts here, as it has a cover of its own.
                Shelf::Finished => finishes.len(),
                _ => games.iter().filter(|game| holds(shelf, game)).count(),
            };
            (Some(shelf), count)
        }));

        let sort = self.sort_of(shelf);
        let groups = if shelf == Some(Shelf::Finished) {
            self.finished(finishes, sort)
        } else {
            let mut games: Vec<&Game> = match shelf {
                None => every,
                Some(shelf) => (games.into_iter())
                    .filter(|game| holds(shelf, game))
                    .filter(|game| {
                        shelf != Shelf::Backlog
                            || !self.only_on_sale
                            || state.on_sale(game).is_some()
                    })
                    .collect(),
            };
            sort_games(&mut games, sort, &latest, state);
            let tiles = games.into_iter().map(|game| match shelf {
                Some(Shelf::Backlog) => Tile::to_play(game, state),
                _ => {
                    let finish = latest.get(&game.id).map(|(entry, _)| *entry);
                    Tile::standing(game, finish, shelf.is_none())
                }
            });
            vec![Group::untitled(tiles.collect())]
        };
        let groups = (groups.into_iter())
            .filter(|group| !group.tiles.is_empty())
            .collect();
        (groups, counts)
    }

    /// Every playthrough, under its year while they are in order of time.
    fn finished(&self, mut finishes: Vec<(Finish, &Game)>, sort: Sort) -> Vec<Group> {
        finishes
            .retain(|((entry, _), _)| self.period.is_none_or(|period| Period::of(entry) == period));
        match sort {
            Sort::Rating => {
                finishes.sort_by_key(|((entry, _), _)| Reverse(entry.data.rating));
            }
            Sort::Title => {
                finishes.sort_by_cached_key(|(_, game)| format::fold(&game.data.title));
            }
            _ => {}
        }
        let tiles = (finishes.into_iter())
            .map(|((entry, time), game)| (Period::of(entry), Tile::finished(entry, game, time)));
        if sort == Sort::Finished {
            by_year(tiles.collect())
        } else {
            vec![Group::untitled(tiles.map(|(_, tile)| tile).collect())]
        }
    }

    /// Who the diary is of and what it adds up to, then its shelves and what narrows them down.
    fn head(
        &self,
        shelf: Option<Shelf>,
        counts: &[(Option<Shelf>, usize)],
        is_narrow: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let left = h_flex()
            .flex_none()
            .gap_2()
            .child(
                div().w(px(230.)).child(
                    Input::new(&self.search)
                        .prefix(Icon::new(IconName::Search).size_4())
                        .cleanable(true),
                ),
            )
            .child(self.systems(cx))
            .child(self.collections(cx))
            .when(shelf == Some(Shelf::Finished), |this| {
                this.child(self.years(cx))
            })
            .children(self.genre_chosen(cx));
        let view = cx.entity().downgrade();
        let right = h_flex()
            .flex_none()
            .gap_2()
            .when(shelf == Some(Shelf::Backlog), |this| {
                this.children(self.sale_filter(cx))
            })
            .child(sort_menu(
                sorts_of(shelf),
                self.sort_of(shelf),
                move |sort, cx| {
                    view.update(cx, |view, cx| view.set_sort(shelf, sort, cx))
                        .ok();
                },
            ))
            .child(layout_toggle(cx));
        let filters = if is_narrow {
            v_flex()
                .gap(page_head::FILTERS_GAP)
                .child(left.h(page_head::FILTERS))
                .child(right.h(page_head::FILTERS))
        } else {
            page_head::filters(left, right)
        };
        page_head::layout(summary(cx), shelves(shelf, counts, cx), filters)
    }

    fn systems(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let current = self.system.clone();
        let label = current.clone().unwrap_or_else(|| "Sistema".into());
        let button = Button::new("system")
            .glassy()
            .icon(systems::icon(&label))
            .label(label)
            .dropdown_caret(true);
        let view = cx.entity().downgrade();
        Dropdown::new(
            "system",
            move |is_open| button.glassy_open(is_open),
            move |_, cx| {
                let pick = |system: Option<SharedString>| {
                    let view = view.clone();
                    move |_: &mut Window, cx: &mut App| {
                        view.update(cx, |view, cx| {
                            view.system = system.clone();
                            view.back_to_top(cx);
                        })
                        .ok();
                    }
                };
                let every = MenuItem::new("Todos os sistemas", IconName::Gamepad2)
                    .checked(current.is_none())
                    .on_click(pick(None));
                let mut platforms = AppState::get(cx).known_systems();
                // Match the platform selector, keeping legacy names at the end.
                platforms.sort_by_key(|code| systems::order(code));
                platforms.into_iter().fold(
                    Menu::new().min_w(px(234.)).item(every).separator(),
                    |menu, system| {
                        menu.item(
                            MenuItem::new(systems::label(&system), systems::icon(&system))
                                .checked(current.as_ref() == Some(&system))
                                .on_click(pick(Some(system))),
                        )
                    },
                )
            },
        )
    }

    /// Which collection to show, and the way to make, rename and remove them.
    fn collections(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let chosen = self.chosen_collection(AppState::get(cx)).cloned();
        let label: SharedString = chosen.as_ref().map_or_else(
            || "Coleção".into(),
            |collection| collection.name.clone().into(),
        );
        let icon = match chosen {
            Some(_) => IconName::FolderOpen,
            None => IconName::Folder,
        };
        let button = Button::new("collection")
            .glassy()
            .icon(icon)
            .label(label)
            .dropdown_caret(true);
        let view = cx.entity().downgrade();
        Dropdown::new(
            "collection",
            move |is_open| button.glassy_open(is_open),
            move |_, cx| {
                let current = chosen.as_ref().map(|collection| collection.id);
                let pick = |collection: Option<i64>| {
                    let view = view.clone();
                    move |_: &mut Window, cx: &mut App| {
                        view.update(cx, |view, cx| {
                            view.collection = collection;
                            view.back_to_top(cx);
                        })
                        .ok();
                    }
                };
                let every = MenuItem::new("Todos os jogos", IconName::LibraryBig)
                    .checked(current.is_none())
                    .on_click(pick(None));
                let collections = &AppState::get(cx).library.collections;
                let menu = collections.iter().fold(
                    Menu::new().min_w(px(234.)).item(every).separator(),
                    |menu, collection| {
                        let label = format!("{}  ({})", collection.name, collection.game_ids.len());
                        menu.item(
                            MenuItem::new(label, IconName::Folder)
                                .checked(current == Some(collection.id))
                                .on_click(pick(Some(collection.id))),
                        )
                    },
                );
                let menu = menu.separator().item(
                    MenuItem::new("Nova coleção…", IconName::Plus)
                        .on_click(|window, cx| collections::name_dialog(None, None, window, cx)),
                );
                match chosen.clone() {
                    Some(collection) => {
                        let renamed = collection.clone();
                        menu.item(
                            MenuItem::new("Renomear coleção…", IconName::Pencil).on_click(
                                move |window, cx| {
                                    collections::name_dialog(Some(&renamed), None, window, cx)
                                },
                            ),
                        )
                        .item(
                            MenuItem::new("Remover coleção…", IconName::Trash).on_click(
                                move |window, cx| collections::remove(&collection, window, cx),
                            ),
                        )
                    }
                    None => menu,
                }
            },
        )
    }

    fn years(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let current = self.period;
        let label = current.map_or_else(|| "Ano".into(), Period::title);
        let button = Button::new("year")
            .glassy()
            .icon(IconName::CalendarDays)
            .label(label)
            .dropdown_caret(true);
        let view = cx.entity().downgrade();
        Dropdown::new(
            "year",
            move |is_open| button.glassy_open(is_open),
            move |_, cx| {
                let pick = |period: Option<Period>| {
                    let view = view.clone();
                    move |_: &mut Window, cx: &mut App| {
                        view.update(cx, |view, cx| {
                            view.period = period;
                            view.back_to_top(cx);
                        })
                        .ok();
                    }
                };
                let every = MenuItem::new("Todos os anos", IconName::CalendarDays)
                    .checked(current.is_none())
                    .on_click(pick(None));
                (periods(&AppState::get(cx).library.finished).into_iter()).fold(
                    Menu::new().item(every).separator(),
                    |menu, (period, count)| {
                        menu.item(
                            MenuItem::new(
                                format!("{}  ({count})", period.title()),
                                IconName::Calendar,
                            )
                            .checked(current == Some(period))
                            .on_click(pick(Some(period))),
                        )
                    },
                )
            },
        )
    }

    /// The genre is chosen on the page of a game, so here it can only be taken away.
    fn genre_chosen(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let genre = self.genre.clone()?;
        Some(choices(
            Some(0),
            [choice("genre", genre, true)
                .gap_1p5()
                .child(Icon::new(IconName::X).size_3p5())
                .hint("Mostrar todos os gêneros")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.genre = None;
                    this.back_to_top(cx);
                }))],
        ))
    }

    /// Not there while nothing is on sale.
    fn sale_filter(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let state = AppState::get(cx);
        let any_on_sale = state
            .with_status(GameStatus::Backlog)
            .any(|game| state.on_sale(game).is_some());
        (any_on_sale || self.only_on_sale).then(|| {
            toggle("on-sale", "Em promoção", self.only_on_sale).on_click(cx.listener(
                |this, _, _, cx| {
                    this.only_on_sale = !this.only_on_sale;
                    this.back_to_top(cx);
                },
            ))
        })
    }

    /// What is said where the covers would be.
    fn nothing(&self, shelf: Option<Shelf>, cx: &mut Context<Self>) -> Div {
        let state = AppState::get(cx);
        if let Some(collection) = self.chosen_collection(state)
            && collection.game_ids.is_empty()
        {
            return empty_state(
                IconName::FolderOpen,
                format!("{} está vazia", collection.name),
                "Um jogo entra na coleção pela engrenagem da página dele, ou com um clique direito na capa.",
            );
        }
        let finished = finished_games(state);
        let is_hidden = (state.library.games.iter()).any(|game| {
            let is_finished = finished.contains(&game.id);
            match shelf {
                Some(shelf) => shelf.holds(game, is_finished),
                None => (Shelf::ALL.into_iter()).any(|shelf| shelf.holds(game, is_finished)),
            }
        });
        if is_hidden {
            return empty_state(
                IconName::Search,
                "Nada encontrado",
                "Nenhum jogo daqui combina com esses filtros.",
            )
            .child(
                Button::new("clear-filters")
                    .glassy()
                    .mt_2()
                    .label("Limpar filtros")
                    .on_click(cx.listener(|this, _, window, cx| this.clear(window, cx))),
            );
        }
        match shelf {
            Some(Shelf::Finished) => empty_state(
                IconName::Trophy,
                "Nenhum jogo zerado ainda",
                "Quando terminar um jogo, registre aqui. Nada é marcado sozinho.",
            ),
            Some(shelf) => empty_state(
                IconName::Layers,
                format!("Nada em {}", shelf.title()),
                "A situação de um jogo muda na página dele, ou com um clique direito na capa.",
            ),
            None => empty_state(
                IconName::LibraryBig,
                "Seu Backlog está vazio",
                "O primeiro jogo entra pelo + da barra do topo.",
            ),
        }
    }
}

fn sort_games(games: &mut [&Game], sort: Sort, latest: &HashMap<i64, Finish>, state: &AppState) {
    match sort {
        Sort::Finished => {
            // The library lists the finishes the latest first, which also places those without a
            // date as the user recorded them.
            let mut order: HashMap<i64, usize> = HashMap::new();
            for (place, entry) in state.library.finished.iter().enumerate() {
                order.entry(entry.data.game_id).or_insert(place);
            }
            games.sort_by_key(|game| {
                let place = order.get(&game.id).copied().unwrap_or(usize::MAX);
                (place, Reverse((game.created_at, game.id)))
            });
        }
        Sort::Added => games.sort_by_key(|game| Reverse((game.created_at, game.id))),
        // The accounts say when, for the games they measure.
        Sort::Played => games.sort_by_cached_key(|game| {
            let played = state.platform_games_of(game.id);
            Reverse(played.filter_map(|account| account.last_played_at).max())
        }),
        Sort::Title => games.sort_by_cached_key(|game| format::fold(&game.data.title)),
        Sort::Rating => games.sort_by_key(|game| {
            let finish = latest.get(&game.id);
            Reverse(finish.and_then(|(entry, _)| entry.data.rating))
        }),
        Sort::Released => games.sort_by_key(|game| Reverse(game.data.release_date)),
        Sort::Shortest => shortest_first(games),
        Sort::UpNext => {
            let queue = &state.library.up_next;
            games.sort_by_key(|game| {
                let place = queue.iter().position(|id| *id == game.id);
                (
                    place.unwrap_or(usize::MAX),
                    Reverse((game.created_at, game.id)),
                )
            });
        }
    }
}

/// Narrower, the filters take two lines while there is a genre among them.
const ROOMY: Pixels = px(1120.);

/// Who the diary is of, in one line what it adds up to, and the way to record a finished game.
pub(crate) fn summary(cx: &mut App) -> Div {
    let state = AppState::get(cx);
    let me = profile::shown(&profile::current(&state.config), &state.profiles);
    let is_ready = state.phase == Phase::Ready;
    let finished = &state.library.finished;
    let this_year = this_year(finished, Local::now().date_naive());
    let facts = [
        Some(format::count(finished.len(), "zerado", "zerados")),
        (this_year > 0).then(|| format!("{this_year} este ano")),
    ];
    let facts: Vec<String> = facts.into_iter().flatten().collect();
    let picture = profile_picture(&me, cx);
    h_flex()
        .h(page_head::SUMMARY)
        .gap_4()
        .child(div().flex_none().size(page_head::SUMMARY).child(picture))
        .child(if is_ready {
            page_head::names(me.name, facts.join(" · "))
        } else {
            page_head::names_with_detail(
                me.name,
                h_flex()
                    .h(crate::theme::BODY.line)
                    .child(crate::widgets::placeholder().w(px(140.)).h(px(16.))),
            )
        })
        .child(
            Button::new("record-finish")
                .accented()
                .icon(IconName::Trophy)
                .label("Registrar zerado")
                .disabled(!is_ready)
                .on_click(|_, window, cx| FinishPicker::open(window, cx)),
        )
}

fn this_year(finished: &[FinishedEntry], today: NaiveDate) -> usize {
    (finished.iter())
        .filter(|entry| Period::of(entry) == Period::Year(today.year()))
        .count()
}

/// A tab for each shelf. Those few use are only there with something on them.
fn shelves(current: Option<Shelf>, counts: &[(Option<Shelf>, usize)], cx: &App) -> Div {
    let state = AppState::get(cx);
    let finished = finished_games(state);
    let is_used = |shelf: Shelf| {
        matches!(shelf, Shelf::Playing | Shelf::Finished | Shelf::Backlog)
            || (state.library.games.iter())
                .any(|game| shelf.holds(game, finished.contains(&game.id)))
    };
    let mut active = None;
    let mut index = 0;
    let tabs = counts.iter().filter_map(|&(shelf, count)| {
        let is_current = shelf == current;
        if !is_current && shelf.is_some_and(|shelf| !is_used(shelf)) {
            return None;
        }
        if is_current {
            active = Some(index);
        }
        index += 1;
        let title = shelf.map_or("Todos", Shelf::title);
        let target = shelf.map_or(Route::Catalogue, Route::Shelf);
        let tab = tab(title, None, title, Some(count.to_string()), is_current)
            .on_click(move |_, _, cx| AppState::navigate(target, cx));
        Some(tab)
    });
    let tabs = tabs.collect::<Vec<_>>();
    tab_bar(active, tabs)
}

impl Render for DiaryView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let shelf = match AppState::get(cx).route {
            Route::Shelf(shelf) => Some(shelf),
            _ => None,
        };
        if std::mem::replace(&mut self.shown, shelf) != shelf {
            self.scroll.set_offset(Point::default());
        }
        let (groups, counts) = self.shelve(shelf, cx);
        let is_narrow = self.genre.is_some() && window.viewport_size().width < ROOMY;
        if groups.is_empty() {
            let head = self.head(shelf, &counts, is_narrow, cx);
            return v_flex()
                .size_full()
                .child(div().flex_none().px(PAGE_PADDING).child(head))
                .child(self.nothing(shelf, cx))
                .into_any_element();
        }
        let head = Head {
            query: self.search.read(cx).value(),
            height: page_head::height(if is_narrow { 2 } else { 1 }),
            gap: page_head::END,
            draw: Box::new(move |this: &mut Self, cx| this.head(shelf, &counts, is_narrow, cx)),
        };
        tiles::wall(cx.entity(), head, groups, &self.scroll, window, cx).into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use chrono::{DateTime, NaiveDate};
    use uroboros_shared::{FinishedEntry, FinishedInput, Game, GameInput, TimeSource, TimeToBeat};

    use super::{Period, periods, shortest_first, sorts_of, this_year};
    use crate::nav::Shelf;

    fn finish(id: i64, on: Option<(i32, u32, u32)>) -> FinishedEntry {
        FinishedEntry {
            id,
            data: FinishedInput {
                finished_on: on.and_then(|(y, m, d)| NaiveDate::from_ymd_opt(y, m, d)),
                ..FinishedInput::default()
            },
        }
    }

    #[test]
    fn counts_the_finishes_of_each_year() {
        let entries = [
            finish(1, None),
            finish(2, Some((2024, 3, 1))),
            finish(3, Some((2026, 1, 9))),
            finish(4, Some((2024, 7, 2))),
        ];
        assert_eq!(
            periods(&entries),
            [
                (Period::Year(2026), 1),
                (Period::Year(2024), 2),
                (Period::Undated, 1),
            ]
        );
        let today = NaiveDate::from_ymd_opt(2024, 12, 31).unwrap();
        assert_eq!(this_year(&entries, today), 2);
    }

    #[test]
    fn puts_games_of_unknown_length_last() {
        let game = |id, main: Option<u32>| Game {
            id,
            data: GameInput::default(),
            time_to_beat: main.map(|main| TimeToBeat {
                source: TimeSource::Igdb,
                external_id: String::new(),
                main: Some(main),
                extra: None,
                complete: None,
                submissions: None,
                fetched_at: DateTime::UNIX_EPOCH,
            }),
            created_at: DateTime::UNIX_EPOCH,
            updated_at: DateTime::UNIX_EPOCH,
        };
        let games = [game(1, None), game(2, Some(90)), game(3, Some(30))];
        let mut games: Vec<&Game> = games.iter().collect();
        shortest_first(&mut games);
        let order: Vec<i64> = games.iter().map(|game| game.id).collect();
        assert_eq!(order, [3, 2, 1]);
    }

    #[test]
    fn every_shelf_has_an_order_to_start_with() {
        assert!(!sorts_of(None).is_empty());
        for shelf in Shelf::ALL {
            assert!(!sorts_of(Some(shelf)).is_empty());
        }
    }
}
