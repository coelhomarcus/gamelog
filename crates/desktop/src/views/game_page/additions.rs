//! What JAST Store sells apart for a game, such as the DLC of a game of Steam. Each one is brought on
//! its own, beside the game, and never becomes what "Jogar" opens.

use gpui_kit::component::{button::Button, h_flex, v_flex};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{Platform, PlatformGame};

use crate::{
    state::AppState,
    theme::{self, TypeScale as _, color},
    views::download_dialog::addition_action,
    widgets::{Soft as _, block_title, panel, platform_icon},
};

/// "Conteúdo adicional", when the game has any.
pub fn block(additions: Vec<PlatformGame>, cx: &App) -> Option<Div> {
    if additions.is_empty() {
        return None;
    }
    let state = AppState::get(cx);
    let rows = additions.into_iter().enumerate().map(|(at, addition)| {
        let action = addition_action(
            Button::new(("addition", at)).soft().w_full(),
            &addition,
            state,
        );
        v_flex()
            .gap_1p5()
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        platform_icon(Platform::Jast)
                            .size_3p5()
                            .flex_none()
                            .text_color(color(theme::MUTED)),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_step(theme::CAPTION)
                            .text_color(color(theme::TEXT))
                            .child(addition.name.clone()),
                    ),
            )
            .child(action)
    });
    Some(
        panel()
            .p_3p5()
            .gap_3()
            .child(block_title("Conteúdo adicional"))
            .children(rows),
    )
}
