//! "Backlog": what the user wants to play next.

use std::cmp::Reverse;

use gamelog_shared::{Game, GameStatus};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};
use gpui_kit::{prelude::*, *};

use crate::{
    format,
    state::AppState,
    views::{
        add_game::AddGame,
        tiles::{self, PAGE_PADDING, Tile},
    },
    widgets::{chip, empty_state, layout_toggle, page_header, scroll_area, sort_menu, toolbar},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sort {
    Added,
    Title,
    Released,
    /// The least time to beat first.
    Shortest,
}

const SORTS: [(Sort, &str); 4] = [
    (Sort::Added, "Adicionados por último"),
    (Sort::Shortest, "Mais curtos"),
    (Sort::Title, "Título"),
    (Sort::Released, "Lançamento"),
];

pub struct BacklogView {
    /// Only what Steam sells for less right now.
    only_on_sale: bool,
    sort: Sort,
    scroll: ScrollHandle,
}

impl BacklogView {
    pub fn new() -> Self {
        Self {
            only_on_sale: false,
            sort: Sort::Added,
            scroll: ScrollHandle::new(),
        }
    }

    fn tiles(&self, cx: &App) -> Vec<Tile> {
        let state = AppState::get(cx);
        let mut games: Vec<&Game> = state
            .with_status(GameStatus::Backlog)
            .filter(|game| !self.only_on_sale || state.on_sale(game).is_some())
            .collect();
        match self.sort {
            Sort::Added => games.sort_by_key(|game| Reverse((game.created_at, game.id))),
            Sort::Title => games.sort_by_key(|game| format::fold(&game.data.title)),
            Sort::Released => games.sort_by_key(|game| Reverse(game.data.release_date)),
            Sort::Shortest => shortest_first(&mut games),
        }
        games
            .into_iter()
            .map(|game| Tile::to_play(game, state))
            .collect()
    }

    fn filters(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let state = AppState::get(cx);
        let total = state.with_status(GameStatus::Backlog).count();
        let on_sale = state
            .with_status(GameStatus::Backlog)
            .filter(|game| state.on_sale(game).is_some())
            .count();
        let mut filters = vec![(false, format!("Todos {total}"))];
        if on_sale > 0 || self.only_on_sale {
            filters.push((true, format!("Em promoção {on_sale}")));
        }
        h_flex()
            .flex_wrap()
            .gap_2()
            .children(filters.into_iter().map(|(on_sale, label)| {
                chip(
                    ("on-sale", on_sale as u64),
                    label,
                    self.only_on_sale == on_sale,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.only_on_sale = on_sale;
                    this.scroll.set_offset(Point::default());
                    cx.notify();
                }))
            }))
    }
}

/// Games whose time to beat is not known go last, as they came.
pub fn shortest_first(games: &mut [&Game]) {
    games.sort_by_key(|game| {
        game.time_to_beat
            .as_ref()
            .and_then(|time| time.main)
            .unwrap_or(u32::MAX)
    });
}

impl Render for BacklogView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tiles = self.tiles(cx);
        let body = if tiles.is_empty() {
            empty_state(
                IconName::Layers,
                "Nenhum jogo aqui",
                "Clique em Adicionar jogo, ou use a busca no topo.",
            )
            .into_any_element()
        } else {
            let content = v_flex()
                .px(PAGE_PADDING)
                .pb_8()
                .child(tiles::render(tiles, window, cx));
            scroll_area("backlog-scroll", &self.scroll, content).into_any_element()
        };

        let view = cx.entity().downgrade();
        v_flex()
            .size_full()
            .pt_6()
            .gap_5()
            .child(
                page_header("Backlog", "O que você quer jogar em seguida")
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
                toolbar(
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
                )
                .px(PAGE_PADDING),
            )
            .child(body)
    }
}
