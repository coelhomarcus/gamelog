//! Where a game stands in the diary, beside its cover. Two things apart, so neither reads as the
//! other: the shelf, which says where the game is now, and recording a playthrough, which adds a new
//! one to "Histórico" each time. How each one went, its rating with it, is there and not here.

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Selectable as _,
    button::{Button, ButtonVariants as _},
    v_flex,
};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{AddPlatformGame, FinishedEntry, Game, GameStatus, PlatformGame};

use super::status_icon;
use crate::{
    format,
    menu::{Dropdown, Menu, MenuItem},
    state::{add_to_catalogue, change},
    theme::{self, TypeScale as _, color},
    views::finished_form::FinishedForm,
    widgets::{block_title, panel},
};

/// The shelves a game of an account can enter the diary on. A wish is added from the store.
const SHELVES: [GameStatus; 4] = [
    GameStatus::Playing,
    GameStatus::Backlog,
    GameStatus::Paused,
    GameStatus::Dropped,
];

/// For a game of the catalogue.
pub fn of_game(game: &Game, finished: &[FinishedEntry]) -> Div {
    let id = game.id;
    let current = game.data.status;
    let data = game.data.clone();
    let shelf = Dropdown::new(
        "shelf",
        move |is_open| {
            Button::new("shelf")
                .w_full()
                .icon(current.map_or(IconName::Layers, status_icon))
                .label(current.map_or("Sem situação", format::status))
                .dropdown_caret(true)
                .selected(is_open)
        },
        move |_, _| {
            let item = |status: Option<GameStatus>| {
                let mut input = data.clone();
                input.status = status;
                MenuItem::new(status.map_or("Sem situação", format::status))
                    .checked(current == status)
                    .on_click(move |window, cx| {
                        if input.status == current {
                            return;
                        }
                        let input = input.clone();
                        change(window, cx, "Situação atualizada", move |api| async move {
                            api.update_game(id, input).await
                        });
                    })
            };
            (GameStatus::ALL.into_iter())
                .fold(Menu::new().min_w(px(220.)), |menu, status| {
                    menu.item(item(Some(status)))
                })
                .separator()
                .item(item(None))
        },
    );
    let finish = Button::new("finish")
        .primary()
        .icon(IconName::Plus)
        .label(match finished.len() {
            0 => "Registrar zerado",
            _ => "Registrar outro zerado",
        })
        .on_click(move |_, window, cx| FinishedForm::open_new(id, window, cx));
    card("Situação", shelf, finish)
}

/// For a game only an account has: the shelf is where it enters the diary.
pub fn of_account(game: &PlatformGame) -> Div {
    let request = |status: Option<GameStatus>| AddPlatformGame {
        platform: game.platform,
        external_id: game.external_id.clone(),
        game_id: None,
        status,
    };
    let requests: Vec<_> = (SHELVES.into_iter().map(Some))
        .chain([None])
        .map(|status| (status, request(status)))
        .collect();
    let shelf = Dropdown::new(
        "add-to-diary",
        |is_open| {
            Button::new("add-to-diary")
                .primary()
                .w_full()
                .icon(IconName::Plus)
                .label("Adicionar ao Diário")
                .dropdown_caret(true)
                .selected(is_open)
        },
        move |_, _| {
            let mut menu = Menu::new().min_w(px(220.));
            for (status, request) in requests.clone() {
                if status.is_none() {
                    menu = menu.separator();
                }
                menu = menu.item(
                    MenuItem::new(status.map_or("Sem situação", format::status))
                        .icon(status.map_or(IconName::Plus, status_icon))
                        .on_click(move |window, cx| add_to_catalogue(request.clone(), window, cx)),
                );
            }
            menu
        },
    );
    let account = game.clone();
    let finish = Button::new("finished")
        .icon(IconName::Plus)
        .label("Registrar zerado")
        .on_click(move |_, window, cx| FinishedForm::open_from_account(&account, window, cx));
    card("Fora do Diário", shelf, finish)
}

/// The shelf under its label, a line, and the playthrough under its own.
fn card(shelf_label: &'static str, shelf: Dropdown, finish: Button) -> Div {
    let label = |text: &'static str| {
        div()
            .text_step(theme::LABEL)
            .text_color(color(theme::MUTED))
            .child(text)
    };
    panel()
        .p_4()
        .gap_3()
        .child(block_title("Diário"))
        .child(
            v_flex()
                .gap_1p5()
                .child(label(shelf_label))
                .child(shelf.w_full()),
        )
        .child(div().h(theme::HAIRLINE).bg(color(theme::BORDER)))
        .child(
            v_flex()
                .gap_1p5()
                .child(label("Zerados"))
                .child(finish.w_full()),
        )
}
