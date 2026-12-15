//! The page of a game an account owns that is not in the diary. Laid out as the page of any game,
//! with what the account and its store say about it: start or install it, and bring it into the
//! diary, on whichever shelf.

use gpui_kit::component::{h_flex, scroll::ScrollableElement as _, v_flex};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{GameInput, Platform, PlatformGame, Showcase};

use super::{
    OVERLAP, SIDE_WIDTH, WIDE_PAGE,
    about::{about_section, screenshots, text_column_width},
    diary, heading, hero, steam_reviews,
};
use crate::{
    api::Subject,
    format,
    grow::grow,
    shell::page_width,
    state::{AppState, Presentation},
    theme::{self, TypeScale as _, color},
    views::{friends, manage, sources::Sources, tiles::PAGE_PADDING},
    widgets::{page_cover, play_button_large, tag},
};

pub fn render(game: &PlatformGame, window: &mut Window, cx: &mut App) -> AnyElement {
    let state = AppState::get(cx);
    let subject = Subject::Account(game.platform, game.external_id.clone());
    let presentation = state.presentations.get(&subject).cloned();
    let showcase = match &presentation {
        Some(Presentation::Ready(showcase)) => Some(showcase.clone()),
        _ => None,
    };
    let data = data_of(game, showcase.as_ref());
    let key = format!("{:?}-{}", game.platform, game.external_id);
    let page_width = page_width(window);
    let is_wide = page_width >= WIDE_PAGE;
    let text_width = text_column_width(page_width, is_wide);

    // The description comes with the page of the store, after this one, and eases in over the
    // screenshots.
    let about = about_section(&key, data.summary.as_ref(), text_width, window, cx)
        .map(|about| div().pb_8().child(about));
    let about = grow(
        SharedString::from(format!("about-{key}")),
        div().children(about),
        window,
        cx,
    );
    let text = v_flex()
        .flex_1()
        .min_w_0()
        .child(about)
        .children(presentation.and_then(|entry| screenshots(subject, entry, text_width, cx)));
    let facts = facts(showcase.as_ref()).children(friends::owners(steam_app(game), cx));

    v_flex()
        .size_full()
        .overflow_y_scrollbar()
        .id(SharedString::from(format!("account-page-{key}")))
        .child(hero(&data, window, cx))
        .child(
            h_flex()
                .flex_none()
                .items_start()
                .gap_8()
                .px(PAGE_PADDING)
                .pb_10()
                .mt(-OVERLAP)
                .child(side(game, &data, cx))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_6()
                        .child(heading(&data, {
                            let game = game.clone();
                            manage::gear(move |menu, cx| manage::account_items(menu, &game, cx))
                        }))
                        .child(strip(game))
                        .child(if is_wide {
                            h_flex()
                                .items_start()
                                .gap_10()
                                .child(text)
                                .child(facts.flex_none().w(px(210.)))
                        } else {
                            v_flex().gap_8().child(facts).child(text)
                        }),
                ),
        )
        .into_any_element()
}

/// What the page shows of the game, as if it were in the catalogue.
fn data_of(game: &PlatformGame, showcase: Option<&Showcase>) -> GameInput {
    GameInput {
        title: game.name.clone(),
        cover_url: game.cover().map(str::to_owned),
        cover_explicit: game.cover_explicit(),
        hero_url: (game.artwork.hero_url.clone()).or_else(|| {
            let showcase = showcase?;
            (showcase.hero_url.clone()).or_else(|| Some(showcase.screenshots.first()?.url.clone()))
        }),
        summary: showcase.and_then(|showcase| showcase.summary.clone()),
        release_date: showcase.and_then(|showcase| showcase.release_date),
        developer: showcase.and_then(|showcase| showcase.developers.first().cloned()),
        ..GameInput::default()
    }
}

fn steam_app(game: &PlatformGame) -> Option<i64> {
    (game.platform == Platform::Steam)
        .then(|| game.external_id.parse().ok())
        .flatten()
}

/// What the account knows: where it is, when it was last played and for how long.
fn strip(game: &PlatformGame) -> impl IntoElement + use<> {
    let mut cells = vec![("Conta", format::platform(game.platform).to_owned())];
    if game.shared {
        cells.push(("Origem", "Família Steam".to_owned()));
    }
    if let Some(at) = game.last_played_at {
        cells.push(("Última vez", format::date(at.date_naive())));
    }
    if game.playtime_minutes > 0 {
        cells.push(("Tempo de jogo", format::minutes(game.playtime_minutes)));
    }
    h_flex()
        .flex_wrap()
        .items_start()
        .gap_x_8()
        .gap_y_3()
        .px_4()
        .py_3()
        .rounded(theme::RADIUS)
        .border_1()
        .border_color(color(theme::BORDER))
        .bg(color(theme::SURFACE))
        .children(cells.into_iter().map(|(label, value)| {
            v_flex()
                .flex_none()
                .gap_1()
                .child(
                    div()
                        .text_step(theme::LABEL)
                        .text_color(color(theme::MUTED))
                        .child(label),
                )
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color(theme::STRONG))
                        .child(value),
                )
        }))
}

/// The cover, how to play it here and the way into the diary.
fn side(game: &PlatformGame, data: &GameInput, cx: &mut App) -> impl IntoElement + use<> {
    let image = page_cover(data, SIDE_WIDTH, cx).shadow_lg();
    v_flex()
        .flex_none()
        .w(SIDE_WIDTH)
        .gap_3()
        .child(image)
        .children(launch(game, cx))
        .children(super::additions::block(additions(game, cx), cx))
        .child(diary::of_account(game))
}

/// The DLCs of another account for `game`, which are listed here and not on their own.
fn additions(game: &PlatformGame, cx: &App) -> Vec<PlatformGame> {
    let games = &AppState::get(cx).library.platform_games;
    crate::owned::additions_for(game, games)
        .into_iter()
        .cloned()
        .collect()
}

/// "Jogar" when this computer has it, or how to bring it here: through Steam or from JAST Store.
fn launch(game: &PlatformGame, cx: &App) -> Option<AnyElement> {
    let state = AppState::get(cx);
    let sources = Sources::of_account(game, state);
    let installed = steam_app(game).and_then(|app| Some((app, state.installed.get(&app)?)));
    let Some((app_id, installed)) = installed else {
        return sources.buttons(cx);
    };
    let play = play_button_large("play", state.played_app(app_id), cx);
    Some(
        v_flex()
            .gap_1p5()
            .child(play.w_full())
            .child(
                div()
                    .text_step(theme::LABEL)
                    .text_center()
                    .text_color(color(theme::MUTED))
                    .child(format!("Instalado · {}", format::bytes(installed.size))),
            )
            .children(sources.beside_play())
            .into_any_element(),
    )
}

/// What the store says of it, beside the text.
fn facts(showcase: Option<&Showcase>) -> Div {
    let heading = |label: &'static str| {
        div()
            .text_step(theme::CAPTION)
            .text_color(color(theme::MUTED))
            .child(label)
    };
    let group = |label: &'static str, values: Vec<String>| {
        (!values.is_empty()).then(|| {
            v_flex().gap_2().child(heading(label)).child(
                h_flex()
                    .flex_wrap()
                    .gap_1p5()
                    .children(values.into_iter().map(tag)),
            )
        })
    };
    let Some(showcase) = showcase else {
        return v_flex();
    };
    v_flex()
        .gap_6()
        .children(showcase.reviews.clone().map(steam_reviews))
        .children(group("Desenvolvedora", showcase.developers.clone()))
        .children(group("Distribuidora", showcase.publishers.clone()))
        .children(group("Marcadores", showcase.tags.clone()))
}
