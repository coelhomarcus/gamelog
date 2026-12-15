//! Everything about one game.

use std::path::Path;

use gpui_kit::assets::IconName;
use gpui_kit::component::{h_flex, scroll::ScrollableElement as _, tooltip::Tooltip, v_flex};
use gpui_kit::{prelude::*, *};
use uroboros_shared::{
    FinishedEntry, Game, GameInput, GameStatus, Platform, PlatformGame, Reviews, StorePrice,
};

use crate::{
    api::Subject,
    emulators, format,
    grow::grow,
    launcher::Start,
    playing::Played,
    shell::page_width,
    state::{Achievements, AppState, Presentation},
    theme::{self, TypeScale as _, color},
    views::{friends, library::show_genre, manage, sources::Sources, tiles::PAGE_PADDING},
    widgets::{
        Backdrop, aspect_ratio, backdrop, discount_badge, empty_state, fact_card, no_art,
        page_cover, placeholder, play_button_large, system_tag, tag,
    },
};

mod about;
pub mod account;
mod achievements;
mod additions;
mod diary;
mod history;
mod sessions;
mod strip;
mod time_to_beat;

use self::{
    about::{Around, about_section, screenshots, text_column_width, text_section},
    achievements::achievements_card,
    history::history,
    sessions::sessions,
    strip::strip,
    time_to_beat::time_to_beat,
};

const HERO_MIN_HEIGHT: Pixels = px(340.);
/// The part of the window height the banner takes.
const HERO_SHARE: f32 = 0.5;
/// How far the content climbs over the banner.
const OVERLAP: Pixels = px(170.);
const SIDE_WIDTH: Pixels = px(248.);
/// From this width of the page on, the facts get a column of their own.
const WIDE_PAGE: Pixels = px(1012.);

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
    let finished: Vec<FinishedEntry> = state.finished_of(id).cloned().collect();
    let accounts: Vec<PlatformGame> = state.platform_games_of(id).cloned().collect();
    let lookup = state.time_lookups.get(&id).cloned();
    let price = state.price_of(&game).cloned();
    // A game Steam sells gets a placeholder until the prices arrive.
    let price_pending = price.is_none() && state.prices_pending && game.data.steam_app_id.is_some();
    let achievements = state.achievements.get(&id).cloned();
    let presentation = state.presentations.get(&Subject::Game(id)).cloned();
    let steam_app = state.steam_app_of(id);
    let reviews = match &presentation {
        Some(Presentation::Ready(showcase)) => showcase.reviews.clone(),
        _ => None,
    };
    let page_width = page_width(window);
    let is_wide = page_width >= WIDE_PAGE;
    let text_width = text_column_width(page_width, is_wide);

    let strip = strip(id, &finished, &accounts, cx);
    // "Ler mais" opens the text where it is, so it eases open.
    let about = about_section(
        &id.to_string(),
        game.data.summary.as_ref(),
        text_width,
        window,
        cx,
    )
    .map(|about| div().pb_8().child(about));
    let about = grow(("about", id as u64), div().children(about), window, cx);
    let text = v_flex().flex_1().min_w_0().child(about).child(
        v_flex()
            .gap_8()
            .child(history(&game, finished.clone(), accounts))
            .children(sessions(id, cx))
            .children(text_section(
                &id.to_string(),
                "Anotações",
                Some(&game.data.notes),
                Around::default(),
                text_width,
                window,
                cx,
            ))
            // Last: the pictures are to look at once the rest is read.
            .children(
                presentation
                    .and_then(|entry| screenshots(Subject::Game(id), entry, text_width, cx)),
            ),
    );
    // What the stores answer comes in later, and eases into its place.
    let price = if price_pending {
        Some(price_placeholder().into_any_element())
    } else {
        price.map(|price| steam_price(price).into_any_element())
    };
    let reviews = reviews.map(|reviews| steam_reviews(reviews).into_any_element());
    let time = Some(time_to_beat(&game, lookup).into_any_element());
    let owners = friends::owners(steam_app, cx).map(IntoElement::into_any_element);
    let arriving = [
        ("price", price),
        ("reviews", reviews),
        ("time", time),
        ("owners", owners),
    ]
    .map(|(key, card)| {
        let card = card.map(|card| div().pb_5().child(card));
        grow((key, id as u64), div().children(card), window, cx)
    });
    let facts = facts(&game).child(v_flex().children(arriving));

    v_flex()
        .size_full()
        .overflow_y_scrollbar()
        // Keeps the scroll position of one game from leaking into the next.
        .id(("game-page", id as u64))
        .child(hero(&game.data, window, cx))
        .child(
            h_flex()
                .flex_none()
                .items_start()
                .gap_8()
                .px(PAGE_PADDING)
                .pb_10()
                .mt(-OVERLAP)
                .child(side(&game, &finished, achievements, window, cx))
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_6()
                        .child(heading(&game.data, {
                            let game = game.clone();
                            manage::gear(move |menu, cx| manage::game_items(menu, &game, cx))
                        }))
                        .children(strip)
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

fn hero(data: &GameInput, window: &Window, cx: &mut App) -> impl IntoElement + use<> {
    let black = color(theme::BACKGROUND);
    let width = page_width(window);
    // Only the window decides the height. Taken from the image, the page would jump down as
    // soon as it loaded.
    let height = (window.viewport_size().height * HERO_SHARE).max(HERO_MIN_HEIGHT);
    let backdrop_state = backdrop(data, cx);
    let loading = matches!(backdrop_state, Some(Backdrop::Loading));
    let art = match backdrop_state {
        // The art takes the whole width and starts at its top, where the faces are. Whatever
        // does not fit is at the bottom, already faded into the page.
        Some(Backdrop::Banner(image)) => {
            let whole = width / aspect_ratio(&image);
            Some((image, whole.max(height)))
        }
        Some(Backdrop::Blur(image)) => Some((image, height)),
        Some(Backdrop::Loading) | None => None,
    };
    div()
        .relative()
        .flex_none()
        .w_full()
        .h(height)
        .overflow_hidden()
        .bg(no_art())
        .when(loading, |this| {
            this.child(
                placeholder()
                    .absolute()
                    .inset_0()
                    .size_full()
                    .rounded_none(),
            )
        })
        .children(art.map(|(image, height)| {
            img(image)
                .absolute()
                .top_0()
                .left_0()
                .w_full()
                .h(height)
                .object_fit(ObjectFit::Cover)
        }))
        // The title sits on the lower part of the banner and must stay readable.
        .child(div().absolute().inset_0().bg(linear_gradient(
            90.,
            linear_color_stop(black.opacity(0.45), 0.),
            linear_color_stop(black.opacity(0.), 0.7),
        )))
        .child(div().absolute().inset_0().bg(linear_gradient(
            180.,
            linear_color_stop(black.opacity(0.), 0.3),
            linear_color_stop(black, 1.),
        )))
}

/// The name of the game, and the menu of what can be done to it.
fn heading(data: &GameInput, gear: impl IntoElement) -> impl IntoElement {
    let fact = |label: &'static str, value: String| {
        h_flex().gap_1p5().child(label).child(
            div()
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(color(theme::STRONG))
                .child(value),
        )
    };
    v_flex()
        .h(OVERLAP - px(20.))
        .justify_end()
        .gap_2()
        .child(
            div()
                .text_step(theme::DISPLAY)
                .font_weight(FontWeight::BOLD)
                .text_color(color(theme::STRONG))
                .line_clamp(2)
                .child(data.title.clone()),
        )
        .child(
            h_flex()
                .justify_between()
                .gap_4()
                .child(
                    h_flex()
                        .min_w_0()
                        .flex_wrap()
                        .gap_1p5()
                        .text_step(theme::BODY)
                        .children(
                            data.release_date
                                .map(|date| fact("Lançado em", format::date(date))),
                        )
                        .children(
                            data.developer
                                .clone()
                                .map(|developer| fact("por", developer)),
                        ),
                )
                .child(div().flex_none().child(gear)),
        )
}

/// The cover, how to play it, where it stands in the diary and how far the user got in it.
fn side(
    game: &Game,
    finished: &[FinishedEntry],
    achievements: Option<Achievements>,
    window: &mut Window,
    cx: &mut App,
) -> impl IntoElement + use<> {
    let image = page_cover(&game.data, SIDE_WIDTH, cx).shadow_lg();
    let progress = achievements
        .and_then(|entry| achievements_card(game.id, game.data.title.clone(), entry, cx));
    // The list arrives after the page, at a height of its own.
    let progress = grow(
        ("achievements", game.id as u64),
        div().children(progress),
        window,
        cx,
    );
    v_flex()
        .flex_none()
        .w(SIDE_WIDTH)
        .gap_3()
        .child(image)
        .children(launch(game, cx))
        .children(additions::block(
            AppState::get(cx).additions_of(game.id),
            cx,
        ))
        .child(diary::of_game(game, finished))
        .child(progress)
}

/// "Jogar" when this computer can start the game. When it cannot, how to bring it here.
fn launch(game: &Game, cx: &App) -> Option<AnyElement> {
    let state = AppState::get(cx);
    let id = game.id;
    let sources = Sources::of_game(game, state);
    if let Some(start) = state.start_of(id) {
        let details = match start {
            Start::Steam(installed) => {
                let mut details = vec![format!("Instalado · {}", format::bytes(installed.size))];
                if installed.is_pending {
                    details.push("a Steam atualiza antes de abrir".to_owned());
                }
                details
            }
            // What opens it is set in "Inicialização", and needs no reminder here.
            Start::Program(_) | Start::Emulated { .. } => vec![],
        };
        let play = play_button_large("play", Played::Game(id), cx).w_full();
        let details = (!details.is_empty()).then(|| {
            div()
                .text_step(theme::LABEL)
                .text_center()
                .text_color(color(theme::MUTED))
                .child(details.join(" · "))
        });
        return Some(
            v_flex()
                .gap_1p5()
                .child(play)
                .children(details)
                .children(sources.beside_play())
                .into_any_element(),
        );
    }
    if state.launch_path(id).is_some() {
        let system = game.data.platform.clone().unwrap_or_default();
        return Some(
            div()
                .text_step(theme::LABEL)
                .text_center()
                .text_color(color(theme::GOLD))
                .child(format!(
                    "Para jogar, defina em Configurações o emulador de {system}."
                ))
                .into_any_element(),
        );
    }
    sources.buttons(cx)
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

fn facts(game: &Game) -> Div {
    let data = &game.data;
    let heading = |label: &'static str| {
        div()
            .text_step(theme::CAPTION)
            .text_color(color(theme::MUTED))
            .child(label)
    };
    let framed = |value: Div| {
        value
            .px_2()
            .py_1()
            .border_1()
            .border_color(color(theme::BORDER))
            .text_color(color(theme::TEXT))
    };
    let tags = |label: &'static str, values: Vec<AnyElement>| {
        (!values.is_empty()).then(|| {
            v_flex()
                .gap_2()
                .child(heading(label))
                .child(h_flex().flex_wrap().gap_1p5().children(values))
        })
    };
    let plain = |value: Div| framed(value).into_any_element();
    // A genre leads to the other games of the catalogue that have it.
    let genres = data.genres.iter().enumerate().map(|(index, genre)| {
        let shown = SharedString::from(genre.clone());
        framed(tag(genre.clone()))
            .id(("genre", index))
            .cursor_pointer()
            .hover(|this| this.border_color(color(theme::PRIMARY)))
            .tooltip(|window, cx| Tooltip::new("Ver na biblioteca").build(window, cx))
            .on_click(move |_, _, cx| show_genre(shown.clone(), cx))
            .into_any_element()
    });
    v_flex()
        .gap_5()
        .children(tags(
            "Plataforma",
            data.platform
                .clone()
                .map(system_tag)
                .map(plain)
                .into_iter()
                .collect(),
        ))
        .children(tags(
            "Começou em",
            data.started_on
                .map(format::date)
                .map(tag)
                .map(plain)
                .into_iter()
                .collect(),
        ))
        .children(tags("Gêneros", genres.collect()))
}

/// What Steam charges now, with the usual price when it is on sale.
fn price_placeholder() -> impl IntoElement {
    v_flex()
        .gap_1()
        .child(
            div()
                .text_step(theme::CAPTION)
                .text_color(color(theme::MUTED))
                .child("Preço na Steam"),
        )
        .child(placeholder().w(px(110.)).h(px(24.)))
}

fn steam_price(price: StorePrice) -> impl IntoElement {
    let on_sale = price.discount_percent > 0;
    v_flex()
        .gap_1()
        .child(
            div()
                .text_step(theme::CAPTION)
                .text_color(color(theme::MUTED))
                .child("Preço na Steam"),
        )
        .child(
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
                    this.child(discount_badge(price.discount_percent))
                }),
        )
        .when(on_sale, |this| {
            this.child(
                div()
                    .text_step(theme::LABEL)
                    .text_color(color(theme::MUTED))
                    .line_through()
                    .child(price.initial_formatted),
            )
        })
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
