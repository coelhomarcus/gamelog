//! The whole catalogue, filtered by backlog status.

use std::cmp::Reverse;

use gamelog_shared::{Game, GameInput, GameStatus};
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
        game_form::GameForm,
        tiles::{self, PAGE_PADDING, Tile},
    },
    widgets::{chip, empty_state, layout_toggle, page_header, scroll_area, sort_menu, toolbar},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Filter {
    /// Games with any status: what is left to play.
    Open,
    Status(GameStatus),
    /// Games with a status that Steam sells for less right now.
    OnSale,
    Everything,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sort {
    Added,
    Title,
    Released,
}

const SORTS: [(Sort, &str); 3] = [
    (Sort::Added, "Adicionados por último"),
    (Sort::Title, "Título"),
    (Sort::Released, "Lançamento"),
];

pub struct LibraryView {
    filter: Filter,
    sort: Sort,
    scroll: ScrollHandle,
}

impl LibraryView {
    pub fn new() -> Self {
        Self {
            filter: Filter::Open,
            sort: Sort::Added,
            scroll: ScrollHandle::new(),
        }
    }

    fn tiles(&self, cx: &App) -> Vec<Tile> {
        let state = AppState::get(cx);
        let mut games: Vec<&Game> = state
            .library
            .games
            .iter()
            .filter(|game| match self.filter {
                Filter::Open => game.data.status.is_some(),
                Filter::Status(status) => game.data.status == Some(status),
                Filter::OnSale => game.data.status.is_some() && state.on_sale(game).is_some(),
                Filter::Everything => true,
            })
            .collect();
        match self.sort {
            Sort::Added => games.sort_by_key(|game| Reverse((game.created_at, game.id))),
            Sort::Title => games.sort_by_key(|game| format::fold(&game.data.title)),
            Sort::Released => games.sort_by_key(|game| Reverse(game.data.release_date)),
        }
        games
            .into_iter()
            .map(|game| {
                let discount = state.on_sale(game).map(|price| price.discount_percent);
                Tile::catalogued(game, discount)
            })
            .collect()
    }

    fn filters(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let state = AppState::get(cx);
        let total = state.library.games.len();
        let open = state
            .library
            .games
            .iter()
            .filter(|game| game.data.status.is_some())
            .count();
        let on_sale = state
            .library
            .games
            .iter()
            .filter(|game| game.data.status.is_some() && state.on_sale(game).is_some())
            .count();
        let filters: Vec<(Filter, String)> =
            std::iter::once((Filter::Open, format!("Em aberto {open}")))
                .chain(GameStatus::ALL.into_iter().map(|status| {
                    let label = format!(
                        "{} {}",
                        format::status_group(status),
                        state.count_with_status(status)
                    );
                    (Filter::Status(status), label)
                }))
                .chain(
                    (on_sale > 0 || self.filter == Filter::OnSale)
                        .then(|| (Filter::OnSale, format!("Em promoção {on_sale}"))),
                )
                .chain([(Filter::Everything, format!("Catálogo inteiro {total}"))])
                .collect();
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
}

impl Render for LibraryView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tiles = self.tiles(cx);
        let body = if tiles.is_empty() {
            empty_state(
                IconName::LibraryBig,
                "Nenhum jogo aqui",
                "Use a busca no topo para achar um jogo e colocar no backlog ou nos desejos.",
            )
            .into_any_element()
        } else {
            let content = v_flex()
                .px(PAGE_PADDING)
                .pb_8()
                .child(tiles::render(tiles, window, cx));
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
                    "O que você está jogando, quer jogar ou deixou de lado",
                )
                .px(PAGE_PADDING)
                .child(
                    Button::new("add-game")
                        .primary()
                        .icon(IconName::Plus)
                        .label("Adicionar manualmente")
                        .on_click(|_, window, cx| {
                            let game = GameInput {
                                status: Some(GameStatus::Backlog),
                                ..Default::default()
                            };
                            GameForm::open_new(game, window, cx);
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
