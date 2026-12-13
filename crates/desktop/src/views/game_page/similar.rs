//! Games of the catalogue like this one.

use gamelog_shared::{Game, Kinship};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::{prelude::*, *};

use crate::{
    format,
    state::{AppState, Route},
    theme::{self, color},
    widgets::{cover, section_title},
};

/// Width of a cover among the similar games.
const SIMILAR_COVER: Pixels = px(112.);

/// Other games of the catalogue like this one. Nothing while they are read or when IGDB cannot say:
/// the page is complete without them.
pub(super) fn similar_section(
    games: Vec<(Game, Kinship)>,
    cx: &mut App,
) -> Option<impl IntoElement + use<>> {
    if games.is_empty() {
        return None;
    }
    let cards: Vec<_> = games
        .into_iter()
        .map(|(game, kinship)| {
            let id = game.id;
            v_flex()
                .id(("similar", id as u64))
                .group("similar")
                .flex_none()
                .w(SIMILAR_COVER)
                .gap_1p5()
                .cursor_pointer()
                .on_click(move |_, _, cx| AppState::navigate(Route::Game(id), cx))
                .child(cover(&game.data, SIMILAR_COVER, cx))
                .child(
                    v_flex()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(color(theme::STRONG))
                                .group_hover("similar", |this| {
                                    this.text_color(color(theme::ACCENT))
                                })
                                .truncate()
                                .child(game.data.title),
                        )
                        .child(
                            div()
                                .text_xs()
                                .text_color(color(theme::MUTED))
                                .child(format::kinship(kinship)),
                        ),
                )
        })
        .collect();
    Some(
        v_flex()
            .gap_3()
            .child(section_title("Parecidos que você já tem"))
            .child(h_flex().flex_wrap().items_start().gap_4().children(cards)),
    )
}
