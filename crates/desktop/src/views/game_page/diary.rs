//! Where a game stands in the diary: the action its page leads with. Two things apart, so neither
//! reads as the other: the shelf, which says where the game is now, and recording a playthrough,
//! which adds a new one to "Histórico" each time. How each one went, its rating with it, is there and
//! not here.

use crate::widgets::Button;
use gpui_kit::assets::IconName;
use gpui_kit::component::{Selectable as _, h_flex};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{FinishedEntry, Game, GameStatus};

use super::status_icon;
use crate::{
    format,
    menu::{Dropdown, Menu, MenuItem},
    state::change,
    views::finished_form::FinishedForm,
    widgets::{Glassy as _, action_button},
};

/// The shelf of the game, which changes it, and the button that records it finished.
pub fn action(game: &Game, finished: &[FinishedEntry], cx: &App) -> Div {
    let id = game.id;
    let current = game.data.status;
    let data = game.data.clone();
    let shelf = Dropdown::new(
        "shelf",
        move |is_open| {
            let tint = current.map_or(
                crate::theme::color(crate::theme::MUTED),
                crate::theme::status_color,
            );
            action_button(Button::new("shelf").tinted_glass(tint))
                .child(crate::widgets::status_label(current, false))
                .dropdown_caret(true)
                .selected(is_open)
        },
        move |_, _| {
            let item = |status: Option<GameStatus>| {
                let mut input = data.clone();
                input.status = status;
                MenuItem::new(
                    status.map_or("Sem situação", format::status),
                    status.map_or(IconName::Layers, status_icon),
                )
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
                .fold(Menu::new(), |menu, status| menu.item(item(Some(status))))
                .separator()
                .item(item(None))
        },
    );
    let finish = action_button(Button::new("finish").glassy())
        .icon(IconName::Trophy)
        .label(match finished.len() {
            0 => "Registrar zerado",
            _ => "Registrar outro zerado",
        })
        .on_click(move |_, window, cx| FinishedForm::open_new(id, window, cx));
    let (label, icon) = crate::views::insights::pin_action(game, cx);
    let pin = Button::new("pin-game")
        .glassy()
        .size(crate::theme::ACTION_HEIGHT)
        .p_0()
        .child(
            gpui_kit::component::Icon::new(icon)
                .size(px(18.))
                .when(matches!(icon, IconName::StarFill), |icon| {
                    icon.text_color(crate::theme::color(crate::theme::GOLD))
                }),
        )
        .tooltip(label)
        .on_click(move |_, w, cx| crate::views::insights::toggle(id, w, cx));
    h_flex().gap_2().child(shelf).child(finish).child(pin)
}
