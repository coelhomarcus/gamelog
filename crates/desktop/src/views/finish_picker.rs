//! Dialog that starts the record of a finished game away from its page: which game was it?

use crate::widgets::Button;
use std::cmp::Reverse;

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Icon, WindowExt as _, h_flex,
    input::{Input, InputState},
    v_flex,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{Game, GameStatus};

use crate::{
    format,
    state::AppState,
    theme::{self, TypeScale as _, color},
    views::{
        add_game::AddGame,
        finished_form::FinishedForm,
        game_form::text_input,
        link::{MAX_RESULTS, names, on_typing, result_list, result_row, times_finished},
    },
    widgets::{Glassy as _, cover, dialog_title},
};

pub struct FinishPicker {
    search: Entity<InputState>,
    _search_changed: Subscription,
}

impl FinishPicker {
    pub fn open(window: &mut Window, cx: &mut App) {
        let search = text_input("", "Qual jogo você zerou?", window, cx);
        let focus = search.clone();
        let view = cx.new(|cx| Self {
            _search_changed: on_typing(&search, cx),
            search,
        });
        crate::widgets::open_dialog(window, cx, move |dialog, _, cx| {
            dialog
                .title(dialog_title("Registrar jogo zerado", None))
                .w(theme::DIALOG_SM)
                .centered()
                .footer(footer(&view.read(cx).search))
                .child(view.clone())
        });
        // The dialog takes the focus when it opens.
        window.defer(cx, move |window, cx| {
            focus.update(cx, |input, cx| input.focus(window, cx));
        });
    }
}

/// A game finished away from here, or before the catalogue, is added and recorded in one go.
fn footer(search: &Entity<InputState>) -> impl IntoElement + use<> {
    let search = search.clone();
    h_flex()
        .w_full()
        .justify_between()
        .child(
            div()
                .text_step(theme::CAPTION)
                .text_color(color(theme::MUTED))
                .child("O jogo ainda não está no catálogo?"),
        )
        .child(
            Button::new("add-first")
                .glassy()
                .icon(IconName::Search)
                .label("Procurar outro jogo")
                .on_click(move |_, window, cx| {
                    let name = search.read(cx).value();
                    window.close_dialog(cx);
                    AddGame::open_finished(&name, window, cx);
                }),
        )
}

impl Render for FinishPicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let query = self.search.read(cx).value();
        let state = AppState::get(cx);
        let mut games: Vec<&Game> = (state.library.games.iter())
            .filter(|game| format::matches(&game.data.title, &query))
            .collect();
        // Somebody who finished a game was most likely playing it, and touched it lately.
        games.sort_by_cached_key(|game| {
            (
                game.data.status != Some(GameStatus::Playing),
                Reverse(game.updated_at),
                format::fold(&game.data.title),
            )
        });
        let is_cut = games.len() > MAX_RESULTS;
        let games: Vec<(Game, usize)> = games
            .into_iter()
            .take(MAX_RESULTS)
            .map(|game| (game.clone(), state.finished_of(game.id).count()))
            .collect();
        let rows = games
            .into_iter()
            .map(|(game, times)| {
                let id = game.id;
                let details = match game.data.status {
                    Some(status) => {
                        format!("{} · {}", format::status(status), times_finished(times))
                    }
                    None => times_finished(times),
                };
                result_row(("finished-game", id as u64))
                    .child(cover(&game.data, px(32.), cx))
                    .child(names(
                        crate::widgets::highlight(game.data.title, &query),
                        details,
                    ))
                    .on_click(move |_, window, cx| {
                        window.close_dialog(cx);
                        FinishedForm::open_new(id, window, cx);
                    })
                    .into_any_element()
            })
            .collect();
        v_flex()
            .pt_2()
            .gap_3()
            .child(
                Input::new(&self.search)
                    .prefix(Icon::new(IconName::Search).size_4())
                    .cleanable(true),
            )
            .child(result_list(rows, is_cut))
    }
}
