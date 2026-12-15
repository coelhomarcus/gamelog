//! The page of a game an account owns that is not in the diary. Laid out as the page of any game,
//! with what the account and its store say about it: start or install it, and bring it into the
//! diary, on whichever shelf.

use std::rc::Rc;

use gpui_kit::component::h_flex;
use gpui_kit::{prelude::*, *};
use uroboros_shared::{Platform, PlatformGame, Showcase};

use super::{
    about::{about_section, screenshots},
    achievements::achievements_card,
    additions,
    banner::Art,
    diary,
    facts::{self, details},
    layout::{Page, Room, arriving, key_of},
    news::news,
    steam_reviews,
};
use crate::{
    api::Subject,
    format,
    state::{AppState, Presentation},
    views::{friends, manage, sources::Sources},
    widgets::play_button_large,
};

/// Of those a store gives a game, enough to tell its kind.
const TAGS: usize = 5;

pub fn render(game: &PlatformGame, window: &mut Window, cx: &mut App) -> AnyElement {
    let state = AppState::get(cx);
    let subject = Subject::Account(game.platform, game.external_id.clone());
    let presentation = state.presentations.get(&subject).cloned();
    let achievements = state.achievements.get(&subject).cloned();
    let showcase = match &presentation {
        Some(Presentation::Ready(showcase)) => Some(showcase.clone()),
        _ => None,
    };
    let app = steam_app(game);
    let on_disk = app
        .and_then(|app| state.installed.get(&app))
        .and_then(|installed| facts::on_disk(installed.size, installed.is_pending));
    let facts = [
        facts::last_played(game.last_played_at),
        facts::play_time(game.playtime_minutes),
        facts::achievements(&subject, cx),
        on_disk,
    ];
    let extras = additions::block(additions(game, cx), cx);
    let room = Room::of(window, cx);

    let summary = (showcase.as_ref()).and_then(|showcase| showcase.summary.as_ref());
    let summary = about_section(&key_of(&subject), summary, room.text, window, cx);
    let shots =
        (presentation.clone()).and_then(|entry| screenshots(subject.clone(), entry, room.text, cx));
    let announced = news(app, room.text, window, cx);
    let about = vec![
        arriving("about", &subject, summary, window, cx),
        arriving("screenshots", &subject, shots, window, cx),
    ];
    let progress = achievements.and_then(|entry| {
        achievements_card(subject.clone(), game.name.clone(), entry, room.side, cx)
    });
    let reviews = (showcase.as_ref()).and_then(|showcase| showcase.reviews.clone());
    let cards = vec![
        ("diary", Some(diary::of_account(game).into_any_element())),
        ("achievements", progress.map(IntoElement::into_any_element)),
        ("additions", extras.map(IntoElement::into_any_element)),
        (
            "reviews",
            reviews.map(|reviews| steam_reviews(reviews).into_any_element()),
        ),
        (
            "owners",
            friends::owners(app, cx).map(IntoElement::into_any_element),
        ),
        ("details", details(rows(game, showcase.as_ref()))),
    ];
    let (playable, managed) = (game.clone(), game.clone());
    Page {
        art: Art {
            title: game.name.clone(),
            steam_app: app,
            hero: game.artwork.hero_url.clone(),
            logo: game.artwork.logo_url.clone(),
            place: game.artwork.logo_place,
            stand_in: showcase.as_ref().and_then(|showcase| {
                (showcase.hero_url.clone())
                    .or_else(|| Some(showcase.screenshots.first()?.url.clone()))
            }),
            is_stand_in_pending: matches!(presentation, Some(Presentation::Pending)),
            cover: game.cover().map(str::to_owned),
        },
        subject: subject.clone(),
        action: Box::new(move |cx| launch(&playable, cx)),
        facts: facts.into_iter().flatten().collect(),
        items: Rc::new(move |menu, cx| manage::account_items(menu, &managed, cx)),
        about,
        feed: arriving("news", &subject, announced, window, cx),
        cards,
    }
    .render(room, window, cx)
}

fn steam_app(game: &PlatformGame) -> Option<i64> {
    (game.platform == Platform::Steam)
        .then(|| game.external_id.parse().ok())
        .flatten()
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
    let Some(app_id) = steam_app(game).filter(|app| state.installed.contains_key(app)) else {
        return sources.buttons(cx);
    };
    let play = play_button_large("play", state.played_app(app_id), cx);
    Some(
        h_flex()
            .gap_2()
            .child(play.flex_1())
            .children(sources.beside_play())
            .into_any_element(),
    )
}

/// What the store says of it, and whose it is.
fn rows(game: &PlatformGame, showcase: Option<&Showcase>) -> Vec<(&'static str, AnyElement)> {
    let text = |value: String| div().child(value).into_any_element();
    let account = match game.shared {
        true => "Família Steam",
        false => format::platform(game.platform),
    };
    let mut rows = vec![("Conta", text(account.to_owned()))];
    let Some(showcase) = showcase else {
        return rows;
    };
    let names = |names: &[String]| (!names.is_empty()).then(|| text(names.join(", ")));
    rows.extend(
        [
            (showcase.release_date).map(|date| ("Lançamento", text(format::date(date)))),
            names(&showcase.developers).map(|names| ("Desenvolvedora", names)),
            names(&showcase.publishers).map(|names| ("Distribuidora", names)),
            // Those most players gave it, which come first.
            names(&showcase.tags[..showcase.tags.len().min(TAGS)])
                .map(|names| ("Marcadores", names)),
        ]
        .into_iter()
        .flatten(),
    );
    rows
}
