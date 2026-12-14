//! The bar of the library: every game of the catalogue, shelf by shelf, one click away.

use std::{
    cmp::Reverse,
    collections::{BTreeMap, HashSet},
    ops::Range,
};

use chrono::Utc;
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Icon, Sizable as _, h_flex,
    input::{Input, InputEvent, InputState},
    menu::ContextMenuExt as _,
    scroll::ScrollableElement as _,
    tooltip::Tooltip,
    v_flex,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::Game;

use super::{THUMB, count, item, row};
use crate::{
    format,
    nav::{Route, Shelf},
    state::{AppState, Phase, notify_error},
    theme::{self, color},
    views::{game_form::text_input, installed, tile_menu::TileMenu},
    widgets::{Shape, artwork, placeholder},
};

/// All lines have this height, so that only those in sight are built.
const LINE: Pixels = px(30.);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Line {
    Shelf {
        shelf: Shelf,
        games: usize,
        is_open: bool,
    },
    Game(Shelf, i64),
}

pub struct LibrarySidebar {
    filter: Entity<InputState>,
    /// Only what this computer can start.
    only_playable: bool,
    /// The last played first, instead of by name.
    by_recent: bool,
    lines: Vec<Line>,
    scroll: UniformListScrollHandle,
    _filter_changed: Subscription,
}

impl LibrarySidebar {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = text_input("", "Filtrar", window, cx);
        Self {
            _filter_changed: cx.subscribe(&filter, |this, _, event, cx| {
                if matches!(event, InputEvent::Change) {
                    this.back_to_top(cx);
                }
            }),
            filter,
            only_playable: false,
            by_recent: false,
            lines: Vec::new(),
            scroll: UniformListScrollHandle::new(),
        }
    }

    fn back_to_top(&mut self, cx: &mut Context<Self>) {
        self.scroll.scroll_to_item(0, ScrollStrategy::Top);
        cx.notify();
    }

    fn lines(&self, cx: &App) -> Vec<Line> {
        let state = AppState::get(cx);
        let query = self.filter.read(cx).value();
        let is_filtered = !query.trim().is_empty();
        let mut games: Vec<&Game> = (state.library.games.iter())
            .filter(|game| !is_filtered || format::matches(&game.data.title, &query))
            .filter(|game| !self.only_playable || state.can_play(game.id))
            .collect();
        games.sort_by_cached_key(|game| {
            let played = self.by_recent.then(|| state.last_played(game.id));
            (Reverse(played), format::fold(&game.data.title))
        });
        let finished: HashSet<i64> = (state.library.finished.iter())
            .map(|entry| entry.data.game_id)
            .collect();
        let mut lines = Vec::new();
        for (shelf, held) in shelve(&games, &finished) {
            // What was looked for shows, wherever it is.
            let is_open = is_filtered || is_open(shelf, state.config.closed_shelves.as_deref());
            lines.push(Line::Shelf {
                shelf,
                games: held.len(),
                is_open,
            });
            if is_open {
                lines.extend(held.into_iter().map(|id| Line::Game(shelf, id)));
            }
        }
        lines
    }

    /// The buttons beside the filter.
    fn switch(
        &self,
        icon: IconName,
        hint: &'static str,
        on: bool,
        flip: fn(&mut Self),
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        h_flex()
            .id(hint)
            .flex_none()
            .size(px(26.))
            .justify_center()
            .rounded(theme::RADIUS_SM)
            .cursor_pointer()
            .text_color(color(if on { theme::ACCENT } else { theme::MUTED }))
            .when(on, |this| this.bg(color(theme::PRIMARY).opacity(0.28)))
            .hover(|this| this.text_color(color(theme::STRONG)))
            .tooltip(move |window, cx| Tooltip::new(hint).build(window, cx))
            .on_click(cx.listener(move |this, _, _, cx| {
                flip(this);
                this.back_to_top(cx);
            }))
            .child(Icon::new(icon).size_4())
    }
}

/// The games of each shelf that has any, in the order given.
fn shelve(games: &[&Game], finished: &HashSet<i64>) -> BTreeMap<Shelf, Vec<i64>> {
    let mut shelves: BTreeMap<Shelf, Vec<i64>> = BTreeMap::new();
    for game in games {
        for shelf in Shelf::ALL {
            if shelf.holds(game, finished.contains(&game.id)) {
                shelves.entry(shelf).or_default().push(game.id);
            }
        }
    }
    shelves
}

/// How a shelf is named in the config.
fn key(shelf: Shelf) -> String {
    format!("{shelf:?}").to_lowercase()
}

/// At first only what is being played and what comes next is open.
fn is_open(shelf: Shelf, closed: Option<&[String]>) -> bool {
    match closed {
        Some(closed) => !closed.contains(&key(shelf)),
        None => matches!(shelf, Shelf::Playing | Shelf::Backlog),
    }
}

fn set_open(shelf: Shelf, open: bool, window: &mut Window, cx: &mut App) {
    let saved = AppState::global(cx).update(cx, |state, cx| {
        let before = state.config.closed_shelves.take();
        let closed = Shelf::ALL.into_iter().filter(|&other| {
            let stays_open = if other == shelf {
                open
            } else {
                is_open(other, before.as_deref())
            };
            !stays_open
        });
        state.config.closed_shelves = Some(closed.map(key).collect());
        cx.notify();
        state.config.save()
    });
    if let Err(error) = saved {
        notify_error(format!("Não foi possível salvar: {error}"), window, cx);
    }
}

/// The arrow opens and closes the shelf; its name goes to its page.
fn shelf_line(shelf: Shelf, games: usize, is_open: bool, cx: &App) -> Stateful<Div> {
    let target = Route::Shelf(shelf);
    let active = AppState::get(cx).route == target;
    let arrow = if is_open {
        IconName::ChevronDown
    } else {
        IconName::ChevronRight
    };
    row(SharedString::from(format!("shelf-{shelf:?}")), active)
        .h(LINE)
        .pl_0()
        .gap_0()
        .text_xs()
        .font_weight(FontWeight::SEMIBOLD)
        .on_click(move |_, _, cx| AppState::navigate(target, cx))
        .child(
            h_flex()
                .id("toggle")
                .flex_none()
                .size(LINE)
                .justify_center()
                .text_color(color(theme::MUTED))
                .hover(|this| this.text_color(color(theme::STRONG)))
                .on_click(move |_, window, cx| {
                    cx.stop_propagation();
                    set_open(shelf, !is_open, window, cx);
                })
                .child(Icon::new(arrow).size_3p5()),
        )
        .child(div().flex_1().child(shelf.title()))
        .child(count(games))
}

/// What this computer cannot start is dimmer.
fn game_line(shelf: Shelf, game: &Game, cx: &mut App) -> AnyElement {
    let state = AppState::get(cx);
    let id = game.id;
    let active = state.route == Route::Game(id);
    let can_play = state.can_play(id);
    let since = (state.journal.running.get(&id)).map(|running| running.started_at);
    let image = artwork(
        &game.data.title,
        game.data.cover_url.as_deref(),
        game.data.cover_explicit,
        Shape::Square,
        THUMB,
        cx,
    );
    let menu = TileMenu::game(id);
    // One being replayed is on two shelves.
    row(SharedString::from(format!("{shelf:?}-{id}")), active)
        .h(LINE)
        .pl(px(10.))
        .when(!active && !can_play, |this| {
            this.text_color(color(theme::MUTED))
        })
        .when(since.is_some(), |this| {
            this.text_color(color(theme::SUCCESS))
        })
        .on_click(move |_, _, cx| AppState::navigate(Route::Game(id), cx))
        .child(image)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child(game.data.title.clone()),
        )
        .children(since.map(|since| {
            div()
                .flex_none()
                .text_xs()
                .child(format::minutes((Utc::now() - since).num_minutes()))
        }))
        .context_menu(move |popup, window, cx| menu.build(popup, window, cx))
        .into_any_element()
}

impl Render for LibrarySidebar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.lines = self.lines(cx);
        let is_empty = self.lines.is_empty();
        let state = AppState::get(cx);
        let route = state.route;
        let is_loading = state.phase == Phase::Loading && is_empty;
        let has_games = !state.library.games.is_empty();
        let playable = installed::catalogued(state).len() + installed::outside(state).len();
        let shows_all = route == Route::Library;
        let tint = if shows_all {
            theme::ACCENT
        } else {
            theme::MUTED
        };
        let all_games = row("all-games", shows_all)
            .w(px(34.))
            .px_0()
            .justify_center()
            .tooltip(|window, cx| Tooltip::new("Todos os jogos").build(window, cx))
            .on_click(|_, _, cx| AppState::navigate(Route::Library, cx))
            .child(
                Icon::new(IconName::LayoutGrid)
                    .size_4()
                    .text_color(color(tint)),
            );
        let pages = v_flex()
            .flex_none()
            .px_3()
            .pt_3()
            .gap_0p5()
            .child(
                h_flex()
                    .gap_1()
                    .child(item(Route::Home, IconName::House, "Página inicial", route).flex_1())
                    .child(all_games),
            )
            .child(
                item(Route::Installed, IconName::Gamepad2, "Instalados", route)
                    .child(count(playable)),
            );
        let filters = h_flex()
            .flex_none()
            .px_3()
            .py_2()
            .gap_1()
            .child(
                div().flex_1().min_w_0().child(
                    Input::new(&self.filter)
                        .small()
                        .prefix(Icon::new(IconName::ListFilter).size_3p5())
                        .cleanable(true),
                ),
            )
            .child(self.switch(
                IconName::Clock,
                "Jogados por último primeiro",
                self.by_recent,
                |this| this.by_recent = !this.by_recent,
                cx,
            ))
            .child(self.switch(
                IconName::CirclePlay,
                "Só os que este computador abre",
                self.only_playable,
                |this| this.only_playable = !this.only_playable,
                cx,
            ));
        let list = uniform_list(
            "library-lines",
            self.lines.len(),
            cx.processor(|this, range: Range<usize>, _, cx| {
                let mut lines = Vec::new();
                for line in this.lines.get(range).unwrap_or_default() {
                    let line = match *line {
                        Line::Shelf {
                            shelf,
                            games,
                            is_open,
                        } => shelf_line(shelf, games, is_open, cx).into_any_element(),
                        Line::Game(shelf, id) => match AppState::get(cx).game(id).cloned() {
                            Some(game) => game_line(shelf, &game, cx),
                            None => div().h(LINE).into_any_element(),
                        },
                    };
                    lines.push(div().w_full().px_3().child(line));
                }
                lines
            }),
        );
        v_flex()
            .size_full()
            .child(pages)
            .child(filters)
            .when(is_loading, |this| {
                let lines = (0..8).map(|index| {
                    let width = 130. + (index % 3) as f32 * 34.;
                    placeholder().h(px(20.)).w(px(width))
                });
                this.child(v_flex().px_5().py_1().gap_2p5().children(lines))
            })
            .when(has_games && is_empty, |this| {
                this.child(
                    div()
                        .px_5()
                        .py_2()
                        .text_sm()
                        .text_color(color(theme::MUTED))
                        .child("Nenhum jogo com esse filtro."),
                )
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(list.track_scroll(&self.scroll).size_full().pb_3())
                    .vertical_scrollbar(&self.scroll),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use chrono::DateTime;
    use uroboros_shared::{Game, GameInput, GameStatus};

    use super::{is_open, key, shelve};
    use crate::nav::Shelf;

    fn game(id: i64, status: Option<GameStatus>) -> Game {
        Game {
            id,
            data: GameInput {
                status,
                ..GameInput::default()
            },
            time_to_beat: None,
            created_at: DateTime::UNIX_EPOCH,
            updated_at: DateTime::UNIX_EPOCH,
        }
    }

    #[test]
    fn puts_each_game_where_it_stands() {
        let games = [
            game(1, Some(GameStatus::Playing)),
            game(2, None),
            game(3, None),
            game(4, Some(GameStatus::Wishlist)),
            game(5, Some(GameStatus::Dropped)),
        ];
        let games: Vec<&Game> = games.iter().collect();
        // The first is being replayed.
        let finished = HashSet::from([1, 2]);
        let shelves: Vec<_> = shelve(&games, &finished).into_iter().collect();
        assert_eq!(
            shelves,
            [
                (Shelf::Playing, vec![1]),
                (Shelf::Finished, vec![1, 2]),
                (Shelf::Dropped, vec![5]),
                (Shelf::NoStatus, vec![3]),
            ]
        );
    }

    #[test]
    fn remembers_which_shelves_are_closed() {
        assert!(is_open(Shelf::Playing, None));
        assert!(!is_open(Shelf::Finished, None));
        let closed = [key(Shelf::Playing)];
        assert!(!is_open(Shelf::Playing, Some(&closed)));
        assert!(is_open(Shelf::Finished, Some(&closed)));
    }
}
