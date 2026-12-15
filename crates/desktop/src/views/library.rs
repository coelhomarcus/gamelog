//! "Todos os jogos": the catalogue by shelf, and the page of each shelf. The backlog has a page of
//! its own.

use std::{
    cmp::Reverse,
    collections::{HashMap, HashSet},
};

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Icon, VirtualListScrollHandle,
    button::{Button, ButtonVariants as _},
    h_flex,
    tooltip::Tooltip,
    v_flex,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{FinishedEntry, Game, GameStatus};

use crate::{
    format,
    nav::{Period, Route, Shelf},
    state::AppState,
    views::{
        add_game::AddGame,
        finished::latest,
        tiles::{self, Group, PAGE_PADDING, Tile},
    },
    widgets::{
        choice, choices, empty_state, layout_toggle, page_header, sort_menu, system_choice, toggle,
        toolbar,
    },
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum Sort {
    /// The games finished most lately first, then the rest as they were added.
    #[default]
    Finished,
    Added,
    Played,
    Title,
    Rating,
    Released,
}

const SORTS: [(Sort, &str); 6] = [
    (Sort::Finished, "Zerados por último"),
    (Sort::Added, "Adicionados por último"),
    (Sort::Played, "Jogados por último"),
    (Sort::Title, "Título"),
    (Sort::Rating, "Maior nota"),
    (Sort::Released, "Lançamento"),
];

pub struct LibraryView {
    system: Option<SharedString>,
    /// Only the games of this genre, chosen on the page of a game.
    genre: Option<SharedString>,
    /// Only what this computer can start.
    only_installed: bool,
    sort: Sort,
    scroll: VirtualListScrollHandle,
    /// The shelf on screen, to start each one at its top.
    shown: Option<Shelf>,
    _genre_asked: Subscription,
}

/// Asks the library to show the games of a genre.
pub struct ShowGenre(SharedString);

impl EventEmitter<ShowGenre> for AppState {}

/// Opens the library on the games of `genre`, with no other filter in the way.
pub fn show_genre(genre: SharedString, cx: &mut App) {
    AppState::global(cx).update(cx, |_, cx| cx.emit(ShowGenre(genre)));
    AppState::navigate(Route::Catalogue, cx);
}

impl LibraryView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let asked = cx.subscribe(&AppState::global(cx), |this, _, ShowGenre(genre), cx| {
            this.system = None;
            this.only_installed = false;
            this.genre = Some(genre.clone());
            this.back_to_top(cx);
        });
        Self {
            system: None,
            genre: None,
            only_installed: false,
            sort: Sort::default(),
            scroll: VirtualListScrollHandle::new(),
            shown: None,
            _genre_asked: asked,
        }
    }

    fn back_to_top(&mut self, cx: &mut Context<Self>) {
        self.scroll.set_offset(Point::default());
        cx.notify();
    }

    fn is_shown(&self, game: &Game, state: &AppState) -> bool {
        let of_system = self
            .system
            .as_ref()
            .is_none_or(|wanted| game.data.platform.as_deref() == Some(wanted.as_ref()));
        let of_genre = self.genre.as_ref().is_none_or(|wanted| {
            game.data
                .genres
                .iter()
                .any(|genre| genre == wanted.as_ref())
        });
        of_system && of_genre && (!self.only_installed || state.can_play(game.id))
    }

    /// The games of each shelf asked for, sorted, and how many they are. On the whole catalogue a
    /// game being replayed is on both of its shelves, as in the sidebar, but counts once.
    fn shelves(&self, only: Option<Shelf>, state: &AppState) -> (Vec<(Shelf, Vec<Tile>)>, usize) {
        // The last time each game was finished says the most about it.
        let mut finishes: HashMap<i64, (&FinishedEntry, Tile)> = HashMap::new();
        for (entry, game, tile) in latest(state) {
            finishes.entry(game.id).or_insert((entry, tile));
        }
        let mut games: Vec<&Game> = (state.library.games.iter())
            .filter(|game| self.is_shown(game, state))
            .collect();
        match self.sort {
            Sort::Finished => {
                // The library lists the finishes the latest first, which also places those
                // without a date as the user recorded them.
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
            Sort::Played => {
                games.sort_by_cached_key(|game| Reverse(state.last_played(game.id)));
            }
            Sort::Title => games.sort_by_cached_key(|game| format::fold(&game.data.title)),
            Sort::Rating => games.sort_by_key(|game| {
                let finish = finishes.get(&game.id);
                Reverse(finish.and_then(|(entry, _)| entry.data.rating))
            }),
            Sort::Released => games.sort_by_key(|game| Reverse(game.data.release_date)),
        }
        let mut seen = HashSet::new();
        let mut shelves = Vec::new();
        for shelf in Shelf::ALL {
            if only.is_some_and(|only| only != shelf) {
                continue;
            }
            let held = (games.iter())
                .filter(|game| shelf.holds(game, finishes.contains_key(&game.id)))
                .map(|game| {
                    seen.insert(game.id);
                    match finishes.get(&game.id) {
                        Some((_, tile)) if shelf == Shelf::Finished => tile.clone(),
                        _ => Tile::catalogued(game, state),
                    }
                });
            let tiles: Vec<Tile> = held.collect();
            if !tiles.is_empty() {
                shelves.push((shelf, tiles));
            }
        }
        (shelves, seen.len())
    }

    /// Not there while this computer can start none of the catalogue.
    fn installed_filter(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let state = AppState::get(cx);
        let can_play_any = (state.library.games.iter()).any(|game| state.can_play(game.id));
        (can_play_any || self.only_installed).then(|| {
            toggle("installed", "Instalados", self.only_installed).on_click(cx.listener(
                |this, _, _, cx| {
                    this.only_installed = !this.only_installed;
                    this.back_to_top(cx);
                },
            ))
        })
    }

    fn choose_system(&mut self, system: Option<SharedString>, cx: &mut Context<Self>) {
        self.system = system;
        self.back_to_top(cx);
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
                .on_click(cx.listener(|this, _, _, cx| {
                    this.genre = None;
                    this.back_to_top(cx);
                }))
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
        let state = AppState::get(cx);
        let shelf = match state.route {
            Route::Shelf(shelf) => Some(shelf),
            _ => None,
        };
        if std::mem::replace(&mut self.shown, shelf) != shelf {
            self.scroll.set_offset(Point::default());
        }
        let has_games = !state.library.games.is_empty();
        let (shelves, count) = self.shelves(shelf, state);

        let body = if shelves.is_empty() {
            let (title, text) = if has_games {
                ("Nada encontrado", "Nenhum jogo combina com esses filtros.")
            } else {
                (
                    "Nenhum jogo ainda",
                    "Use a busca no topo para achar um jogo ou clique em Adicionar ao Diário.",
                )
            };
            empty_state(IconName::LibraryBig, title, text).into_any_element()
        } else {
            let groups = shelves.into_iter().map(|(group, tiles)| Group {
                // On the page of a shelf its name is already the title.
                title: shelf.is_none().then(|| group.title().into()),
                tiles,
            });
            tiles::page(cx.entity(), groups.collect(), &self.scroll, window, cx).into_any_element()
        };

        let view = cx.entity().downgrade();
        let title = shelf.map_or("Todos os jogos", Shelf::title);
        let action = if shelf == Some(Shelf::Finished) {
            // A game enters this shelf through the diary.
            Button::new("open-diary")
                .icon(IconName::NotebookText)
                .label("Ver no diário")
                .on_click(|_, _, cx| AppState::navigate(Route::Finished(Period::Every), cx))
        } else {
            let status = shelf.and_then(Shelf::status).unwrap_or(GameStatus::Backlog);
            Button::new("add-game")
                .primary()
                .icon(IconName::Plus)
                .label("Adicionar ao Diário")
                .on_click(move |_, window, cx| AddGame::open(status, window, cx))
        };
        v_flex()
            .size_full()
            .pt_6()
            .gap_5()
            .child(
                page_header(title, format::count(count, "jogo", "jogos"))
                    .px(PAGE_PADDING)
                    .child(action),
            )
            .child(
                toolbar(
                    self.systems(cx),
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
                )
                .px(PAGE_PADDING),
            )
            .child(body)
    }
}
