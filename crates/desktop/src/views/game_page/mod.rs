//! Everything about one game.

use std::{path::Path, rc::Rc};

use gpui_kit::assets::IconName;
use gpui_kit::component::h_flex;
use gpui_kit::{prelude::*, *};
use uroboros_shared::{
    AccountList, FinishedEntry, Game, GameStatus, Platform, PlatformGame, Reviews, StorePrice,
};

use crate::{
    api::Subject,
    emulators, format,
    hint::Hint as _,
    launcher::Start,
    playing::Played,
    state::{AppState, Presentation},
    theme::{self, TypeScale as _, color},
    views::{diary::show_genre, friends, manage, sources::Sources},
    widgets::{
        discount_badge, empty_state, fact_card, placeholder, play_button_large, system_tag, tag,
    },
};

mod about;
pub mod account;
mod achievements;
mod additions;
mod banner;
mod diary;
mod facts;
mod history;
mod layout;
mod news;
mod sessions;
mod time_to_beat;

use self::{
    about::{Around, about_section, screenshots, text_section},
    achievements::achievements_card,
    banner::Art,
    facts::{details, facts_of},
    history::history,
    layout::{Page, Room, arriving, section},
    news::news,
    sessions::sessions,
    time_to_beat::time_to_beat,
};

pub fn render(id: i64, window: &mut Window, cx: &mut App) -> AnyElement {
    let state = AppState::get(cx);
    let Some(game) = state.game(id).cloned() else {
        return empty_state(
            IconName::Ghost,
            "Jogo não encontrado",
            "Ele pode ter sido removido do catálogo.",
        )
        .into_any_element();
    };
    let subject = Subject::Game(id);
    let finished: Vec<FinishedEntry> = state.finished_of(id).cloned().collect();
    let accounts: Vec<PlatformGame> = state.platform_games_of(id).cloned().collect();
    let lookup = state.time_lookups.get(&id).cloned();
    // What it costs matters until the user has it.
    let is_owned = accounts.iter().any(|account| {
        account.platform == Platform::Steam && account.list != AccountList::Wishlist
    });
    let price = state.price_of(&game).filter(|_| !is_owned).cloned();
    // A game Steam sells gets a placeholder until the prices arrive.
    let price_pending =
        !is_owned && price.is_none() && state.prices_pending && game.data.steam_app_id.is_some();
    let achievements = state.achievements.get(&subject).cloned();
    let presentation = state.presentations.get(&subject).cloned();
    let steam_app = state.steam_app_of(id);
    let reviews = match &presentation {
        Some(Presentation::Ready(showcase)) => showcase.reviews.clone(),
        _ => None,
    };
    let extras = additions::block(state.additions_of(id), cx);
    let facts = facts_of(&game, &finished, &accounts, cx);
    let room = Room::of(window, cx);
    let data = &game.data;

    // "Ler mais" opens the text where it is, so it eases open.
    let summary = about_section(
        &id.to_string(),
        data.summary.as_ref(),
        room.text,
        window,
        cx,
    );
    let notes = text_section(
        &id.to_string(),
        "Anotações",
        Some(&data.notes),
        Around::default(),
        room.text,
        window,
        cx,
    );
    let shots = presentation
        .as_ref()
        .and_then(|entry| screenshots(subject.clone(), entry.clone(), room.text, cx));
    let announced = news(steam_app, room.text, window, cx);
    let about = vec![
        arriving("about", &subject, summary, window, cx),
        arriving("screenshots", &subject, shots, window, cx),
        section(history(&game, finished.clone(), accounts)),
        div().children(sessions(id, cx).map(section)),
        div().children(notes.map(section)),
    ];
    let price = if price_pending {
        Some(price_placeholder().into_any_element())
    } else {
        price.map(|price| steam_price(price).into_any_element())
    };
    let progress = achievements.and_then(|entry| {
        achievements_card(subject.clone(), data.title.clone(), entry, room.side, cx)
    });
    let cards = vec![
        (
            "diary",
            Some(diary::of_game(&game, &finished).into_any_element()),
        ),
        ("price", price),
        ("achievements", progress.map(IntoElement::into_any_element)),
        ("additions", extras.map(IntoElement::into_any_element)),
        ("time", Some(time_to_beat(&game, lookup).into_any_element())),
        (
            "reviews",
            reviews.map(|reviews| steam_reviews(reviews).into_any_element()),
        ),
        (
            "owners",
            friends::owners(steam_app, cx).map(IntoElement::into_any_element),
        ),
        ("details", details(rows(&game))),
    ];
    // What IGDB has is key art and screenshots, good only until there is a banner.
    let (stand_in, hero) =
        (data.hero_url.clone()).map_or((None, None), |url| match url.contains("images.igdb.com") {
            true => (Some(url), None),
            false => (None, Some(url)),
        });
    let (playable, managed) = (game.clone(), game.clone());
    Page {
        art: Art {
            title: data.title.clone(),
            steam_app,
            hero,
            logo: data.logo_url.clone(),
            place: data.logo_place,
            stand_in: stand_in.or_else(|| match &presentation {
                Some(Presentation::Ready(showcase)) => showcase.hero_url.clone(),
                _ => None,
            }),
            is_stand_in_pending: false,
            cover: data.cover_url.clone(),
        },
        subject: subject.clone(),
        action: Box::new(move |cx| launch(&playable, cx)),
        facts,
        items: Rc::new(move |menu, cx| manage::game_items(menu, &managed, cx)),
        about,
        feed: arriving("news", &subject, announced, window, cx),
        cards,
    }
    .render(room, window, cx)
}

/// "Jogar" when this computer can start the game. When it cannot, how to bring it here.
fn launch(game: &Game, cx: &App) -> Option<AnyElement> {
    let state = AppState::get(cx);
    let id = game.id;
    let sources = Sources::of_game(game, state);
    if state.start_of(id).is_some() {
        return Some(
            h_flex()
                .gap_2()
                .child(play_button_large("play", Played::Game(id), cx).flex_1())
                .children(sources.beside_play())
                .into_any_element(),
        );
    }
    if state.launch_path(id).is_some() {
        let system = game.data.platform.clone().unwrap_or_default();
        return Some(
            div()
                .max_w(px(260.))
                .text_step(theme::LABEL)
                .text_color(color(theme::GOLD))
                .child(format!(
                    "Para jogar, defina em Configurações o emulador de {system}."
                ))
                .into_any_element(),
        );
    }
    sources.buttons(cx)
}

/// How much of the disk the game takes, and whether Steam has something to do before it opens.
fn installed(id: i64, cx: &App) -> Option<(u64, bool)> {
    match AppState::get(cx).start_of(id)? {
        Start::Steam(installed) => Some((installed.size, installed.is_pending)),
        // What opens it is set in "Inicialização", and needs no reminder here.
        Start::Program(_) | Start::Emulated { .. } => None,
    }
}

/// What the game is, for the card that says it.
fn rows(game: &Game) -> Vec<(&'static str, AnyElement)> {
    let data = &game.data;
    let text = |value: String| div().child(value).into_any_element();
    // A genre leads to the other games of the catalogue that have it.
    let genres: Vec<_> = (data.genres.iter().enumerate())
        .map(|(index, genre)| {
            let shown = SharedString::from(genre.clone());
            tag(genre.clone())
                .id(("genre", index))
                .cursor_pointer()
                .hover(|this| this.text_color(color(theme::STRONG)))
                .hint("Ver no Diário")
                .on_click(move |_, _, cx| show_genre(shown.clone(), cx))
        })
        .collect();
    [
        (data.release_date).map(|date| ("Lançamento", text(format::date(date)))),
        (data.developer.clone()).map(|name| ("Desenvolvedora", text(name))),
        (data.platform.clone()).map(|system| {
            let system = h_flex().child(system_tag(system));
            ("Plataforma", system.into_any_element())
        }),
        (data.started_on).map(|date| ("Começou em", text(format::date(date)))),
        (!genres.is_empty()).then(|| {
            let genres = h_flex().flex_wrap().gap_1p5().children(genres);
            ("Gêneros", genres.into_any_element())
        }),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// "Okami.iso", for a path.
pub fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(
        || path.display().to_string(),
        |name| name.to_string_lossy().into_owned(),
    )
}

/// "PCSX2", for the program of an emulator, or its file for one that is not known.
pub fn program_name(path: &Path) -> String {
    if let Some(name) = emulators::name_of(path) {
        return name.to_owned();
    }
    path.file_stem().map_or_else(
        || file_name(path),
        |name| name.to_string_lossy().into_owned(),
    )
}

pub fn status_icon(status: GameStatus) -> IconName {
    match status {
        GameStatus::Playing => IconName::Play,
        GameStatus::Backlog => IconName::Layers,
        GameStatus::Wishlist => IconName::Gift,
        GameStatus::Paused => IconName::Pause,
        GameStatus::Dropped => IconName::Ban,
    }
}

/// What Steam charges now, with the usual price when it is on sale.
fn price_card() -> Div {
    fact_card("Preço na Steam", Some(Platform::Steam), None)
}

fn price_placeholder() -> impl IntoElement {
    price_card().child(placeholder().w(px(110.)).h(theme::LEAD.line))
}

fn steam_price(price: StorePrice) -> impl IntoElement {
    let on_sale = price.discount_percent > 0;
    price_card().child(
        h_flex()
            .gap_2()
            .child(
                div()
                    .text_step(theme::LEAD)
                    .font_weight(FontWeight::BOLD)
                    .text_color(color(theme::STRONG))
                    .child(price.current_formatted),
            )
            .when(on_sale, |this| {
                this.child(discount_badge(price.discount_percent)).child(
                    div()
                        .text_step(theme::LABEL)
                        .text_color(color(theme::MUTED))
                        .line_through()
                        .child(price.initial_formatted),
                )
            }),
    )
}

fn steam_reviews(reviews: Reviews) -> impl IntoElement {
    // Where Steam itself changes from "positive" to "mixed" to "negative".
    let tint = color(match reviews.percent_positive {
        70.. => theme::SUCCESS,
        40..70 => theme::GOLD,
        _ => theme::DANGER,
    });
    // The label alone on its line: "Extremamente positivas" fills the narrow column by itself.
    fact_card("Avaliações", Some(Platform::Steam), None)
        .child(
            div()
                .min_w_0()
                .text_step(theme::LEAD)
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(tint)
                .child(reviews.label),
        )
        .child(
            h_flex()
                .flex_wrap()
                .gap_x_1()
                .text_step(theme::CAPTION)
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color(theme::STRONG))
                        .child(format!("{}%", reviews.percent_positive)),
                )
                .child(div().text_color(color(theme::MUTED)).child(format!(
                    "de {} avaliações",
                    format::thousands(reviews.count)
                ))),
        )
}
