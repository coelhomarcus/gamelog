//! Results of the search bar: games already in the catalogue first, then new ones to add.

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    button::Button,
    h_flex,
    input::{InputEvent, InputState},
    v_flex,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{GameInput, GameStatus};

use crate::{
    format,
    nav::Route,
    state::AppState,
    theme::{self, TypeScale as _, color},
    views::{
        add_game::{found_game, typed_game},
        game_form::GameForm,
        search_panel::{SearchPanel, open_known},
        tiles::PAGE_PADDING,
    },
    widgets::{block_title, cover, tag},
};

const MAX_CATALOGUE_MATCHES: usize = 6;

pub struct SearchView {
    input: Entity<InputState>,
    panel: Entity<SearchPanel>,
    _input_changed: Subscription,
}

impl SearchView {
    /// `input` lives in the title bar. Typing in it brings this screen up.
    pub fn new(input: Entity<InputState>, cx: &mut Context<Self>) -> Self {
        let panel = cx.new(|cx| {
            SearchPanel::new(
                input.clone(),
                "Adicionar ao Diário",
                |result, window, cx| {
                    let game = found_game(result, GameStatus::Backlog);
                    GameForm::open_new(game, window, cx);
                },
                cx,
            )
            .or("Desejar", IconName::Heart, |result, window, cx| {
                let game = found_game(result, GameStatus::Wishlist);
                GameForm::open_new(game, window, cx);
            })
            .when_known("Já está no catálogo", open_known)
        });
        Self {
            _input_changed: cx.subscribe(&input, |_, input, event, cx| {
                let opens_search =
                    matches!(event, InputEvent::Change | InputEvent::PressEnter { .. });
                if opens_search && !input.read(cx).value().trim().is_empty() {
                    AppState::navigate(Route::Search, cx);
                }
                cx.notify();
            }),
            input,
            panel,
        }
    }

    fn catalogue_matches(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let query = self.input.read(cx).value();
        if query.trim().is_empty() {
            return None;
        }
        let matches: Vec<(i64, GameInput)> = AppState::get(cx)
            .library
            .games
            .iter()
            .filter(|game| format::matches(&game.data.title, &query))
            .map(|game| (game.id, game.data.clone()))
            .collect();
        if matches.is_empty() {
            return None;
        }
        let hidden = matches.len().saturating_sub(MAX_CATALOGUE_MATCHES);
        Some(
            v_flex()
                .flex_none()
                .gap_3()
                .child(block_title("No seu catálogo"))
                .child(
                    h_flex().flex_wrap().gap_2().children(
                        matches
                            .into_iter()
                            .take(MAX_CATALOGUE_MATCHES)
                            .map(|(id, game)| catalogue_match(id, game, cx)),
                    ),
                )
                .when(hidden > 0, |this| {
                    this.child(
                        div()
                            .text_step(theme::CAPTION)
                            .text_color(color(theme::MUTED))
                            .child(format!("E mais {hidden}. Digite mais para refinar.")),
                    )
                }),
        )
    }
}

impl Render for SearchView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let type_it = Button::new("type-it")
            .icon(IconName::Pencil)
            .label("Preencher à mão")
            .on_click(cx.listener(|this, _, window, cx| {
                let title = this.input.read(cx).value();
                GameForm::open_new(typed_game(&title, GameStatus::Backlog), window, cx);
            }));
        v_flex()
            .size_full()
            .pt_6()
            .px(PAGE_PADDING)
            .gap_6()
            .children(self.catalogue_matches(cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .gap_3()
                    .child(
                        h_flex()
                            .flex_none()
                            .justify_between()
                            .child(block_title("Adicionar um jogo novo"))
                            .child(type_it),
                    )
                    .child(div().flex_1().min_h_0().child(self.panel.clone())),
            )
    }
}

fn catalogue_match(id: i64, game: GameInput, cx: &mut App) -> impl IntoElement + use<> {
    h_flex()
        .id(("match", id as u64))
        .w(px(264.))
        .p_2()
        .gap_3()
        .rounded(theme::RADIUS_LG)
        .border_1()
        .border_color(color(theme::BORDER))
        .bg(color(theme::SURFACE))
        .hover(|this| this.border_color(color(theme::PRIMARY)))
        .cursor_pointer()
        .on_click(move |_, _, cx| AppState::navigate(Route::Game(id), cx))
        .child(cover(&game, px(40.), cx))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .items_start()
                .child(
                    div()
                        .w_full()
                        .truncate()
                        .text_step(theme::CAPTION)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color(theme::STRONG))
                        .child(game.title),
                )
                .children(game.platform.map(tag)),
        )
}
