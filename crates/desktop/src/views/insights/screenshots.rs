//! Every screenshot the user added, of every game, on the profile: the latest in a row, each with the
//! game it is of and the day it came, and all of them in the viewer.

use gpui_kit::assets::IconName;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::{prelude::*, *};
use uroboros_shared::GalleryImage;

use crate::{
    hint::Hint as _,
    state::AppState,
    theme::{self, TypeScale as _, color},
    views::gallery::{self, Source},
    widgets::{self, Button, Glassy as _, panel, section_title},
};

/// Of a screenshot in the row, in the proportions of a screen.
const SHOT_WIDTH: Pixels = px(208.);
const SHOT_HEIGHT: Pixels = px(117.);
const GAP: Pixels = px(12.);
/// Under each: the name of the game and the day, a line each.
const CAPTION: Pixels = px(42.);
const ROW: Pixels = px(117. + 6. + 42.);
/// The latest that the row shows; the rest open in the viewer.
const SHOWN: usize = 24;
/// Of the whole panel, for the block that holds its place while the profile loads: its padding and
/// edge, its title, the gap under it and the row.
pub const SECTION_HEIGHT: Pixels = px(16. * 2. + 2. + 28. + 12. + 117. + 6. + 42.);

pub fn section(cx: &mut App) -> Div {
    let album = gallery::album(None, cx);
    let count = album.len();
    let cards: Vec<AnyElement> = (album.iter().take(SHOWN).enumerate())
        .map(|(index, (image, shot))| card(index, image, shot, cx).into_any_element())
        .collect();
    let body = if cards.is_empty() {
        v_flex()
            .h(ROW)
            .justify_center()
            .items_center()
            .gap_2()
            .child(
                Icon::new(IconName::Camera)
                    .size(px(30.))
                    .text_color(color(theme::ACCENT)),
            )
            .child(widgets::block_title("Nenhuma screenshot ainda"))
            .child(
                div()
                    .text_step(theme::CAPTION)
                    .text_color(color(theme::MUTED))
                    .child(
                        "Elas entram pela engrenagem da página de um jogo, ou arrastando imagens \
                         até ela.",
                    ),
            )
            .into_any_element()
    } else {
        div()
            .id("screenshots-row")
            .overflow_x_scroll()
            .child(h_flex().h(ROW).gap(GAP).items_start().children(cards))
            .into_any_element()
    };
    panel()
        .flex_none()
        .p_4()
        .gap_3()
        .child(
            h_flex()
                .gap_2()
                .h(theme::CONTROL_HEIGHT)
                .child(
                    Icon::new(IconName::Camera)
                        .size(px(17.))
                        .text_color(color(theme::ACCENT)),
                )
                .child(section_title("Screenshots"))
                .child(
                    div()
                        .text_step(theme::CAPTION)
                        .text_color(color(theme::MUTED))
                        .child(count.to_string()),
                )
                .child(div().flex_1())
                .when(count > 0, |this| {
                    this.child(
                        Button::new("every-screenshot")
                            .glassy()
                            .label("Ver todas")
                            .on_click(|_, window, cx| {
                                gallery::open_viewer(Source::Everything, 0, window, cx);
                            }),
                    )
                }),
        )
        .child(body)
}

/// A screenshot, opening the viewer of all of them at it, over the game it is of and when it came.
fn card(
    index: usize,
    image: &GalleryImage,
    shot: &uroboros_shared::Screenshot,
    cx: &mut App,
) -> Div {
    let state = AppState::get(cx);
    let game = image.game_id;
    let title = (state.game(game))
        .map(|game| game.data.title.clone())
        .unwrap_or_default();
    let added = image.added_at.with_timezone(&chrono::Local);
    let note = image.note.clone();
    let id = image.id as u64;
    v_flex()
        .flex_none()
        .w(SHOT_WIDTH)
        .gap(px(6.))
        .child(
            gallery::thumb(("profile-shot", id), shot, SHOT_WIDTH, SHOT_HEIGHT, cx)
                .hover(|this| this.opacity(0.9))
                .on_click(move |_, window, cx| {
                    gallery::open_viewer(Source::Everything, index, window, cx);
                })
                .when(!note.is_empty(), |this| {
                    this.child(
                        h_flex()
                            .id(("profile-note", id))
                            .absolute()
                            .left_1p5()
                            .bottom_1p5()
                            .size_6()
                            .justify_center()
                            .rounded_full()
                            .bg(color(theme::BACKGROUND).opacity(0.7))
                            .text_color(color(theme::STRONG))
                            .hint(note)
                            .child(Icon::new(IconName::StickyNote).size_3p5()),
                    )
                }),
        )
        .child(
            v_flex()
                .h(CAPTION)
                .min_w_0()
                .child(
                    div()
                        .id(("profile-shot-game", id))
                        .h(px(22.))
                        .truncate()
                        .text_step(theme::BODY)
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color(theme::TEXT))
                        .cursor_pointer()
                        .hover(|this| this.text_color(color(theme::STRONG)))
                        .on_click(move |_, _, cx| AppState::open_game(game, cx))
                        .child(title),
                )
                .child(
                    div()
                        .h(px(20.))
                        .truncate()
                        .text_step(theme::CAPTION)
                        .text_color(color(theme::MUTED))
                        .child(format!(
                            "{} às {}",
                            added.format("%d/%m/%Y"),
                            added.format("%H:%M")
                        )),
                ),
        )
}
