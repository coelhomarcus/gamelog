//! The whole catalogue, filtered by backlog status.

use gamelog_shared::{GameInput, GameStatus};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    button::{Button, ButtonVariants as _},
    h_flex,
    scroll::ScrollableElement as _,
    v_flex,
};
use gpui_kit::{prelude::*, *};

use crate::{
    format,
    state::{AppState, Route},
    views::game_form::GameForm,
    widgets::{chip, cover, empty_state, page_header, status_badge, tag},
};

const CARD_WIDTH: Pixels = px(148.);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Filter {
    /// Games with any status: what is left to play.
    Open,
    Status(GameStatus),
    Everything,
}

pub struct LibraryView {
    filter: Filter,
}

impl LibraryView {
    pub fn new() -> Self {
        Self {
            filter: Filter::Open,
        }
    }
}

impl Render for LibraryView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let state = AppState::get(cx);
        let total = state.library.games.len();
        let open = state
            .library
            .games
            .iter()
            .filter(|game| game.data.status.is_some())
            .count();
        let games: Vec<(i64, GameInput)> = state
            .library
            .games
            .iter()
            .filter(|game| match self.filter {
                Filter::Open => game.data.status.is_some(),
                Filter::Status(status) => game.data.status == Some(status),
                Filter::Everything => true,
            })
            .map(|game| (game.id, game.data.clone()))
            .collect();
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
                .chain([(Filter::Everything, format!("Catálogo inteiro {total}"))])
                .collect();

        let body = if games.is_empty() {
            empty_state(
                IconName::LibraryBig,
                "Nenhum jogo aqui",
                "Use a busca no topo para achar um jogo e colocar no backlog ou nos desejos.",
            )
            .into_any_element()
        } else {
            v_flex()
                .flex_1()
                .min_h_0()
                .overflow_y_scrollbar()
                .child(
                    h_flex()
                        .flex_none()
                        .flex_wrap()
                        .items_start()
                        .gap_x_5()
                        .gap_y_6()
                        .pb_8()
                        .children(
                            games
                                .into_iter()
                                .map(|(id, game)| render_card(id, game, cx)),
                        ),
                )
                .into_any_element()
        };

        v_flex()
            .size_full()
            .pt_4()
            .px_8()
            .gap_5()
            .child(
                page_header(
                    "Biblioteca",
                    "O que você está jogando, quer jogar ou deixou de lado",
                )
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
                h_flex().flex_none().flex_wrap().gap_2().children(
                    filters
                        .into_iter()
                        .enumerate()
                        .map(|(index, (filter, label))| {
                            chip(("filter", index), label, self.filter == filter).on_click(
                                cx.listener(move |this, _, _, cx| {
                                    this.filter = filter;
                                    cx.notify();
                                }),
                            )
                        }),
                ),
            )
            .child(body)
    }
}

fn render_card(id: i64, game: GameInput, cx: &mut App) -> impl IntoElement + use<> {
    v_flex()
        .id(("game", id as u64))
        .group("card")
        .w(CARD_WIDTH)
        .gap_2()
        .cursor_pointer()
        .on_click(move |_, _, cx| AppState::navigate(Route::Game(id), cx))
        .child(cover(&game, CARD_WIDTH, cx).group_hover("card", |this| this.opacity(0.82)))
        .child(
            v_flex()
                .gap_1()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .line_clamp(2)
                        .child(game.title),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .children(game.status.map(status_badge))
                        .children(game.platform.map(tag)),
                ),
        )
}
